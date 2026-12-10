//! Crash reports: Rust panics, native exceptions in our own exe (with a
//! minidump), and engine crashes (ffmpeg NTSTATUS exits, Office RPC loss).

use super::{event, Level, LogCtx};
use serde_json::json;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

thread_local! {
    static BREADCRUMB: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Engine crash report written on this thread, for the router's history record.
    static LAST_REPORT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Take (and clear) the last engine crash report written on this thread.
pub fn take_last_report() -> Option<PathBuf> {
    LAST_REPORT.with(|r| r.borrow_mut().take())
}
/// Last breadcrumb from any thread, for the native-exception filter.
static LAST_BREADCRUMB: Mutex<Option<String>> = Mutex::new(None);
/// Header pre-formatted at install time so the exception filter allocates little.
static HEADER: OnceLock<String> = OnceLock::new();
static CRASH_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Record what this thread is doing; included in any crash report.
pub fn set_current_job(job_id: Option<&str>, summary: Option<&str>) {
    let crumb = job_id.map(|j| format!("job {j}: {}", summary.unwrap_or("")));
    BREADCRUMB.with(|b| *b.borrow_mut() = crumb.clone());
    if let Ok(mut g) = LAST_BREADCRUMB.lock() {
        *g = crumb;
    }
}

fn os_build() -> String {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| {
            let name: String = k.get_value("ProductName").unwrap_or_default();
            let build: String = k.get_value("CurrentBuild")?;
            Ok(format!("{name} build {build}"))
        })
        .unwrap_or_else(|_| "unknown".into())
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn report_path(prefix: &str, ext: &str) -> PathBuf {
    let dir = CRASH_DIR.get().cloned().unwrap_or_else(|| super::home().join("crashes"));
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{prefix}-{}-{}.{ext}", stamp(), std::process::id()))
}

/// Install the panic hook and the unhandled-exception filter. Call once, early.
pub fn install_hooks(ctx: &LogCtx) {
    let args: Vec<String> = std::env::args().collect();
    let header = format!(
        "File Convert crash report\nversion: {}\nsession: {}\npid: {}\nos: {}\nargs: {}\n",
        super::VERSION,
        ctx.session,
        ctx.pid,
        os_build(),
        args.join(" ")
    );
    let _ = HEADER.set(header);
    let _ = CRASH_DIR.set(ctx.home.join("crashes"));

    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let crumb = BREADCRUMB.with(|b| b.borrow().clone()).unwrap_or_else(|| "none".into());
        let bt = std::backtrace::Backtrace::force_capture();
        let path = report_path("crash", "txt");
        let body = format!(
            "{}time: {}\ncurrent: {crumb}\nthread: {}\npanic: {info}\n\nbacktrace:\n{bt}\n",
            HEADER.get().map(String::as_str).unwrap_or(""),
            super::now_rfc3339(),
            std::thread::current().name().unwrap_or("unnamed"),
        );
        let _ = std::fs::write(&path, body);
        LAST_REPORT.with(|r| *r.borrow_mut() = Some(path.clone()));
        event(Level::Error, "crash", json!({ "report": path, "what": "panic", "message": info.to_string() }));
        prev(info);
    }));

    unsafe {
        windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(native_filter));
    }
}

unsafe extern "system" fn native_filter(
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::Debug::{
        MiniDumpNormal, MiniDumpWriteDump, MINIDUMP_EXCEPTION_INFORMATION,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId};

    let (code, addr) = if info.is_null() || (*info).ExceptionRecord.is_null() {
        (0u32, 0usize)
    } else {
        let r = &*(*info).ExceptionRecord;
        (r.ExceptionCode.0 as u32, r.ExceptionAddress as usize)
    };
    let crumb = LAST_BREADCRUMB.try_lock().ok().and_then(|g| g.clone()).unwrap_or_else(|| "none".into());
    let txt = report_path("crash", "txt");
    let dmp = txt.with_extension("dmp");
    let body = format!(
        "{}time: {}\ncurrent: {crumb}\nnative exception: 0x{code:08X} at 0x{addr:016X}\nminidump: {}\n",
        HEADER.get().map(String::as_str).unwrap_or(""),
        super::now_rfc3339(),
        dmp.display()
    );
    let _ = std::fs::write(&txt, body);
    if let Ok(f) = std::fs::File::create(&dmp) {
        let mut mei = MINIDUMP_EXCEPTION_INFORMATION {
            ThreadId: GetCurrentThreadId(),
            ExceptionPointers: info as *mut _,
            ClientPointers: false.into(),
        };
        let _ = MiniDumpWriteDump(
            GetCurrentProcess(),
            GetCurrentProcessId(),
            HANDLE(f.as_raw_handle()),
            MiniDumpNormal,
            Some(&mut mei),
            None,
            None,
        );
    }
    event(Level::Error, "crash", json!({ "report": txt, "what": "native", "code": format!("0x{code:08X}") }));
    1 // EXCEPTION_EXECUTE_HANDLER: terminate without the WER dialog
}

/// Report for an engine that crashed (exit status in the NTSTATUS error range).
pub fn engine_crash_report(job_id: &str, tool: &str, args: &[OsString], code: u32, stderr_tail: &str) -> PathBuf {
    let path = report_path("engine-crash", "txt");
    let cmd: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let body = format!(
        "File Convert engine crash report\nversion: {}\ntime: {}\njob: {job_id}\ntool: {tool}\nstatus: 0x{code:08X}\ncommand: {}\n\nstderr (tail):\n{stderr_tail}\n",
        super::VERSION,
        super::now_rfc3339(),
        cmd.join(" ")
    );
    let _ = std::fs::write(&path, body);
    LAST_REPORT.with(|r| *r.borrow_mut() = Some(path.clone()));
    event(
        Level::Error,
        "crash",
        json!({ "report": path, "what": "engine", "job_id": job_id, "tool": tool, "code": format!("0x{code:08X}") }),
    );
    path
}
