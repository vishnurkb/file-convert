//! Image conversion with ImageMagick (plus ffmpeg/libaom for pixel-exact AVIF,
//! which the vendored ImageMagick cannot produce).

use super::{StepCtx, LOSSY_SOURCE_NOTE};
use crate::formats::Fidelity;
use crate::{proc, ConvertError};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(300);
pub const FIRST_FRAME_NOTE: &str = "only first frame/page kept";

#[derive(Debug, Clone)]
pub struct Info {
    pub depth: u32,
    pub alpha: bool,
    pub frames: u32,
    pub orientation: String,
    pub width: u32,
    pub height: u32,
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// ImageMagick input spec. A leading `./`-free absolute path is unambiguous for
/// IM except for `[...]` suffixes, so a trailing frame selector is always added
/// when the name itself contains '[' (IM then reads the literal file).
pub fn im_input(path: &Path, first_only: bool) -> OsString {
    let mut s = path.as_os_str().to_owned();
    if first_only {
        s.push("[0]");
    } else if path.to_string_lossy().contains('[') {
        s.push("[0--1]");
    }
    s
}

fn pre_input(src_ext: &str) -> Vec<OsString> {
    if src_ext == "svg" {
        ["-density", "300", "-background", "none"].iter().map(OsString::from).collect()
    } else {
        vec![]
    }
}

pub fn inspect(ctx: &StepCtx) -> Result<Info, ConvertError> {
    let mut a: Vec<OsString> = vec!["identify".into(), "-ping".into(), "-format".into(), "%z|%A|%n|%[orientation]|%w|%h\n".into()];
    a.push(im_input(ctx.input, false));
    let out = proc::run(ctx.job_id, "magick", &ctx.tools.magick, &a, None, TIMEOUT)?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or("");
    let f: Vec<&str> = first.split('|').collect();
    let num = |i: usize| f.get(i).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
    let alpha = f.get(1).map(|v| !matches!(v.trim(), "False" | "Undefined" | "")).unwrap_or(false);
    Ok(Info {
        depth: num(0).max(1),
        alpha,
        frames: num(2).max(1),
        orientation: f.get(3).unwrap_or(&"").trim().to_string(),
        width: num(4),
        height: num(5),
    })
}

/// Is the source itself lossy-compressed? WebP is checked by chunk type.
pub fn source_is_lossy(path: &Path) -> bool {
    match ext_of(path).as_str() {
        "jpg" | "jpeg" | "jfif" | "heic" | "heif" | "avif" => true,
        "webp" => !webp_is_lossless(path),
        _ => false,
    }
}

fn webp_is_lossless(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let has = |tag: &[u8]| bytes.windows(4).any(|w| w == tag);
    has(b"VP8L") && !has(b"VP8 ")
}

fn opaque(ctx: &StepCtx) -> bool {
    let a: Vec<OsString> = vec!["identify".into(), "-format".into(), "%[opaque]\n".into(), im_input(ctx.input, true)];
    proc::run(ctx.job_id, "magick", &ctx.tools.magick, &a, None, TIMEOUT)
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn magick(ctx: &mut StepCtx, args: Vec<OsString>) -> Result<(), ConvertError> {
    ctx.used("imagemagick");
    proc::run(ctx.job_id, "magick", &ctx.tools.magick, &args, None, TIMEOUT).map(|_| ())
}

pub fn convert(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let src_ext = ext_of(ctx.input);
    let target = ctx.target.id;
    let info = inspect(ctx)?;
    let lossy_src = source_is_lossy(ctx.input);
    let animated_src = matches!(src_ext.as_str(), "gif" | "webp") && info.frames > 1;
    let keep_frames = target == "tiff" || (matches!(target, "gif" | "webp") && animated_src);
    let first_only = info.frames > 1 && !keep_frames;

    if target == "avif" {
        return avif(ctx, &info, lossy_src, first_only);
    }

    let mut a = pre_input(&src_ext);
    a.push(im_input(ctx.input, first_only));
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(OsString::from));
    let eight_bit_target = matches!(target, "bmp" | "webp" | "jpg" | "gif" | "ico");
    let mut fidelity = match target {
        "png" | "tiff" | "bmp" => Fidelity::Lossless,
        "webp" if !lossy_src => Fidelity::Lossless,
        _ => Fidelity::Lossy,
    };
    match target {
        "png" => {}
        "tiff" => push(&["-compress", "Zip"]),
        "bmp" => push(&["-auto-orient"]),
        "webp" if !lossy_src => push(&["-define", "webp:lossless=true", "-define", "webp:exact=true"]),
        "webp" => push(&["-quality", "95"]),
        "jpg" => {
            push(&["-quality", "95", "-sampling-factor", "4:4:4"]);
            if info.alpha {
                push(&["-background", "white", "-alpha", "remove", "-alpha", "off"]);
            }
        }
        "gif" => push(&["-auto-orient"]),
        "ico" => {
            push(&["-auto-orient"]);
            if info.width != info.height && info.width > 0 && info.height > 0 {
                let m = info.width.max(info.height);
                push(&["-background", "none", "-gravity", "center", "-extent", &format!("{m}x{m}")]);
            }
            push(&["-define", "icon:auto-resize=256,48,32,16"]);
        }
        _ => return Err(ctx.unsupported()),
    }
    a.push(ctx.output.as_os_str().to_owned());
    magick(ctx, a)?;

    if first_only {
        ctx.note(FIRST_FRAME_NOTE);
    }
    if eight_bit_target && info.depth > 8 && fidelity == Fidelity::Lossless {
        fidelity = Fidelity::Lossy;
        ctx.note("reduced to 8 bits per channel");
    }
    if fidelity == Fidelity::Lossless && lossy_src {
        ctx.note(LOSSY_SOURCE_NOTE);
    }
    Ok(fidelity)
}

/// Pixel-exact AVIF via libaom lossless for opaque 8-bit lossless sources;
/// otherwise ImageMagick (near-lossless for lossless sources, q95 for lossy).
fn avif(ctx: &mut StepCtx, info: &Info, lossy_src: bool, first_only: bool) -> Result<Fidelity, ConvertError> {
    let src_ext = ext_of(ctx.input);
    let exact_ok = !lossy_src && info.depth <= 8 && (!info.alpha || opaque(ctx));
    if first_only {
        ctx.note(FIRST_FRAME_NOTE);
    }
    if exact_ok {
        let tmp = ctx.output.with_extension("src.png");
        let mut a = pre_input(&src_ext);
        a.extend([im_input(ctx.input, true), "-auto-orient".into(), "-alpha".into(), "off".into(), "-depth".into(), "8".into()]);
        let mut png = OsString::from("png24:");
        png.push(&tmp);
        a.push(png);
        let r = magick(ctx, a).and_then(|_| {
            let mut f: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-i"].iter().map(OsString::from).collect();
            f.push(tmp.as_os_str().to_owned());
            f.extend(
                ["-frames:v", "1", "-c:v", "libaom-av1", "-crf", "0", "-aom-params", "lossless=1", "-cpu-used", "6", "-pix_fmt", "gbrp", "-still-picture", "1"]
                    .iter()
                    .map(OsString::from),
            );
            f.push(ctx.output.as_os_str().to_owned());
            ctx.used("ffmpeg");
            proc::run(ctx.job_id, "ffmpeg", &ctx.tools.ffmpeg, &f, None, TIMEOUT).map(|_| ())
        });
        let _ = std::fs::remove_file(&tmp);
        r?;
        return Ok(Fidelity::Lossless);
    }
    let mut a = pre_input(&src_ext);
    a.push(im_input(ctx.input, true));
    let q: &[&str] = if lossy_src { &["-quality", "95"] } else { &["-quality", "100", "-define", "heic:chroma=444"] };
    a.extend(q.iter().map(OsString::from));
    a.push(ctx.output.as_os_str().to_owned());
    magick(ctx, a)?;
    if !lossy_src {
        ctx.note("AVIF can't store this image pixel-exact (transparency or >8-bit); saved at quality 100. Use PNG or WebP for an exact copy");
    }
    Ok(Fidelity::Lossy)
}

/// Image -> PDF. Plain JPEGs are embedded byte-for-byte; everything else goes
/// through ImageMagick with lossless Zip compression.
pub fn to_pdf(ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    let src_ext = ext_of(ctx.input);
    if matches!(src_ext.as_str(), "jpg" | "jpeg" | "jfif") {
        match super::imgpdf::jpeg_to_pdf(ctx.input, ctx.output) {
            Ok(()) => return Ok(Fidelity::Lossless),
            Err(e) => crate::logging::event(
                crate::logging::Level::Info,
                "jpeg_pdf_fallback",
                serde_json::json!({ "job_id": ctx.job_id, "why": e.to_string() }),
            ),
        }
    }
    let mut a = pre_input(&src_ext);
    a.push(im_input(ctx.input, false));
    a.extend(["-auto-orient", "-compress", "Zip"].iter().map(OsString::from));
    a.push(ctx.output.as_os_str().to_owned());
    magick(ctx, a)?;
    if source_is_lossy(ctx.input) {
        ctx.note(LOSSY_SOURCE_NOTE);
    }
    if src_ext == "svg" {
        ctx.note("SVG rasterized at 300 dpi");
    }
    Ok(Fidelity::Lossless)
}
