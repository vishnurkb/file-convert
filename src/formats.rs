//! The FORMAT TABLE: single source of truth for the Explorer menu, the router
//! and the test matrix.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Family { Video, Audio, Image, WordDoc, Pdf, Markup, Sheet, Slides }

/// How faithful a conversion is. Ordered from best to worst so `max` = weakest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fidelity { Lossless, Remux, Lossy, BestEffort }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutKind { File, Folder }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordOp { SavePdf, SaveDocx, SaveDoc, SaveRtf, SaveOdt, SaveTxt, PdfToDocx }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcelOp { Xlsx, Xls, Ods, CsvPerSheet, Pdf }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PptOp { Pptx, Ppt, Odp, Pdf, SlidesPng, SlidesJpg }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Audio, Video, VideoGif, ExtractAudio, Image, ImagePdf,
    Word(WordOp), Excel(ExcelOp), Ppt(PptOp),
    Pandoc, Tectonic, EdgePdf, MutoolText, MutoolPages,
}

#[derive(Debug)]
pub struct Target {
    pub id: &'static str,
    pub label: &'static str,
    pub ext: &'static str,
    /// Best fidelity this target can achieve; the engine reports the actual one.
    pub fidelity: Fidelity,
    pub out: OutKind,
    /// Menu block: 0 = lossless/copy, 1 = lossy/best-effort (separator between).
    pub group: u8,
}

#[derive(Debug)]
pub struct Route {
    pub family: Family,
    pub sources: &'static [&'static str],
    pub target: &'static Target,
    pub steps: &'static [StepKind],
}

use Fidelity::*;
use OutKind::*;

const fn t(id: &'static str, label: &'static str, ext: &'static str, fidelity: Fidelity, out: OutKind) -> Target {
    let group = match fidelity { Lossless | Remux => 0, Lossy | BestEffort => 1 };
    Target { id, label, ext, fidelity, out, group }
}

// ---- source extension sets (spec §5) ----
pub const VIDEO_SRC: &[&str] = &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v", "flv", "mpg", "mpeg", "ts", "m2ts", "3gp"];
pub const AUDIO_SRC: &[&str] = &["mp3", "wav", "flac", "m4a", "aac", "ogg", "oga", "opus", "wma", "aiff", "aif", "ape", "wv"];
pub const IMAGE_SRC: &[&str] = &["png", "jpg", "jpeg", "jfif", "webp", "heic", "heif", "avif", "tif", "tiff", "bmp", "gif", "ico", "svg"];
pub const WORD_SRC: &[&str] = &["docx", "docm", "doc", "dotx", "rtf", "odt", "txt"];
const WORD_NON_DOCX: &[&str] = &["docm", "doc", "dotx", "rtf", "odt", "txt"];
pub const PDF_SRC: &[&str] = &["pdf"];
pub const MARKUP_SRC: &[&str] = &["md", "markdown", "tex", "html", "htm", "epub", "rst"];
const MARKUP_PANDOC_PDF: &[&str] = &["md", "markdown", "rst", "epub"];
pub const SHEET_SRC: &[&str] = &["xlsx", "xlsm", "xls", "csv", "ods"];
pub const SLIDES_SRC: &[&str] = &["pptx", "pptm", "ppt", "odp"];

// ---- targets ----
static V_MP4: Target = t("mp4", "MP4 (copy when possible)", "mp4", Remux, File);
static V_MKV: Target = t("mkv", "MKV (copy when possible)", "mkv", Remux, File);
static V_MOV: Target = t("mov", "MOV (copy when possible)", "mov", Remux, File);
static V_M4V: Target = t("m4v", "M4V (copy when possible)", "m4v", Remux, File);
static V_WEBM: Target = t("webm", "WebM (copy when possible)", "webm", Remux, File);
static V_AVI: Target = t("avi", "AVI", "avi", Lossy, File);
static V_WMV: Target = t("wmv", "WMV", "wmv", Lossy, File);
static V_GIF: Target = t("gif", "GIF (animated, max 15 fps)", "gif", Lossy, File);
static X_FLAC: Target = t("flac", "Extract audio: FLAC (lossless)", "flac", Lossless, File);
static X_WAV: Target = t("wav", "Extract audio: WAV (lossless)", "wav", Lossless, File);
static X_M4A: Target = t("m4a-aac", "Extract audio: M4A (copy if AAC)", "m4a", Remux, File);
static X_MP3: Target = t("mp3", "Extract audio: MP3 (320k)", "mp3", Lossy, File);
static X_OPUS: Target = t("opus", "Extract audio: Opus (192k)", "opus", Lossy, File);

