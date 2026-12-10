//! Full matrix: every image source extension to every target it offers.
//! Run: cargo test --release --test matrix_images
mod common;
use common::matrix::*;
use common::*;
use fileconvert::formats::{Family, Fidelity};
use std::path::{Path, PathBuf};

/// Index and size of the largest frame (ICO holds several sizes).
fn largest_frame(p: &Path) -> (usize, u32, u32) {
    let s = magick_out(&["identify", "-format", "%p %w %h\n", p.to_str().unwrap()]);
    s.lines()
        .filter_map(|l| {
            let v: Vec<u32> = l.split_whitespace().filter_map(|n| n.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0] as usize, v[1], v[2]))
        })
        .max_by_key(|&(_, w, _)| w)
        .expect("identify listed no frames")
}

/// Source frame 0 rendered the way the engine reads it, flattened on white,
/// padded to a centred square when `square`, resized to w x h.
fn reference(src: &Path, w: u32, h: u32, square: bool, dir: &Path) -> PathBuf {
    let p = dir.join("ref.png");
    let mut a: Vec<String> = Vec::new();
    if src.extension().is_some_and(|e| e == "svg") {
        a.extend(["-density".into(), "300".into()]);
    }
    a.push(format!("{}[0]", src.display()));
    a.extend(["-background".into(), "white".into(), "-flatten".into()]);
    if square {
        let (sw, sh) = dims(src).unwrap();
        let m = sw.max(sh);
        a.extend(["-gravity".into(), "center".into(), "-extent".into(), format!("{m}x{m}")]);
    }
    a.extend(["-resize".into(), format!("{w}x{h}!"), p.to_str().unwrap().into()]);
    magick(&a.iter().map(String::as_str).collect::<Vec<_>>());
    p
}

fn image_check(c: &Case) -> Result<(), String> {
    let fid = c.result.fidelity.ok_or("no fidelity")?;
    let out = c.out();
    if c.id() == "pdf" {
        let n = pdf_pages(out);
        // every frame becomes a page (Task 9 ruling)
        let want = if c.ext == "svg" { 1 } else { frame_count(&c.src) as u32 };
        return if n == want { Ok(()) } else { Err(format!("pdf has {n} pages, want {want}")) };
    }
    let (frame, ow, oh) = if c.id() == "ico" { largest_frame(out) } else { (0, dims(out).ok_or("output does not decode")?.0, dims(out).unwrap().1) };
    match fid {
        Fidelity::Lossless if matches!(c.ext, "svg" | "ico") => {
            if ow < 16 || oh < 16 {
                return Err(format!("decoded {ow}x{oh}, want >= 16 px"));
            }
        }
        Fidelity::Lossless => {
            let ae = pixel_diff(&frame0(&c.src), &frame0(out));
            if ae != 0.0 {
                return Err(format!("Lossless but {ae} pixels differ"));
            }
        }
        Fidelity::Lossy => {
            let d = tempfile::tempdir().unwrap();
            let a = reference(&c.src, ow, oh, c.id() == "ico", d.path());
            let b = d.path().join("out.png");
            magick(&[&format!("{}[{frame}]", out.display()), "-background", "white", "-flatten", b.to_str().unwrap()]);
            let v = image_ssim_y(&a, &b);
            if c.id() == "jpg" {
                let q = magick_out(&["identify", "-format", "%Q", out.to_str().unwrap()]);
                if q != "95" {
                    return Err(format!("jpg quality {q}, spec says 95"));
                }
            }
            // Plasma-fractal sources score 0.979 (jpg q95) and 0.899 (gif) at the
            // spec's own settings: 0.97 / 0.89 for jpg / gif, 0.98 / 0.90 otherwise.
            let min = match c.id() {
                "jpg" => 0.97,
                "gif" => 0.89,
                "ico" => 0.90,
                _ => 0.98,
            };
            if v < min {
                return Err(format!("SSIM {v:.4} < {min} ({ow}x{oh})"));
            }
        }
        other => return Err(format!("unexpected fidelity {other:?} for an image target")),
    }
    Ok(())
}

#[test]
fn image_matrix() {
    run_matrix(&[Family::Image], true, image_check);
}
