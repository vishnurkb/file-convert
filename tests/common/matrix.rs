//! Driver for the full conversion matrix: stage one source per extension, run
//! every (source, target) pair through the router, check each output and its
//! single history line, and report every failing pair at once.
use super::*;
use fileconvert::formats::{all_pairs, Family, Route};
use fileconvert::logging::{self, history};
use fileconvert::router::{self, Job, JobResult, OfficePool};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Once;

pub const MARKER: &str = "FC-MARKER-ALPHA";
pub const TITLE: &str = "FC Title";

/// Containers whose title tag the matrix expects to survive (source and target side).
pub const TAGGED: &[&str] = &["mp4", "mkv", "mov", "m4v", "webm", "flac", "m4a", "mp3", "opus", "ogg", "oga", "wma"];

pub fn hooks() {
    static H: Once = Once::new();
    H.call_once(|| {
        home();
        let ctx = logging::init(logging::Role::Cli);
        logging::crash::install_hooks(&ctx);
    });
}

/// One finished pair, ready for a family-specific check.
pub struct Case {
    pub ext: &'static str,
    pub route: &'static Route,
    pub src: PathBuf,
    pub result: JobResult,
}

impl Case {
    pub fn id(&self) -> &'static str {
        self.route.target.id
    }
    pub fn out(&self) -> &Path {
        self.result.output.as_deref().expect("checked after success")
    }
}

/// Fixture that stands in for `ext`, or None when nothing can produce one.
pub fn source_fixture(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "mp4" => "clip.mp4",
        "mkv" => "clip.mkv",
        "mov" => "clip.mov",
        "avi" => "clip.avi",
        "webm" => "clip.webm",
        "wmv" => "clip.wmv",
        "m4v" => "clip.m4v",
        "flv" => "clip.flv",
        "mpg" => "clip.mpg",
        "mpeg" => "clip.mpeg",
        "ts" => "clip.ts",
        "m2ts" => "clip.m2ts",
        "3gp" => "clip.3gp",
        "mp3" => "tagged.mp3",
        "wav" => "tone16.wav",
        "flac" => "tone24.flac",
        "m4a" => "tone.m4a",
        "aac" => "tone.aac",
        "ogg" => "tone.ogg",
        "oga" => "tone.oga",
        "opus" => "tone.opus",
        "wma" => "tone.wma",
        "aiff" | "aif" => "tone.aiff",
        "wv" => "tone.wv",
        "ape" => return None, // ffmpeg has no APE encoder (Task 7 ruling)
        "png" => "plasma.png",
        "jpg" | "jpeg" | "jfif" => "plain.jpg",
        "webp" => "lossless.webp",
        "heic" | "heif" => "photo.heic",
        "avif" => "photo.avif",
        "tif" | "tiff" => "multi.tiff",
        "bmp" => "scan.bmp",
        "gif" => "anim.gif",
        "ico" => "icon.ico",
        "svg" => "logo.svg",
        "docx" => "report.docx",
        "docm" => "report.docm",
        "doc" => "report.doc",
        "dotx" => "report.dotx",
        "rtf" => "report.rtf",
        "odt" => "report.odt",
        "txt" => "notes.txt",
        "pdf" => "sample.pdf",
        "md" | "markdown" => "doc.md",
        "tex" => "doc.tex",
        "html" | "htm" => "page.html",
        "epub" => "book.epub",
        "rst" => "doc.rst",
        "xlsx" => "book.xlsx",
        "xlsm" => "book.xlsm",
        "xls" => "book.xls",
        "csv" => "book.csv",
        "ods" => "book.ods",
        "pptx" => "deck.pptx",
        "pptm" => "deck.pptm",
        "ppt" => "deck.ppt",
        "odp" => "deck.odp",
        other => panic!("matrix has no source fixture for .{other}"),
    })
}