static A_FLAC: Target = t("flac", "FLAC (lossless)", "flac", Lossless, File);
static A_WAV: Target = t("wav", "WAV (lossless)", "wav", Lossless, File);
static A_AIFF: Target = t("aiff", "AIFF (lossless)", "aiff", Lossless, File);
static A_ALAC: Target = t("m4a-alac", "M4A (ALAC, lossless)", "m4a", Lossless, File);
static A_MP3: Target = t("mp3", "MP3 (320k)", "mp3", Lossy, File);
static A_AAC: Target = t("m4a-aac", "M4A (AAC 256k)", "m4a", Lossy, File);
static A_OGG: Target = t("ogg", "OGG Vorbis (q8)", "ogg", Lossy, File);
static A_OPUS: Target = t("opus", "Opus (192k)", "opus", Lossy, File);
static A_WMA: Target = t("wma", "WMA (192k)", "wma", Lossy, File);

static I_PNG: Target = t("png", "PNG (lossless)", "png", Lossless, File);
static I_TIFF: Target = t("tiff", "TIFF (lossless)", "tiff", Lossless, File);
static I_BMP: Target = t("bmp", "BMP (lossless)", "bmp", Lossless, File);
static I_WEBP: Target = t("webp", "WebP (lossless if source is)", "webp", Lossless, File);
static I_AVIF: Target = t("avif", "AVIF (lossless if source is)", "avif", Lossless, File);
static I_PDF: Target = t("pdf", "PDF (lossless)", "pdf", Lossless, File);
static I_JPG: Target = t("jpg", "JPG (quality 95)", "jpg", Lossy, File);
static I_GIF: Target = t("gif", "GIF (256 colours)", "gif", Lossy, File);
static I_ICO: Target = t("ico", "ICO (16-256 px)", "ico", Lossy, File);

static W_PDF: Target = t("pdf", "PDF", "pdf", Lossless, File);
static W_DOCX: Target = t("docx", "DOCX", "docx", Lossless, File);
static W_DOC: Target = t("doc", "DOC (Word 97-2003, best-effort)", "doc", BestEffort, File);
static W_RTF: Target = t("rtf", "RTF (best-effort)", "rtf", BestEffort, File);
static W_ODT: Target = t("odt", "ODT (best-effort)", "odt", BestEffort, File);
static W_TXT: Target = t("txt", "TXT (text only)", "txt", BestEffort, File);
static W_MD: Target = t("md", "Markdown (best-effort)", "md", BestEffort, File);
static W_TEX: Target = t("tex", "LaTeX (best-effort)", "tex", BestEffort, File);
static W_HTML: Target = t("html", "HTML (best-effort)", "html", BestEffort, File);
static W_EPUB: Target = t("epub", "EPUB (best-effort)", "epub", BestEffort, File);

static P_DOCX: Target = t("docx", "DOCX (best-effort)", "docx", BestEffort, File);
static P_TXT: Target = t("txt", "TXT (text only)", "txt", BestEffort, File);
static P_PNG: Target = t("pages-png", "PNG pages (300 dpi)", "png", Lossless, Folder);
static P_JPG: Target = t("pages-jpg", "JPG pages (300 dpi)", "jpg", Lossy, Folder);

static M_PDF: Target = t("pdf", "PDF", "pdf", Lossless, File);
static M_DOCX: Target = t("docx", "DOCX (best-effort)", "docx", BestEffort, File);
static M_ODT: Target = t("odt", "ODT (best-effort)", "odt", BestEffort, File);

static S_XLSX: Target = t("xlsx", "XLSX", "xlsx", Lossless, File);
static S_PDF: Target = t("pdf", "PDF", "pdf", Lossless, File);
static S_XLS: Target = t("xls", "XLS (Excel 97-2003, best-effort)", "xls", BestEffort, File);
static S_ODS: Target = t("ods", "ODS (best-effort)", "ods", BestEffort, File);
static S_CSV: Target = t("csv", "CSV (one file per sheet)", "csv", BestEffort, Folder);

static D_PDF: Target = t("pdf", "PDF", "pdf", Lossless, File);
static D_PPTX: Target = t("pptx", "PPTX", "pptx", Lossless, File);
static D_PNG: Target = t("slides-png", "PNG slides (1920 px)", "png", Lossless, Folder);
static D_PPT: Target = t("ppt", "PPT (97-2003, best-effort)", "ppt", BestEffort, File);
static D_ODP: Target = t("odp", "ODP (best-effort)", "odp", BestEffort, File);
static D_JPG: Target = t("slides-jpg", "JPG slides (1920 px)", "jpg", Lossy, Folder);

