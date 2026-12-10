//! Minimal late-bound COM (IDispatch) for Office automation, plus the guard
//! that keeps us away from the user's own Office windows:
//!
//! - We start a fresh out-of-process server and identify *our* process by
//!   diffing the exe's PIDs before/after `CoCreateInstance`. If that is not
//!   exactly one new PID (the server reused a running instance, or another
//!   copy started at the same moment) we refuse and kill nothing.
//! - Only that PID is ever terminated (watchdog timeout, or Quit not
//!   finishing within 10 s on drop).

use crate::logging::{self, crash, Level};
use crate::ConvertError;
use serde_json::json;
use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, VARIANT_BOOL};
use windows::Win32::System::Com::{
    CLSIDFromProgID, CoCreateInstance, CoInitializeEx, IDispatch, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS,
    DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO,
};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
use windows::Win32::System::Variant::{
    VariantClear, VARIANT, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_EMPTY, VT_ERROR, VT_I2, VT_I4, VT_INT, VT_R4, VT_R8, VT_UI4,
};

const LCID: u32 = 0x0400; // LOCALE_USER_DEFAULT
const DISP_E_PARAMNOTFOUND: i32 = 0x8002_0004u32 as i32;
const DISP_E_EXCEPTION: i32 = 0x8002_0009u32 as i32;
const RPC_E_CALL_REJECTED: i32 = 0x8001_0001u32 as i32;
const RPC_E_SERVERCALL_RETRYLATER: i32 = 0x8001_010Au32 as i32;
const DISCONNECT_CODES: &[u32] = &[0x8001_0108, 0x8007_06BA, 0x8001_0007, 0x8001_0012, 0x8007_06BE, 0x8007_06BF];

/// A COM failure with enough detail to classify it.
#[derive(Debug, Clone)]
pub struct ComError {
    pub member: String,
    pub hr: u32,
    /// For DISP_E_EXCEPTION: the server's scode (e.g. Word's 0x800A1520).
    pub scode: u32,
    pub desc: String,
}

impl ComError {
    /// The server process died or went away mid-call.
    pub fn is_disconnect(&self) -> bool {
        DISCONNECT_CODES.contains(&self.hr)
    }
}

impl std::fmt::Display for ComError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} (0x{:08X}", self.member, self.desc.trim(), self.hr)?;
        if self.scode != 0 {
            write!(f, ", scode 0x{:08X}", self.scode)?;
        }
        write!(f, ")")
    }
}

impl From<ComError> for ConvertError {
    fn from(e: ComError) -> Self {
        ConvertError::Com(e.to_string())
    }
}

pub enum Variant {
    Empty,
    Bool(bool),
    I32(i32),
    Str(String),
    Disp(Disp),
    /// An omitted optional argument.
    Missing,
}

impl std::fmt::Debug for Variant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Variant::Empty => write!(f, "Empty"),
            Variant::Bool(b) => write!(f, "Bool({b})"),
            Variant::I32(i) => write!(f, "I32({i})"),
            Variant::Str(s) => write!(f, "Str({s:?})"),
            Variant::Disp(_) => write!(f, "Disp"),
            Variant::Missing => write!(f, "Missing"),
        }
    }
}

impl Variant {
    pub fn str(s: impl Into<String>) -> Variant {
        Variant::Str(s.into())
    }

    pub fn disp(self, member: &str) -> Result<Disp, ComError> {
        match self {
            Variant::Disp(d) => Ok(d),
            other => Err(ComError { member: member.into(), hr: 0, scode: 0, desc: format!("expected an object, got {other:?}") }),
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Variant::I32(i) => Some(*i),
            _ => None,
        }
    }

