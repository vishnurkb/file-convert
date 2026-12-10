//! MuPDF mutool: PDF -> text, PDF -> page images.
//!
//! mutool expands `%d` in any `-o` path, so it always writes into a private
//! temp folder and the results are copied out (a folder named "50%" is fine).

use super::com::WorkDir;
use super::StepCtx;
use crate::formats::Fidelity;
use crate::tools::Tools;
use crate::{proc, ConvertError};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn page_count(tools: &Tools, job_id: &str, pdf: &Path) -> Result<u32, ConvertError> {
    let out = proc::run(job_id, "mutool", &tools.mutool, &["info".into(), pdf.into()], None, Duration::from_secs(60))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.trim().strip_prefix("Pages:").and_then(|n| n.trim().parse().ok()))
        .ok_or_else(|| ConvertError::Verify("mutool info reported no page count".into()))
}

/// mutool cannot open paths past MAX_PATH (and mangles `\\?\` ones): give it
/// a hard link (or, across volumes, a copy) inside the short work folder.
fn readable(input: &Path, work: &WorkDir) -> Result<PathBuf, ConvertError> {
    if input.as_os_str().len() < 248 {
        return Ok(input.to_path_buf());
    }
    let p = work.0.join("in.pdf");
    if std::fs::hard_link(input, &p).is_err() {
        std::fs::copy(input, &p)?;
    }
    Ok(p)
}

pub fn text(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let work = WorkDir::new()?;
    let input = readable(ctx.input, &work)?;
    let txt = work.0.join("out.txt");
    let args: Vec<OsString> = vec!["draw".into(), "-F".into(), "txt".into(), "-o".into(), txt.clone().into(), input.into()];
    ctx.used("mupdf");
    proc::run(ctx.job_id, "mutool", &ctx.tools.mutool, &args, None, Duration::from_secs(300))?;
    std::fs::copy(&txt, ctx.output)?;
    Ok(ctx.target.fidelity)
}

/// `ctx.output` is a folder; it receives page-001.<fmt> ... at 300 dpi.
pub fn pages(ctx: &mut StepCtx, fmt: &str) -> Result<Fidelity, ConvertError> {
    let work = WorkDir::new()?;
    let input = readable(ctx.input, &work)?;
    let n = page_count(ctx.tools, ctx.job_id, &input)?;
    let pattern = work.0.join("page-%03d.png");
    let args: Vec<OsString> = vec!["draw".into(), "-r".into(), "300".into(), "-o".into(), pattern.into(), input.into()];
    ctx.used("mupdf");
    proc::run(ctx.job_id, "mutool", &ctx.tools.mutool, &args, None, Duration::from_secs(60 + 10 * n as u64))?;
    let mut done = 0;
    for i in 1..=n {
        let png = work.0.join(format!("page-{i:03}.png"));
        if !png.exists() {
            break;
        }
        let dst = ctx.output.join(format!("page-{i:03}.{fmt}"));
        if fmt == "png" {
            std::fs::copy(&png, &dst)?;
        } else {
            // mutool has no JPEG writer: encode the lossless render once, q95 4:4:4.
            let a: Vec<OsString> =
                vec![png.into(), "-quality".into(), "95".into(), "-sampling-factor".into(), "4:4:4".into(), dst.into()];
            proc::run(ctx.job_id, "magick", &ctx.tools.magick, &a, None, Duration::from_secs(120))?;
        }
        done += 1;
    }
    if fmt != "png" {
        ctx.used("imagemagick");
    }
    if done != n {
        return Err(ConvertError::Verify(format!("rendered {done} of {n} pages")));
    }
    Ok(ctx.target.fidelity)
}