fn build() -> Vec<Route> {
    use StepKind as S;
    use Family as F;
    let r = |family, sources, target, steps| Route { family, sources, target, steps };
    vec![
        // video (menu order = vector order within a family)
        r(F::Video, VIDEO_SRC, &V_MP4, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_MKV, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_MOV, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_M4V, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_WEBM, &[S::Video]),
        r(F::Video, VIDEO_SRC, &X_FLAC, &[S::ExtractAudio]),
        r(F::Video, VIDEO_SRC, &X_WAV, &[S::ExtractAudio]),
        r(F::Video, VIDEO_SRC, &X_M4A, &[S::ExtractAudio]),
        r(F::Video, VIDEO_SRC, &V_AVI, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_WMV, &[S::Video]),
        r(F::Video, VIDEO_SRC, &V_GIF, &[S::VideoGif]),
        r(F::Video, VIDEO_SRC, &X_MP3, &[S::ExtractAudio]),
        r(F::Video, VIDEO_SRC, &X_OPUS, &[S::ExtractAudio]),
        // audio
        r(F::Audio, AUDIO_SRC, &A_FLAC, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_WAV, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_AIFF, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_ALAC, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_MP3, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_AAC, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_OGG, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_OPUS, &[S::Audio]),
        r(F::Audio, AUDIO_SRC, &A_WMA, &[S::Audio]),
        // images
        r(F::Image, IMAGE_SRC, &I_PNG, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_TIFF, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_BMP, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_WEBP, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_AVIF, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_PDF, &[S::ImagePdf]),
        r(F::Image, IMAGE_SRC, &I_JPG, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_GIF, &[S::Image]),
        r(F::Image, IMAGE_SRC, &I_ICO, &[S::Image]),
        // word-type documents
        r(F::WordDoc, WORD_SRC, &W_PDF, &[S::Word(WordOp::SavePdf)]),
        r(F::WordDoc, WORD_SRC, &W_DOCX, &[S::Word(WordOp::SaveDocx)]),
        r(F::WordDoc, WORD_SRC, &W_DOC, &[S::Word(WordOp::SaveDoc)]),
        r(F::WordDoc, WORD_SRC, &W_RTF, &[S::Word(WordOp::SaveRtf)]),
        r(F::WordDoc, WORD_SRC, &W_ODT, &[S::Word(WordOp::SaveOdt)]),
        r(F::WordDoc, WORD_SRC, &W_TXT, &[S::Word(WordOp::SaveTxt)]),
        r(F::WordDoc, &["docx"], &W_MD, &[S::Pandoc]),
        r(F::WordDoc, &["docx"], &W_TEX, &[S::Pandoc]),
        r(F::WordDoc, &["docx"], &W_HTML, &[S::Pandoc]),
        r(F::WordDoc, &["docx"], &W_EPUB, &[S::Pandoc]),
        r(F::WordDoc, WORD_NON_DOCX, &W_MD, &[S::Word(WordOp::SaveDocx), S::Pandoc]),
        r(F::WordDoc, WORD_NON_DOCX, &W_TEX, &[S::Word(WordOp::SaveDocx), S::Pandoc]),
        r(F::WordDoc, WORD_NON_DOCX, &W_HTML, &[S::Word(WordOp::SaveDocx), S::Pandoc]),
        r(F::WordDoc, WORD_NON_DOCX, &W_EPUB, &[S::Word(WordOp::SaveDocx), S::Pandoc]),
        // pdf
        r(F::Pdf, PDF_SRC, &P_PNG, &[S::MutoolPages]),
        r(F::Pdf, PDF_SRC, &P_DOCX, &[S::Word(WordOp::PdfToDocx)]),
        r(F::Pdf, PDF_SRC, &P_TXT, &[S::MutoolText]),
        r(F::Pdf, PDF_SRC, &P_JPG, &[S::MutoolPages]),
        // markup
        r(F::Markup, &["tex"], &M_PDF, &[S::Tectonic]),
        r(F::Markup, &["html", "htm"], &M_PDF, &[S::EdgePdf]),
        r(F::Markup, MARKUP_PANDOC_PDF, &M_PDF, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &M_DOCX, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &W_HTML, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &W_MD, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &W_TEX, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &W_EPUB, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &M_ODT, &[S::Pandoc]),
        r(F::Markup, MARKUP_SRC, &W_TXT, &[S::Pandoc]),
        // spreadsheets
        r(F::Sheet, SHEET_SRC, &S_XLSX, &[S::Excel(ExcelOp::Xlsx)]),
        r(F::Sheet, SHEET_SRC, &S_PDF, &[S::Excel(ExcelOp::Pdf)]),
        r(F::Sheet, SHEET_SRC, &S_XLS, &[S::Excel(ExcelOp::Xls)]),
        r(F::Sheet, SHEET_SRC, &S_ODS, &[S::Excel(ExcelOp::Ods)]),
        r(F::Sheet, SHEET_SRC, &S_CSV, &[S::Excel(ExcelOp::CsvPerSheet)]),
        // slides
        r(F::Slides, SLIDES_SRC, &D_PDF, &[S::Ppt(PptOp::Pdf)]),
        r(F::Slides, SLIDES_SRC, &D_PPTX, &[S::Ppt(PptOp::Pptx)]),
        r(F::Slides, SLIDES_SRC, &D_PNG, &[S::Ppt(PptOp::SlidesPng)]),
        r(F::Slides, SLIDES_SRC, &D_PPT, &[S::Ppt(PptOp::Ppt)]),
        r(F::Slides, SLIDES_SRC, &D_ODP, &[S::Ppt(PptOp::Odp)]),
        r(F::Slides, SLIDES_SRC, &D_JPG, &[S::Ppt(PptOp::SlidesJpg)]),
    ]
}