    fn to_raw(&self) -> VARIANT {
        let mut r = VARIANT::default();
        // SAFETY: we set `vt` and the matching union member together.
        unsafe {
            let inner = &mut *r.Anonymous.Anonymous;
            match self {
                Variant::Empty => inner.vt = VT_EMPTY,
                Variant::Bool(b) => {
                    inner.vt = VT_BOOL;
                    inner.Anonymous.boolVal = VARIANT_BOOL(if *b { -1 } else { 0 });
                }
                Variant::I32(i) => {
                    inner.vt = VT_I4;
                    inner.Anonymous.lVal = *i;
                }
                Variant::Str(s) => {
                    inner.vt = VT_BSTR;
                    inner.Anonymous.bstrVal = ManuallyDrop::new(BSTR::from(s.as_str()));
                }
                Variant::Disp(d) => {
                    inner.vt = VT_DISPATCH;
                    inner.Anonymous.pdispVal = ManuallyDrop::new(d.0.clone());
                }
                Variant::Missing => {
                    inner.vt = VT_ERROR;
                    inner.Anonymous.scode = DISP_E_PARAMNOTFOUND;
                }
            }
        }
        r
    }

    /// Convert and release a result VARIANT.
    fn from_raw(mut v: VARIANT) -> Variant {
        // SAFETY: read the member `vt` says is live, then VariantClear frees it.
        let out = unsafe {
            let inner = &*v.Anonymous.Anonymous;
            match inner.vt {
                VT_BOOL => Variant::Bool(inner.Anonymous.boolVal.0 != 0),
                VT_I4 | VT_INT => Variant::I32(inner.Anonymous.lVal),
                VT_I2 => Variant::I32(inner.Anonymous.iVal as i32),
                VT_UI4 => Variant::I32(inner.Anonymous.ulVal as i32),
                VT_R8 => Variant::I32(inner.Anonymous.dblVal.round() as i32),
                VT_R4 => Variant::I32(inner.Anonymous.fltVal.round() as i32),
                VT_BSTR => Variant::Str(inner.Anonymous.bstrVal.to_string()),
                VT_DISPATCH => match &*inner.Anonymous.pdispVal {
                    Some(d) => Variant::Disp(Disp(Some(d.clone()))),
                    None => Variant::Empty,
                },
                _ => Variant::Empty,
            }
        };
        unsafe {
            let _ = VariantClear(&mut v);
        }
        out
    }
}

/// An IDispatch object (None only after the owner released it).
pub struct Disp(pub(crate) Option<IDispatch>);

impl Disp {
    fn d(&self, member: &str) -> Result<&IDispatch, ComError> {
        self.0.as_ref().ok_or_else(|| ComError { member: member.into(), hr: 0, scode: 0, desc: "object released".into() })
    }

    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: &[Variant]) -> Result<Variant, ComError> {
        let d = self.d(name)?;
        let wide = HSTRING::from(name);
        let names = [PCWSTR(wide.as_ptr())];
        let mut id = 0i32;
        unsafe { d.GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, LCID, &mut id) }
            .map_err(|e| ComError { member: name.into(), hr: e.code().0 as u32, scode: 0, desc: e.message() })?;

        // DISPPARAMS wants arguments in reverse order.
        let mut raw: Vec<VARIANT> = args.iter().rev().map(Variant::to_raw).collect();
        let mut put_id = DISPID_PROPERTYPUT;
        let params = DISPPARAMS {
            rgvarg: raw.as_mut_ptr(),
            rgdispidNamedArgs: if flags == DISPATCH_PROPERTYPUT { &mut put_id } else { std::ptr::null_mut() },
            cArgs: raw.len() as u32,
            cNamedArgs: u32::from(flags == DISPATCH_PROPERTYPUT),
        };
        let started = Instant::now();
        let result = loop {
            let mut result = VARIANT::default();
            let mut excep = EXCEPINFO::default();
            let mut argerr = 0u32;
            let r = unsafe { d.Invoke(id, &GUID::zeroed(), LCID, flags, &params, Some(&mut result), Some(&mut excep), Some(&mut argerr)) };
            match r {
                Ok(()) => break Ok(Variant::from_raw(result)),
                // Office is busy (modal state, still loading): retry like an IMessageFilter would.
                Err(e) if (e.code().0 == RPC_E_CALL_REJECTED || e.code().0 == RPC_E_SERVERCALL_RETRYLATER) && started.elapsed() < Duration::from_secs(300) => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    let (scode, desc) = if e.code().0 == DISP_E_EXCEPTION {
                        let code = if excep.scode != 0 { excep.scode as u32 } else { 0x800A_0000 | excep.wCode as u32 };
                        (code, excep.bstrDescription.to_string())
                    } else {
                        (0, e.message())
                    };
                    break Err(ComError { member: name.into(), hr: e.code().0 as u32, scode, desc });
                }
            }
        };
        for v in raw.iter_mut() {
            unsafe {
                let _ = VariantClear(v);
            }
        }
        result
    }

    pub fn get(&self, name: &str) -> Result<Variant, ComError> {
        self.invoke(name, DISPATCH_PROPERTYGET, &[])
    }

    pub fn put(&self, name: &str, v: Variant) -> Result<(), ComError> {
        self.invoke(name, DISPATCH_PROPERTYPUT, &[v]).map(|_| ())
    }

    pub fn call(&self, name: &str, args: &[Variant]) -> Result<Variant, ComError> {
        self.invoke(name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args)
    }
}

