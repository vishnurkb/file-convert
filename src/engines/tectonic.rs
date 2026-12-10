//! Tectonic: LaTeX -> PDF (fetches missing bundle files on first use).

use super::com::WorkDir;
use super::StepCtx;
use crate::formats::Fidelity;
use crate::{proc, ConvertError};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// Machine-wide lock around Tectonic runs: concurrent first runs that fill
/// the bundle cache at the same time fail (seen with four parallel compiles).
pub struct CacheLock(HANDLE);

impl CacheLock {
    pub fn acquire() -> Option<CacheLock> {
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\FileConvert-tectonic")).ok()?;
            // WAIT_ABANDONED (a holder died) still grants ownership.
            let r = WaitForSingleObject(h, 600_000);
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                Some(CacheLock(h))
            } else {
                let _ = CloseHandle(h);
                None
            }
        }
    }
}

impl Drop for CacheLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn compile(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let _lock = CacheLock::acquire();
    let work = WorkDir::new()?;
    let src_dir = ctx.input.parent().unwrap_or(Path::new("."));
    let args: Vec<OsString> = vec!["--outdir".into(), work.0.clone().into(), "--keep-logs".into(), ctx.input.into()];
    ctx.used("tectonic");
    let stem = ctx.input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // cwd = the .tex's folder: \input and \includegraphics paths are relative to it.
    match proc::run(ctx.job_id, "tectonic", &ctx.tools.tectonic, &args, Some(src_dir), Duration::from_secs(300)) {
        Ok(_) => {}
        Err(ConvertError::Engine { tool, code, mut stderr_tail }) => {
            // TeX puts the offending line in its .log, not always on stderr.
            if let Ok(log) = std::fs::read_to_string(work.0.join(format!("{stem}.log"))) {
                let tail: String = log.chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
                stderr_tail.push_str("\n--- log ---\n");
                stderr_tail.push_str(&tail);
            }
            return Err(ConvertError::Engine { tool, code, stderr_tail });
        }
        Err(e) => return Err(e),
    }
    let pdf = work.0.join(format!("{stem}.pdf"));
    match std::fs::metadata(&pdf) {
        Ok(m) if m.len() > 0 => {
            std::fs::copy(&pdf, ctx.output)?;
            Ok(ctx.target.fidelity)
        }
        _ => Err(ConvertError::Verify("Tectonic produced no PDF".into())),
    }
}
