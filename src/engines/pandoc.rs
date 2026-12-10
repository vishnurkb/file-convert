//! pandoc: markup <-> markup/docx/odt/epub, and PDF through Tectonic.

use super::StepCtx;
use crate::formats::Fidelity;
use crate::output::first_free;
use crate::{proc, ConvertError};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn reader(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "tex" => "latex",
        "rst" => "rst",
        "epub" => "epub",
        "docx" => "docx",
        _ => return None,
    })
}

fn writer(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "md" => "markdown",
        "html" => "html5",
        "tex" | "pdf" => "latex",
        "epub" => "epub3",
        "docx" => "docx",
        "odt" => "odt",
        "txt" => "plain",
        _ => return None,
    })
}

pub fn convert(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let in_ext = ext_of(ctx.input);
    let out_ext = ctx.target.ext;
    let (Some(from), Some(to)) = (reader(&in_ext), writer(out_ext)) else { return Err(ctx.unsupported()) };
    let out_dir = ctx.output.parent().unwrap_or(Path::new("."));
    let src_dir = ctx.input.parent().unwrap_or(Path::new("."));
    let long_dir = out_dir.as_os_str().len() >= 248;

    let mut args: Vec<OsString> = vec![
        ctx.input.into(),
        "-f".into(),
        from.into(),
        "-t".into(),
        to.into(),
        "-o".into(),
        ctx.output.into(),
        "--standalone".into(),
        // Run in the output folder so extracted media links stay relative;
        // resolve the source's own relative images from its folder.
        format!("--resource-path={}", src_dir.display()).into(),
    ];
    // Media embedded in the source (docx/epub) goes to "<stem>_media" beside
    // the output, never overwriting an existing folder.
    let mut media = None;
    if matches!(out_ext, "md" | "html") && matches!(in_ext.as_str(), "docx" | "epub") {
        let stem = ctx.input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
        let dir = first_free(out_dir, &format!("{stem}_media"), None);
        // relative links need cwd = out_dir; a folder past 248 chars cannot be a
        // process's cwd, so there the links are absolute instead
        if long_dir {
            args.push(format!("--extract-media={}", dir.display()).into());
        } else {
            args.push(format!("--extract-media={}", dir.file_name().unwrap().to_string_lossy()).into());
        }
        media = Some(dir);
    }
    let timeout = if out_ext == "pdf" {
        args.push(format!("--pdf-engine={}", ctx.tools.tectonic.display()).into());
        ctx.used("tectonic");
        Duration::from_secs(300) // first run may fetch Tectonic bundle files
    } else {
        Duration::from_secs(120)
    };
    ctx.used("pandoc");
    let _lock = (out_ext == "pdf").then(super::tectonic::CacheLock::acquire);
    let r = proc::run(ctx.job_id, "pandoc", &ctx.tools.pandoc, &args, (!long_dir).then_some(out_dir), timeout);
    if r.is_err() {
        if let Some(d) = &media {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    r?;
    if std::fs::metadata(ctx.output).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(ConvertError::Verify("pandoc produced no output".into()));
    }
    Ok(ctx.target.fidelity)
}