fn routes() -> &'static [Route] {
    static ROUTES: OnceLock<Vec<Route>> = OnceLock::new();
    ROUTES.get_or_init(build)
}

/// Lower-cases and maps extension aliases to one spelling (jpeg -> jpg, tif -> tiff ...).
pub fn canonical_ext(ext: &str) -> String {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "jpeg" | "jfif" => "jpg".into(),
        "tif" => "tiff".into(),
        "htm" => "html".into(),
        "markdown" => "md".into(),
        "aif" => "aiff".into(),
        "oga" => "ogg".into(),
        _ => e,
    }
}

fn applies(route: &Route, ext_lower: &str) -> bool {
    route.sources.contains(&ext_lower)
        && (ext_lower == "m4a" && route.target.ext == "m4a"
            || canonical_ext(ext_lower) != route.target.ext)
        // m4a -> m4a target only when it changes codec; both m4a targets offered
}

pub fn family_of(ext: &str) -> Option<Family> {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    routes().iter().find(|r| r.sources.contains(&e.as_str())).map(|r| r.family)
}

/// Menu entries for a source extension: group 0 first, then group 1, table order within a group.
pub fn targets_for(ext: &str) -> Vec<&'static Route> {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    let mut v: Vec<&'static Route> = routes().iter().filter(|r| applies(r, &e)).collect();
    v.sort_by_key(|r| r.target.group); // stable sort keeps table order within a group
    v
}

pub fn route(src_ext: &str, target_id: &str) -> Option<&'static Route> {
    let e = src_ext.trim_start_matches('.').to_ascii_lowercase();
    routes().iter().find(|r| r.target.id == target_id && applies(r, &e))
}

pub fn all_source_exts() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = routes().iter().flat_map(|r| r.sources.iter().copied()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn all_pairs() -> Vec<(&'static str, &'static Route)> {
    let mut v = Vec::new();
    for ext in all_source_exts() {
        for r in targets_for(ext) {
            v.push((ext, r));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn no_duplicate_pairs() {
        let mut seen = HashSet::new();
        for (ext, r) in all_pairs() {
            assert!(seen.insert((ext, r.target.id)), "duplicate pair {ext} -> {}", r.target.id);
        }
    }

    #[test]
    fn no_identity_routes() {
        for (ext, r) in all_pairs() {
            if ext == "m4a" { continue; } // AAC<->ALAC inside .m4a is a real conversion
            assert_ne!(canonical_ext(ext), r.target.ext, "identity route {ext} -> {}", r.target.id);
        }
    }

    #[test]
    fn spot_checks() {
        let ids: HashSet<_> = targets_for("MKV").iter().map(|r| r.target.id).collect();
        for want in ["mp4", "webm", "gif", "mp3", "flac"] {
            assert!(ids.contains(want), "mkv missing {want}");
        }
        assert_eq!(route("pdf", "docx").unwrap().target.fidelity, Fidelity::BestEffort);
        assert_eq!(route("mp3", "flac").unwrap().target.label, "FLAC (lossless)");
        assert_eq!(route("tex", "pdf").unwrap().steps, &[StepKind::Tectonic]);
        assert_eq!(route("doc", "md").unwrap().steps.len(), 2);
        assert_eq!(family_of("jfif"), Some(Family::Image));
        assert_eq!(route("xlsx", "csv").unwrap().target.out, OutKind::Folder);
        assert!(route("mp4", "mp4").is_none());
        assert!(route("png", "docx").is_none());
    }

    #[test]
    fn every_route_has_steps() {
        for (ext, r) in all_pairs() {
            assert!(!r.steps.is_empty(), "{ext} -> {} has no steps", r.target.id);
        }
    }

    #[test]
    fn menu_groups_lossless_first() {
        let rs = targets_for("wav");
        let groups: Vec<u8> = rs.iter().map(|r| r.target.group).collect();
        let mut sorted = groups.clone();
        sorted.sort();
        assert_eq!(groups, sorted, "menu order must put group 0 before group 1");
    }
}
