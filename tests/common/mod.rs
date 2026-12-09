//! Shared test helpers: lazily generated fixtures, engine context, media checks.
#![allow(dead_code)]
use fileconvert::engines::StepCtx;
use fileconvert::formats::{route, Target};
use fileconvert::tools::Tools;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

pub fn tools() -> &'static Tools {
    static T: OnceLock<Tools> = OnceLock::new();
    T.get_or_init(|| Tools::locate(&Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug")).expect("run scripts/setup_tools.ps1"))
}

/// One temp FILECONVERT_HOME per test binary (env vars are process-global).
pub fn home() -> &'static Path {
    static H: OnceLock<PathBuf> = OnceLock::new();
    H.get_or_init(|| {
        let d = tempfile::tempdir().unwrap().keep();
        std::env::set_var("FILECONVERT_HOME", &d);
        d
    })
}

pub fn fixtures_dir() -> PathBuf {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn ffmpeg(args: &[&str]) {
    let out = Command::new(&tools().ffmpeg).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().unwrap();
    assert!(out.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn ff_out(args: &[&str]) -> String {
    let out = Command::new(&tools().ffmpeg).args(["-hide_banner", "-nostdin", "-v", "error"]).args(args).output().unwrap();
    assert!(out.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Generate `name` into fixtures/ once (atomic rename), return its path.
pub fn fixture(name: &str) -> PathBuf {
    static GEN: Mutex<()> = Mutex::new(());
    // Build inputs first: the lock below is not reentrant.
    for dep in deps(name) {
        fixture(dep);
    }
    let path = fixtures_dir().join(name);
    let _g = GEN.lock().unwrap_or_else(|e| e.into_inner());
    if path.exists() {
        return path;
    }
    let ext = Path::new(name).extension().unwrap().to_str().unwrap();
    let tmp = fixtures_dir().join(format!("tmp-{name}"));
    let t = tmp.to_str().unwrap();
    let sine = "sine=frequency=440:duration=3:sample_rate=48000";
    match name {
        "cover.jpg" => ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", t]),
        "tone16.wav" => ffmpeg(&["-f", "lavfi", "-i", sine, "-ac", "2", "-c:a", "pcm_s16le", t]),
        "tone24.wav" => ffmpeg(&["-f", "lavfi", "-i", sine, "-ac", "2", "-c:a", "pcm_s24le", t]),
        "noise.wav" => ffmpeg(&["-f", "lavfi", "-i", "anoisesrc=d=3:c=white:r=48000", "-ac", "2", "-c:a", "pcm_s16le", t]),
        "tone24.flac" => ffmpeg(&["-i", fixtures_dir().join("tone24.wav").to_str().unwrap(), "-c:a", "flac", t]),
        "tone.aiff" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "pcm_s16be", t]),
        "tone.wv" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "wavpack", t]),
        "tagged.mp3" => ffmpeg(&[
            "-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-i", fixtures_dir().join("cover.jpg").to_str().unwrap(),
            "-map", "0:a", "-map", "1:v", "-c:a", "libmp3lame", "-b:a", "192k", "-c:v", "copy",
            "-disposition:v", "attached_pic", "-id3v2_version", "3", "-metadata", "title=FC Title", t,
        ]),
        "tone.m4a" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "aac", "-b:a", "192k", "-metadata", "title=FC Title", t]),
        "alac.m4a" => ffmpeg(&["-i", fixtures_dir().join("tone24.wav").to_str().unwrap(), "-c:a", "alac", t]),
        "tone.aac" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "aac", "-b:a", "192k", "-f", "adts", t]),
        "tone.ogg" | "tone.oga" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "libvorbis", "-q:a", "5", "-f", "ogg", t]),
        "tone.opus" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "libopus", "-b:a", "128k", t]),
        "tone.wma" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "wmav2", "-b:a", "128k", t]),
        other => panic!("no recipe for fixture {other} (.{ext})"),
    }
    std::fs::rename(&tmp, &path).unwrap();
    path
}

fn deps(name: &str) -> &'static [&'static str] {
    match name {
        "tone24.flac" | "alac.m4a" => &["tone24.wav"],
        "tagged.mp3" => &["tone16.wav", "cover.jpg"],
        "tone.aiff" | "tone.wv" | "tone.m4a" | "tone.aac" | "tone.ogg" | "tone.oga" | "tone.opus" | "tone.wma" => &["tone16.wav"],
        _ => &[],
    }
}

pub fn target(src_ext: &str, id: &str) -> &'static Target {
    route(src_ext, id).unwrap_or_else(|| panic!("no route {src_ext} -> {id}")).target
}

/// Owned pieces a StepCtx borrows.
pub struct Ctx {
    pub input: PathBuf,
    pub output: PathBuf,
    pub target: &'static Target,
    pub notes: Vec<String>,
    pub engines: Vec<String>,
    _dir: tempfile::TempDir,
}

impl Ctx {
    pub fn new(input: PathBuf, target: &'static Target) -> Ctx {
        home();
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join(format!("out.{}", target.ext));
        Ctx { input, output, target, notes: vec![], engines: vec![], _dir: dir }
    }
    pub fn step(&mut self) -> StepCtx<'_> {
        StepCtx {
            job_id: "test",
            tools: tools(),
            input: &self.input,
            output: &self.output,
            target: self.target,
            notes: &mut self.notes,
            engines: &mut self.engines,
        }
    }
}

/// MD5 of the first audio stream decoded to s32 (identical for bit-exact audio).
pub fn pcm_md5(path: &Path) -> String {
    ff_out(&["-i", path.to_str().unwrap(), "-map", "0:a:0", "-c:a", "pcm_s32le", "-f", "md5", "-"]).trim().to_string()
}

pub fn probe_json(path: &Path) -> serde_json::Value {
    let out = Command::new(&tools().ffprobe)
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", path.to_str().unwrap()])
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

pub fn duration(path: &Path) -> f64 {
    probe_json(path)["format"]["duration"].as_str().unwrap().parse().unwrap()
}
