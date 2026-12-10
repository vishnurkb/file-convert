//! Microsoft Edge headless: HTML -> PDF with full CSS rendering.

use super::com::WorkDir;
use super::StepCtx;
use crate::formats::Fidelity;
use crate::{proc, ConvertError};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

/// `file:///C:/a%20b/c.html`: every byte outside the unreserved set is percent-encoded.
pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('\\', "/");
    let (prefix, rest) = match s.strip_prefix("//") {
        Some(unc) => ("file://", unc.to_string()), // //server/share/...
        None => ("file:///", s),
    };
    let mut out = String::from(prefix);
    for (i, b) in rest.bytes().enumerate() {
        let keep = b.is_ascii_alphanumeric() || b"-._~/".contains(&b) || (b == b':' && i == 1);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn print_pdf(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let exe = ctx.tools.edge.clone().ok_or(ConvertError::MissingTool("edge"))?;
    // A throwaway profile: never touches (or waits on) the user's running Edge.
    let profile = WorkDir::new()?;
    let args: Vec<OsString> = vec![
        "--headless=new".into(),
        "--disable-gpu".into(),
        "--no-pdf-header-footer".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        format!("--user-data-dir={}", profile.0.display()).into(),
        format!("--print-to-pdf={}", ctx.output.display()).into(),
        file_url(ctx.input).into(),
    ];
    let v = proc::run(ctx.job_id, "edge", &exe, &args, None, Duration::from_secs(60));
    drop(profile);
    v?;
    ctx.engines.push("edge".into());
    if std::fs::metadata(ctx.output).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(ConvertError::Verify("Edge produced no PDF".into()));
    }
    Ok(ctx.target.fidelity)
}