/// A fresh folder holding `src.<ext>`: the fixture, given a title tag where the
/// container takes one, plus the img/ folder the markup fixtures reference.
pub fn stage(ext: &str) -> Option<(tempfile::TempDir, PathBuf)> {
    let fx = fixture(source_fixture(ext)?);
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join(format!("src.{ext}"));
    if TAGGED.contains(&ext) {
        ffmpeg(&["-i", fx.to_str().unwrap(), "-map", "0", "-c", "copy", "-metadata", &format!("title={TITLE}"), p.to_str().unwrap()]);
    } else {
        std::fs::copy(&fx, &p).unwrap();
    }
    if matches!(ext, "md" | "markdown" | "tex") {
        std::fs::create_dir_all(d.path().join("img")).unwrap();
        std::fs::copy(fixtures_dir().join("img").join("fig.png"), d.path().join("img").join("fig.png")).unwrap();
    }
    Some((d, p))
}

pub fn pairs(families: &[Family]) -> Vec<(&'static str, &'static Route)> {
    all_pairs().into_iter().filter(|(_, r)| families.contains(&r.family)).collect()
}

fn run_source(ext: &'static str, routes: &[&'static Route], pool: &mut OfficePool) -> (Vec<Case>, Vec<String>, tempfile::TempDir) {
    let mut cases = Vec::new();
    let mut fails = Vec::new();
    let Some((dir, src)) = stage(ext) else {
        eprintln!("matrix: skipped .{ext} (no fixture can be made)");
        return (cases, fails, tempfile::tempdir().unwrap());
    };
    for &route in routes {
        let job = Job { job_id: logging::new_job_id(), input: src.clone(), target_id: route.target.id.into(), debug_panic: false };
        let result = router::execute(&job, tools(), pool);
        if let Some(e) = &result.error {
            fails.push(format!("{ext} -> {}: {} {e}", route.target.id, result.error_kind.as_deref().unwrap_or("?")));
        } else {
            cases.push(Case { ext, route, src: src.clone(), result });
        }
    }
    (cases, fails, dir)
}

/// Run every pair of `families` (one thread per source extension when
/// `parallel`), apply `check` to each success, verify the history line of every
/// job, and panic once listing all failing pairs.
pub fn run_matrix(families: &[Family], parallel: bool, check: fn(&Case) -> Result<(), String>) {
    hooks();
    let mut by_ext: Vec<(&'static str, Vec<&'static Route>)> = Vec::new();
    for (ext, r) in pairs(families) {
        match by_ext.iter_mut().find(|(e, _)| *e == ext) {
            Some((_, v)) => v.push(r),
            None => by_ext.push((ext, vec![r])),
        }
    }
    let total: usize = by_ext.iter().map(|(_, v)| v.len()).sum();
    let t0 = std::time::Instant::now();
    let outcomes: Vec<(Vec<Case>, Vec<String>, tempfile::TempDir)> = if parallel {
        std::thread::scope(|s| {
            let hs: Vec<_> = by_ext.iter().map(|(ext, routes)| s.spawn(move || run_source(ext, routes, &mut OfficePool::new()))).collect();
            hs.into_iter().map(|h| h.join().expect("matrix worker panicked")).collect()
        })
    } else {
        let mut pool = OfficePool::new();
        by_ext.iter().map(|(ext, routes)| run_source(ext, routes, &mut pool)).collect()
    };
    let mut fails: Vec<String> = Vec::new();
    let mut cases: Vec<Case> = Vec::new();
    let mut dirs = Vec::new();
    for (c, f, d) in outcomes {
        cases.extend(c);
        fails.extend(f);
        dirs.push(d);
    }
    for c in &cases {
        if let Err(e) = check(c) {
            fails.push(format!("{} -> {}: {e}", c.ext, c.id()));
        }
    }
    // exactly one history line per job, matching target and fidelity
    let hist = history::query(false, None).unwrap();
    let mut by_job: HashMap<&str, Vec<&history::HistoryRecord>> = HashMap::new();
    for h in &hist {
        by_job.entry(h.job_id.as_str()).or_default().push(h);
    }
    for c in &cases {
        let recs = by_job.get(c.result.job_id.as_str()).map(Vec::as_slice).unwrap_or(&[]);
        match recs {
            [h] if h.target == c.id() && h.fidelity == c.result.fidelity && h.input == c.src => {}
            [h] => fails.push(format!("{} -> {}: history line mismatch: target {} fidelity {:?} input {:?}", c.ext, c.id(), h.target, h.fidelity, h.input)),
            _ => fails.push(format!("{} -> {}: {} history lines for job {}", c.ext, c.id(), recs.len(), c.result.job_id)),
        }
    }
    eprintln!("matrix {families:?}: {total} pairs, {} failing, {:.1} s", fails.len(), t0.elapsed().as_secs_f64());
    fails.sort();
    assert!(fails.is_empty(), "{} failing pairs:\n{}", fails.len(), fails.join("\n"));
}