/// Office engines work on a private copy of the input here (a file the user
/// has open would otherwise raise an invisible "file in use" prompt).
/// Private scratch folder under %TEMP%, removed on drop.
pub struct WorkDir(pub std::path::PathBuf);

impl WorkDir {
    pub fn new() -> std::io::Result<WorkDir> {
        Self::under(&std::env::temp_dir())
    }

    /// A fresh `fileconvert-<pid>-<hex>` folder inside `parent`.
    pub fn under(parent: &std::path::Path) -> std::io::Result<WorkDir> {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        let dir = parent.join(format!("fileconvert-{}-{:08x}", std::process::id(), h.finish() as u32));
        std::fs::create_dir_all(&dir)?;
        Ok(WorkDir(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        // A just-killed child (Edge's crashpad, Office) may hold handles for a
        // few seconds under load.
        for _ in 0..100 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// PIDs of running processes named `exe` (case-insensitive).
pub fn pids_of(exe: &str) -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case(exe) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Terminate `pid` and wait up to 5 s for it to go.
pub fn kill_pid(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) else { return false };
        let ok = TerminateProcess(h, 1).is_ok();
        let _ = WaitForSingleObject(h, 5000);
        let _ = CloseHandle(h);
        ok
    }
}

fn wait_exit(pid: u32, timeout: Duration) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let r = WaitForSingleObject(h, timeout.as_millis() as u32);
        let _ = CloseHandle(h);
        r.0 == 0 // WAIT_OBJECT_0
    }
}

/// Kills `pid` if not disarmed before `timeout`.
pub struct Watchdog {
    tx: Option<mpsc::Sender<()>>,
    fired: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    pub fn arm(job_id: &str, exe: &'static str, pid: u32, timeout: Duration) -> Watchdog {
        let (tx, rx) = mpsc::channel::<()>();
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        let job = job_id.to_string();
        let thread = std::thread::spawn(move || {
            if let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(timeout) {
                f.store(true, Ordering::SeqCst);
                let killed = kill_pid(pid);
                logging::event(Level::Warn, "office_kill", json!({ "job_id": job, "exe": exe, "pid_office": pid, "reason": "timeout", "killed": killed }));
            }
        });
        Watchdog { tx: Some(tx), fired, thread: Some(thread) }
    }

