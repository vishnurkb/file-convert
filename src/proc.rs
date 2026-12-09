//! Hidden process runner used by every engine.
//!
//! - `CREATE_NO_WINDOW`: no console flash on menu clicks.
//! - Arguments are passed as a vector (never a shell string).
//! - The child is placed in a Job object so a timeout kills its whole tree
//!   (pandoc spawns tectonic, for example).
//! - Exit statuses in the NTSTATUS error range 0xC0000000..=0xCFFFFFFF are
//!   crashes (access violation, stack overflow ...) and get a crash report;
//!   other non-zero exits (ffmpeg's -22, 1, ...) are ordinary failures.

use crate::logging::{self, crash, Level};
use crate::tools::CREATE_NO_WINDOW;
use crate::ConvertError;
use serde_json::json;
use std::ffi::OsString;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TAIL_BYTES: usize = 4096;

#[derive(Debug)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr_tail: String,
}

fn is_crash_status(code: i32) -> bool {
    (0xC000_0000..=0xCFFF_FFFF).contains(&(code as u32))
}

/// Kill-on-close job; dropping the handle kills everything still in it.
struct Job(windows::Win32::Foundation::HANDLE);

impl Job {
    fn new_for(child: &std::process::Child) -> Option<Job> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::*;
        unsafe {
            let h = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .ok()?;
            AssignProcessToJobObject(h, HANDLE(child.as_raw_handle())).ok()?;
            Some(Job(h))
        }
    }

    fn kill(&self) {
        unsafe {
            let _ = windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

fn tail(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(TAIL_BYTES);
    String::from_utf8_lossy(&bytes[start..]).trim().to_string()
}

/// Run `exe args` hidden, with a deadline. Logs `tool_spawn` / `tool_exit`.
pub fn run(
    job_id: &str,
    tool: &'static str,
    exe: &Path,
    args: &[OsString],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<Output, ConvertError> {
    let shown: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    logging::event(
        Level::Debug,
        "tool_spawn",
        json!({ "job_id": job_id, "tool": tool, "exe": exe, "args": shown, "cwd": cwd }),
    );
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| ConvertError::Engine {
        tool,
        code: None,
        stderr_tail: format!("cannot start {}: {e}", exe.display()),
    })?;
    let job = Job::new_for(&child);
    let mut so = child.stdout.take().expect("piped");
    let mut se = child.stderr.take().expect("piped");
    let out_t = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = so.read_to_end(&mut v);
        v
    });
    let err_t = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = se.read_to_end(&mut v);
        v
    });

    let deadline = started + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() >= deadline => {
                match &job {
                    Some(j) => j.kill(),
                    None => {
                        let _ = child.kill();
                    }
                }
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(ConvertError::Io(e)),
        }
    };
    let stdout = out_t.join().unwrap_or_default();
    let stderr_tail = tail(&err_t.join().unwrap_or_default());
    let millis = started.elapsed().as_millis() as u64;
    drop(job);

    let Some(status) = status else {
        logging::event(Level::Warn, "tool_exit", json!({ "job_id": job_id, "tool": tool, "code": null, "timeout": true, "millis": millis }));
        return Err(ConvertError::Timeout { tool, secs: timeout.as_secs() });
    };
    let code = status.code();
    logging::event(
        if status.success() { Level::Debug } else { Level::Warn },
        "tool_exit",
        json!({ "job_id": job_id, "tool": tool, "code": code, "millis": millis }),
    );
    match code {
        Some(0) => Ok(Output { stdout, stderr_tail }),
        Some(c) if is_crash_status(c) => {
            let mut full = vec![exe.as_os_str().to_owned()];
            full.extend(args.iter().cloned());
            crash::engine_crash_report(job_id, tool, &full, c as u32, &stderr_tail);
            Err(ConvertError::EngineCrashed { tool, code: c as u32, stderr_tail })
        }
        c => Err(ConvertError::Engine { tool, code: c, stderr_tail }),
    }
}