// ---------- media probes ----------

/// First stream of `kind` ("video"/"audio"), cover art excluded.
pub fn stream(probe: &Value, kind: &str) -> Option<Value> {
    probe["streams"].as_array()?.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1).cloned()
}

pub fn title(probe: &Value) -> Option<String> {
    let from = |tags: &Value| tags.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case("title")).and_then(|(_, v)| v.as_str().map(str::to_string));
    from(&probe["format"]["tags"]).or_else(|| probe["streams"].as_array()?.iter().find_map(|s| from(&s["tags"])))
}

/// MD5 of the decoded first video stream (equal => same pictures).
pub fn video_md5(path: &Path) -> String {
    ff_out(&["-i", path.to_str().unwrap(), "-map", "0:v:0", "-fps_mode", "passthrough", "-f", "md5", "-"]).trim().to_string()
}

pub fn fmt_duration(probe: &Value) -> f64 {
    probe["format"]["duration"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

pub fn near(a: f64, b: f64, tol: f64, what: &str) -> Result<(), String> {
    if (a - b).abs() <= tol {
        Ok(())
    } else {
        Err(format!("{what}: {a:.3} vs {b:.3} (tolerance {tol})"))
    }
}

fn ssim_lavfi(a: &Path, b: &Path, graph: &str) -> f64 {
    let out = Command::new(&tools().ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i", a.to_str().unwrap(), "-i", b.to_str().unwrap(), "-lavfi", graph, "-f", "null", "-"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    err.rsplit("All:").next().and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

/// SSIM of `b` against `a`, frames paired by index, `pre` applied to the
/// source, best of: no shift, or one leading frame skipped on either side.
/// (A frame duplicated or dropped at the start to keep A/V sync is timing,
/// not picture quality.)
pub fn ssim_shifted(a: &Path, b: &Path, pre: &str) -> f64 {
    [(0, 0), (0, 1), (1, 0)]
        .iter()
        .map(|(sa, sb)| {
            ssim_lavfi(a, b, &format!(
                "[0:v]{pre}trim=start_frame={sa},format=yuv444p,settb=1/1000,setpts=N[a];[1:v]trim=start_frame={sb},format=yuv444p,settb=1/1000,setpts=N[b];[a][b]ssim"
            ))
        })
        .fold(0.0, f64::max)
}

/// Luma SSIM of two still images (RGB inputs converted first: on RGB the
/// filter reports R/G/B, not Y).
pub fn image_ssim_y(a: &Path, b: &Path) -> f64 {
    let out = Command::new(&tools().ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i", a.to_str().unwrap(), "-i", b.to_str().unwrap(), "-lavfi", "[0:v]format=yuv444p[a];[1:v]format=yuv444p[b];[a][b]ssim", "-f", "null", "-"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    err.rsplit("Y:").next().and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

/// Number of frames (pages, sizes) in an image file.
pub fn frame_count(p: &Path) -> usize {
    magick_out(&["identify", "-format", "%p\n", p.to_str().unwrap()]).lines().count()
}

/// SSIM of a GIF against its source resampled to the GIF's rate and size.
pub fn gif_ssim(src: &Path, gif: &Path, w: u64, h: u64) -> f64 {
    ssim_shifted(src, gif, &format!("fps=100/7,scale={w}:{h},"))
}

/// Video length as decoded frames over frame rate (container durations add
/// audio priming and preroll that no player shows).
pub fn video_frames_duration(path: &Path) -> f64 {
    let out = Command::new(&tools().ffprobe)
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries", "stream=nb_read_frames,r_frame_rate", "-of", "json", path.to_str().unwrap()])
        .output()
        .unwrap();
    let j: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    let s = &j["streams"][0];
    let n: f64 = s["nb_read_frames"].as_str().and_then(|n| n.parse().ok()).unwrap_or(0.0);
    let rate = s["r_frame_rate"].as_str().unwrap_or("0/1");
    let (num, den) = rate.split_once('/').unwrap_or((rate, "1"));
    let fps = num.parse::<f64>().unwrap_or(0.0) / den.parse::<f64>().unwrap_or(1.0);
    if fps > 0.0 { n / fps } else { 0.0 }
}

/// Length of the first audio stream as decoded samples over sample rate
/// (ffmpeg's `time=` adds rounded packet durations and overstates WMA).
pub fn audio_decoded_duration(path: &Path) -> f64 {
    let p = probe_json(path);
    let rate: f64 = stream(&p, "audio").and_then(|a| a["sample_rate"].as_str().and_then(|r| r.parse().ok())).unwrap_or(0.0);
    let out = Command::new(&tools().ffmpeg)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i", path.to_str().unwrap(), "-map", "0:a:0", "-ac", "1", "-c:a", "pcm_s16le", "-f", "s16le", "-"])
        .output()
        .unwrap();
    if rate > 0.0 { out.stdout.len() as f64 / 2.0 / rate } else { 0.0 }
}

/// Packets equal (stream copy) or, when the muxer rewrote the bitstream
/// framing (ADTS, Annex B), decoded content equal.
pub fn same_stream(a: &Path, b: &Path, kind: &str) -> bool {
    let spec = if kind == "video" { "0:v:0" } else { "0:a:0" };
    if stream_hash(a, spec) == stream_hash(b, spec) {
        return true;
    }
    if kind == "video" { video_md5(a) == video_md5(b) } else { pcm_md5(a) == pcm_md5(b) }
}

// ---------- image probes ----------

/// Width and height of frame 0.
pub fn dims(path: &Path) -> Option<(u32, u32)> {
    let out = Command::new(&tools().magick).args(["identify", "-format", "%w %h\n", &format!("{}[0]", path.display())]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.lines().next()?.split_whitespace().map(|n| n.parse().ok());
    Some((it.next()??, it.next()??))
}

/// Frame 0 of `path` flattened on white, resized to w x h, as a PNG in `dir`.
pub fn flat_png(path: &Path, w: u32, h: u32, dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    magick(&[&format!("{}[0]", path.display()), "-background", "white", "-flatten", "-resize", &format!("{w}x{h}!"), p.to_str().unwrap()]);
    p
}

pub fn frame0(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}[0]", path.display()))
}

// ---------- document probes ----------

pub fn pdf_text(path: &Path) -> String {
    let d = tempfile::tempdir().unwrap();
    let t = d.path().join("t.txt");
    let out = Command::new(&tools().mutool).args(["draw", "-q", "-F", "txt", "-o", t.to_str().unwrap(), path.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "mutool draw txt {path:?}: {}", String::from_utf8_lossy(&out.stderr));
    std::fs::read_to_string(&t).unwrap_or_default()
}

fn has_bytes(hay: &[u8], needle: &str) -> bool {
    let a = needle.as_bytes();
    let w: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    hay.windows(a.len()).any(|x| x == a) || hay.windows(w.len()).any(|x| x == w.as_slice())
}

/// The file reopens in a reader for its format and contains `marker`.
pub fn reopens_with(path: &Path, marker: &str) -> Result<(), String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let text = match ext.as_str() {
        "pdf" => pdf_text(path),
        "docx" | "odt" | "epub" | "rtf" => {
            let out = Command::new(&tools().pandoc).args([path.to_str().unwrap(), "-t", "plain"]).output().unwrap();
            if !out.status.success() {
                return Err(format!("pandoc cannot reopen it: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
        "md" | "tex" | "html" | "txt" | "csv" => String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned(),
        "xlsx" | "ods" | "pptx" | "odp" => {
            let out = Command::new("tar").args(["-xOf", path.to_str().unwrap()]).output().unwrap();
            if !out.status.success() {
                return Err("not a readable zip package".into());
            }
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
        "doc" | "xls" | "ppt" => {
            let b = std::fs::read(path).unwrap();
            if !b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
                return Err("not an OLE compound file".into());
            }
            return if has_bytes(&b, marker) { Ok(()) } else { Err(format!("marker {marker:?} not found")) };
        }
        other => return Err(format!("no reader for .{other}")),
    };
    if text.contains(marker) {
        Ok(())
    } else {
        Err(format!("marker {marker:?} not found ({} chars read)", text.len()))
    }
}

pub fn folder_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}