    /// Stop the timer; true if it already fired (the process was killed).
    pub fn disarm(mut self) -> bool {
        drop(self.tx.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.fired.load(Ordering::SeqCst)
    }
}

/// Our own Office application process.
pub struct OfficeApp {
    pub app: Disp,
    pub pid: u32,
    exe: &'static str,
    dead: Cell<bool>,
}

impl OfficeApp {
    /// Start a private, invisible instance (macros force-disabled, no alerts).
    pub fn start(prog_id: &str, exe: &'static str) -> Result<OfficeApp, ConvertError> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if hr.is_err() {
                return Err(ConvertError::Com(format!("CoInitializeEx: 0x{:08X}", hr.0 as u32)));
            }
        }
        let before = pids_of(exe);
        let clsid = unsafe { CLSIDFromProgID(&HSTRING::from(prog_id)) }.map_err(|_| ConvertError::MissingTool(static_name(exe)))?;
        let disp: IDispatch = unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|e| ConvertError::Com(format!("start {prog_id}: {} (0x{:08X})", e.message(), e.code().0 as u32)))?;
        let new: Vec<u32> = pids_of(exe).into_iter().filter(|p| !before.contains(p)).collect();
        if new.is_empty() && exe == "POWERPNT.EXE" {
            // PowerPoint is single-instance: CoCreateInstance handed us the user's copy.
            logging::event(Level::Warn, "office_refused", json!({ "exe": exe, "new_pids": new }));
            return Err(ConvertError::Com("PowerPoint is already open; close it and try again".into()));
        }
        if new.len() != 1 {
            logging::event(Level::Warn, "office_refused", json!({ "exe": exe, "new_pids": new }));
            return Err(ConvertError::Com("cannot identify our Office process".into()));
        }
        let app = OfficeApp { app: Disp(Some(disp)), pid: new[0], exe, dead: Cell::new(false) };
        logging::event(Level::Info, "office_start", json!({ "exe": exe, "pid_office": app.pid }));
        let alerts = match exe {
            "EXCEL.EXE" => Variant::Bool(false),
            "POWERPNT.EXE" => Variant::I32(1), // ppAlertsNone
            _ => Variant::I32(0),              // wdAlertsNone
        };
        app.app.put("DisplayAlerts", alerts)?;
        app.app.put("AutomationSecurity", Variant::I32(3))?; // msoAutomationSecurityForceDisable
        Ok(app)
    }

    pub fn exe(&self) -> &'static str {
        self.exe
    }

    /// Mark the process gone (killed by a watchdog or crashed) so Drop skips Quit.
    pub fn mark_dead(&self) {
        self.dead.set(true);
    }

    pub fn is_dead(&self) -> bool {
        self.dead.get()
    }

    /// Classify a failed call: watchdog fired → Timeout; server gone →
    /// EngineCrashed with a crash report; everything else → Com.
    pub fn map_err(&self, job_id: &str, tool: &'static str, e: ComError, fired: bool, timeout: Duration) -> ConvertError {
        if fired {
            self.mark_dead();
            return ConvertError::Timeout { tool, secs: timeout.as_secs() };
        }
        if e.is_disconnect() {
            self.mark_dead();
            crash::engine_crash_report(job_id, tool, &[self.exe.into()], e.hr, &e.to_string());
            return ConvertError::EngineCrashed { tool, code: e.hr, stderr_tail: e.to_string() };
        }
        e.into()
    }
}

fn static_name(exe: &'static str) -> &'static str {
    match exe {
        "WINWORD.EXE" => "word",
        "EXCEL.EXE" => "excel",
        "POWERPNT.EXE" => "powerpoint",
        other => other,
    }
}

impl OfficeApp {
    /// Documents open in our instance. We always close our own, so any left
    /// belong to the user (Explorer can route a double-clicked file into a
    /// running automation instance; PowerPoint is single-instance outright).
    pub fn open_documents(&self) -> i32 {
        let coll = match self.exe {
            "EXCEL.EXE" => "Workbooks",
            "POWERPNT.EXE" => "Presentations",
            _ => "Documents",
        };
        self.app.get(coll).and_then(|c| c.disp(coll)).and_then(|c| c.get("Count")).ok().and_then(|v| v.as_i32()).unwrap_or(0)
    }
}

impl Drop for OfficeApp {
    fn drop(&mut self) {
        if !self.dead.get() && self.open_documents() > 0 {
            // Someone else's work lives in this process now: hand it over, never Quit/kill.
            let _ = self.app.put("Visible", Variant::Bool(true));
            logging::event(Level::Warn, "office_adopted", json!({ "exe": self.exe, "pid_office": self.pid }));
            self.app.0 = None;
            return;
        }
        if !self.dead.get() {
            let args: &[Variant] = if self.exe == "WINWORD.EXE" { &[Variant::I32(0)] } else { &[] };
            let _ = self.app.call("Quit", args);
        }
        self.app.0 = None; // release our reference before waiting
        if wait_exit(self.pid, Duration::from_secs(10)) {
            logging::event(Level::Info, "office_quit", json!({ "exe": self.exe, "pid_office": self.pid }));
        } else {
            let killed = kill_pid(self.pid);
            logging::event(Level::Warn, "office_kill", json!({ "exe": self.exe, "pid_office": self.pid, "reason": "quit_timeout", "killed": killed }));
        }
    }
}
