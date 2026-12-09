mod common;
use common::*;
use fileconvert::engines::run_step;
use fileconvert::formats::{Fidelity, StepKind};

fn convert(fixture_name: &str, target_id: &str) -> (Ctx, Fidelity) {
    let input = fixture(fixture_name);
    let ext = input.extension().unwrap().to_str().unwrap().to_string();
    let t = target(&ext, target_id);
    let kind = if target_id == "pdf" { StepKind::ImagePdf } else { StepKind::Image };
    let mut c = Ctx::new(input, t);
    let f = run_step(&kind, &mut c.step()).unwrap_or_else(|e| panic!("{fixture_name} -> {target_id}: {e}"));
    (c, f)
}

fn ident(path: &std::path::Path, fmt: &str) -> String {
    magick_out(&["identify", "-format", fmt, path.to_str().unwrap()])
}

#[test]
fn png_to_tiff_pixel_exact() {
    let (c, f) = convert("plasma.png", "tiff");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pixel_diff(&c.input, &c.output), 0.0);
}

#[test]
fn png_to_bmp_pixel_exact() {
    let (c, f) = convert("plasma.png", "bmp");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pixel_diff(&c.input, &c.output), 0.0);
}

#[test]
fn png_to_webp_lossless_pixel_exact() {
    let (c, f) = convert("plasma.png", "webp");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pixel_diff(&c.input, &c.output), 0.0);
}

#[test]
fn png_to_avif_pixel_exact() {
    let (c, f) = convert("plasma.png", "avif");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pixel_diff(&c.input, &c.output), 0.0);
}

#[test]
fn alpha_png_to_avif_is_honest_about_loss() {
    let (c, f) = convert("alpha.png", "avif");
    assert_eq!(f, Fidelity::Lossy);
    assert!(c.notes.iter().any(|n| n.contains("AVIF")), "{:?}", c.notes);
}

#[test]
fn lossless_webp_to_png_pixel_exact() {
    let (c, f) = convert("lossless.webp", "png");
    assert_eq!(f, Fidelity::Lossless);
    assert!(c.notes.is_empty(), "lossless webp is not a lossy source: {:?}", c.notes);
    assert_eq!(pixel_diff(&c.input, &c.output), 0.0);
}

#[test]
fn jpg_to_webp_luma_ssim_ge_098() {
    let (c, f) = convert("plain.jpg", "webp");
    assert_eq!(f, Fidelity::Lossy);
    // lossy WebP is always 4:2:0; the plasma fixture's chroma noise is pathological
    let v = ssim_y(&c.input, &c.output);
    assert!(v >= 0.98, "ssim {v}");
}

#[test]
fn alpha_png_to_jpg_flattens_white() {
    let (c, _) = convert("alpha.png", "jpg");
    let px = ident(&c.output, "%[pixel:p{0,0}]");
    assert!(px == "white" || px.contains("255,255,255"), "{px}");
}

#[test]
fn jpg_to_pdf_embeds_original_bytes() {
    let (c, f) = convert("plain.jpg", "pdf");
    assert_eq!(f, Fidelity::Lossless);
    let pdf = std::fs::read(&c.output).unwrap();
    let jpg = std::fs::read(&c.input).unwrap();
    assert!(pdf.windows(jpg.len()).any(|w| w == jpg.as_slice()), "original JPEG bytes not embedded");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn rotated_jpg_to_pdf_sets_page_rotation() {
    let (c, _) = convert("photo.jpg", "pdf");
    let pdf = String::from_utf8_lossy(&std::fs::read(&c.output).unwrap()).into_owned();
    assert!(pdf.contains("/Rotate 90"), "EXIF orientation 6 must rotate the page");
}

#[test]
fn cmyk_jpg_to_pdf_renders_same_colours() {
    let (c, _) = convert("cmyk.jpg", "pdf");
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("page.png");
    let st = std::process::Command::new(&tools().mutool)
        .args(["draw", "-q", "-r", "72", "-o", png.to_str().unwrap(), c.output.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(st.success());
    let reference = dir.path().join("ref.png");
    magick(&[c.input.to_str().unwrap(), "-colorspace", "sRGB", reference.to_str().unwrap()]);
    let d = rmse_small(reference.to_str().unwrap(), png.to_str().unwrap());
    assert!(d < 0.15, "rendered colours differ (inverted CMYK?): {d}");
}

#[test]
fn exif_orientation_preserved_to_png() {
    let (c, _) = convert("photo.jpg", "png");
    assert_eq!(ident(&c.output, "%wx%h"), "200x150");
    assert_eq!(ident(&c.output, "%[orientation]"), "RightTop");
}

#[test]
fn exif_orientation_baked_for_bmp() {
    let (c, _) = convert("photo.jpg", "bmp");
    assert_eq!(ident(&c.output, "%wx%h"), "150x200");
}

#[test]
fn anim_gif_to_webp_keeps_5_frames() {
    let (c, _) = convert("anim.gif", "webp");
    assert_eq!(ident(&c.output, "%n\n").lines().next().unwrap(), "5");
}

#[test]
fn multi_tiff_to_png_notes_first_frame() {
    let (c, _) = convert("multi.tiff", "png");
    assert_eq!(ident(&c.output, "%n\n").lines().next().unwrap(), "1");
    assert!(c.notes.iter().any(|n| n.contains("only first frame/page kept")), "{:?}", c.notes);
}

#[test]
fn multi_tiff_to_pdf_keeps_pages() {
    let (c, _) = convert("multi.tiff", "pdf");
    let out = std::process::Command::new(&tools().mutool).args(["info", c.output.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("Pages: 3"), "{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn heic_to_png_decodes() {
    let (c, f) = convert("photo.heic", "png");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(ident(&c.output, "%wx%h"), "200x150");
    assert!(c.notes.iter().any(|n| n.contains("source is lossy")), "{:?}", c.notes);
}

#[test]
fn svg_to_png_keeps_transparency() {
    let (c, _) = convert("logo.svg", "png");
    assert_eq!(ident(&c.output, "%[fx:p{0,0}.a]"), "0", "corner should be transparent");
}

#[test]
fn png_to_ico_has_standard_sizes() {
    let (c, _) = convert("plasma.png", "ico");
    let sizes = ident(&c.output, "%wx%h,");
    for s in ["256x256", "48x48", "32x32", "16x16"] {
        assert!(sizes.contains(s), "{sizes}");
    }
}

#[test]
fn unicode_and_bracket_filename_works() {
    let (c, _) = convert("résumé [1].png", "jpg");
    assert_eq!(ident(&c.output, "%wx%h"), "200x150");
}

#[test]
fn every_image_source_to_png_and_jpg() {
    for f in ["plasma.png", "alpha.png", "photo.jpg", "cmyk.jpg", "photo.heic", "photo.avif", "lossless.webp", "icon.ico", "scan.bmp", "anim.gif", "multi.tiff", "logo.svg"] {
        for t in ["png", "jpg", "gif", "tiff", "webp"] {
            let src_ext = f.rsplit('.').next().unwrap();
            if fileconvert::formats::route(src_ext, t).is_none() {
                continue; // identity routes are not offered
            }
            let (c, _) = convert(f, t);
            assert!(std::fs::metadata(&c.output).unwrap().len() > 0, "{f} -> {t}");
        }
    }
}
