//! PowerPoint via COM, on a private copy of the input.

use super::com::{ComError, OfficeApp, Variant, Watchdog, WorkDir};
use crate::formats::{Fidelity, PptOp};
use crate::ConvertError;
use std::path::Path;
use std::time::Duration;

pub const SLIDE_WIDTH: i32 = 1920;

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn fidelity(op: PptOp) -> Fidelity {
    match op {
        PptOp::Pptx | PptOp::Pdf | PptOp::SlidesPng => Fidelity::Lossless,
        PptOp::SlidesJpg => Fidelity::Lossy,
        _ => Fidelity::BestEffort,
    }
}

fn is_password_error(e: &ComError) -> bool {
    e.desc.to_ascii_lowercase().contains("password")
}

/// `output` is a file, or (Slides*) a folder that receives `slide-001.png` ...
pub fn convert(app: &OfficeApp, job_id: &str, op: PptOp, input: &Path, output: &Path, timeout: Duration) -> Result<Fidelity, ConvertError> {
    let work = WorkDir::new()?;
    let src = work.0.join(format!("in.{}", ext_of(input)));
    std::fs::copy(input, &src)?;
    let out_dir = work.0.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let dst = out_dir.join(format!("out.{}", ext_of(output)));

    let wd = Watchdog::arm(job_id, app.exe(), app.pid, timeout);
    let r = run(app, op, &src, &dst, &out_dir);
    let fired = wd.disarm();
    match r {
        Ok(()) if fired => {
            app.mark_dead();
            return Err(ConvertError::Timeout { tool: "powerpoint", secs: timeout.as_secs() });
        }
        Ok(()) => {}
        Err(e) if !fired && is_password_error(&e) => return Err(ConvertError::PasswordProtected),
        Err(e) => return Err(app.map_err(job_id, "powerpoint", e, fired, timeout)),
    }
    if matches!(op, PptOp::SlidesPng | PptOp::SlidesJpg) {
        let mut n = 0;
        for e in std::fs::read_dir(&out_dir)?.flatten() {
            std::fs::copy(e.path(), output.join(e.file_name()))?;
            n += 1;
        }
        if n == 0 {
            return Err(ConvertError::Verify("PowerPoint exported no slides".into()));
        }
    } else {
        match std::fs::metadata(&dst) {
            Ok(m) if m.len() > 0 => std::fs::copy(&dst, output).map(|_| ())?,
            _ => return Err(ConvertError::Verify("PowerPoint produced no output".into())),
        }
    }
    Ok(fidelity(op))
}

fn run(app: &OfficeApp, op: PptOp, src: &Path, dst: &Path, out_dir: &Path) -> Result<(), ComError> {
    use Variant::*;
    let pres = app.app.get("Presentations")?.disp("Presentations")?;
    // "file::password::" makes a protected file fail at once instead of prompting.
    let name = format!("{}::\u{1}::", src.to_string_lossy());
    let p = pres
        .call("Open", &[Variant::str(name), I32(-1) /*ReadOnly*/, I32(0) /*Untitled*/, I32(0) /*WithWindow*/])?
        .disp("Open")?;
    let res = match op {
        PptOp::SlidesPng | PptOp::SlidesJpg => export_slides(&p, out_dir, op == PptOp::SlidesPng),
        _ => {
            let fmt = match op {
                PptOp::Pptx => 24,
                PptOp::Ppt => 1,
                PptOp::Odp => 35,
                _ => 32, // pdf
            };
            p.call("SaveAs", &[Variant::str(dst.to_string_lossy()), I32(fmt)]).map(|_| ())
        }
    };
    let close = p.call("Close", &[]);
    res?;
    close.map(|_| ())
}

fn export_slides(p: &super::com::Disp, out_dir: &Path, png: bool) -> Result<(), ComError> {
    use Variant::*;
    let setup = p.get("PageSetup")?.disp("PageSetup")?;
    let w = setup.get("SlideWidth")?.as_i32().unwrap_or(960).max(1);
    let h = setup.get("SlideHeight")?.as_i32().unwrap_or(540).max(1);
    let height = (SLIDE_WIDTH as f64 * h as f64 / w as f64).round() as i32;
    let slides = p.get("Slides")?.disp("Slides")?;
    let n = slides.get("Count")?.as_i32().unwrap_or(0);
    let (ext, filter) = if png { ("png", "PNG") } else { ("jpg", "JPG") };
    for i in 1..=n {
        let s = slides.call("Item", &[I32(i)])?.disp("Item")?;
        let path = out_dir.join(format!("slide-{i:03}.{ext}"));
        s.call("Export", &[Variant::str(path.to_string_lossy()), Variant::str(filter), I32(SLIDE_WIDTH), I32(height)])?;
    }
    Ok(())
}
