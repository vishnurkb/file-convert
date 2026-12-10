//! Router: route lookup, temp chaining, verification, history, containment.
mod common;
use common::*;
use fileconvert::logging::{self, history};
use fileconvert::router::{self, Job, JobResult, OfficePool};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;
use std::time::{Duration, Instant};

fn hooks() {
    static H: Once = Once::new();
    H.call_once(|| {
        home();
        let ctx = logging::init(logging::Role::Cli);
        logging::crash::install_hooks(&ctx);
    });
}

fn job(input: &Path, to: &str) -> Job {
    hooks(); // test home must be set before the first logging call (new_job_id)
    Job { job_id: logging::new_job_id(), input: input.to_path_buf(), target_id: to.into(), debug_panic: false }
}

fn exec(j: &Job) -> JobResult {
    hooks();
    let mut pool = OfficePool::new();
    router::execute(j, tools(), &mut pool)
}

/// A fresh folder holding a copy of `name` (as `as_name`); returns (dir, path, original bytes).
fn staged(name: &str, as_name: &str) -> (tempfile::TempDir, PathBuf, Vec<u8>) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join(as_name);
    std::fs::copy(fixture(name), &p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    (d, p, bytes)
}

fn unchanged(p: &Path, before: &[u8]) {
    assert_eq!(std::fs::read(p).unwrap(), before, "source file must never change: {p:?}");
}

fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn chain_temp_count() -> usize {
    std::fs::read_dir(std::env::temp_dir().join("FileConvert")).map(|r| r.count()).unwrap_or(0)
}

#[test]
fn doc_to_md_chain_works_and_cleans_temp() {
    let _g = office_lock();
    let (d, src, before) = staged("report.doc", "report.doc");
    let temps = chain_temp_count();
    let r = exec(&job(&src, "md"));
    assert!(r.error.is_none(), "{r:?}");
    let out = r.output.clone().unwrap();
    assert_eq!(out, d.path().join("report.md"));
    assert!(std::fs::read_to_string(&out).unwrap().contains("FC-MARKER-ALPHA"));
    assert!(d.path().join("report_media").is_dir(), "media named after the source, not the temp docx");
    assert_eq!(chain_temp_count(), temps, "intermediate docx folder removed");
    assert_eq!(r.fidelity, Some(fileconvert::formats::Fidelity::BestEffort));
    assert_eq!(names(d.path()), ["report.doc", "report.md", "report_media"]);
    unchanged(&src, &before);
}

#[test]
fn unknown_pair_is_unsupported() {
    let (d, src, before) = staged("tone16.wav", "a.wav");
    let r = exec(&job(&src, "docx"));
    assert_eq!(r.error_kind.as_deref(), Some("unsupported"));
    assert!(r.output.is_none());
    assert_eq!(names(d.path()), ["a.wav"], "no partial left");
    unchanged(&src, &before);
}

#[test]
fn zero_byte_mp4_fails_cleanly() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("empty.mp4");
    std::fs::write(&src, b"").unwrap();
    let t0 = Instant::now();
    let r = exec(&job(&src, "mkv"));
    assert!(t0.elapsed() < Duration::from_secs(10), "took {:?}", t0.elapsed());
    assert!(r.error.is_some() && r.output.is_none(), "{r:?}");
    assert_eq!(names(d.path()), ["empty.mp4"]);
    unchanged(&src, b"");
}

#[test]
fn mkv_named_mp4_still_converts() {
    let (d, src, before) = staged("clip.mkv", "clip.mp4");
    let r = exec(&job(&src, "mov"));
    assert!(r.error.is_none(), "{r:?}");
    assert_eq!(r.output.as_deref(), Some(d.path().join("clip.mov").as_path()));
    assert!((duration(&d.path().join("clip.mov")) - duration(&src)).abs() < 0.5);
    unchanged(&src, &before);
}

#[test]
fn readonly_dir_reports_not_writable() {
    let (d, src, before) = staged("tone16.wav", "a.wav");
    let user = std::env::var("USERNAME").unwrap();
    let icacls = |args: &[&str]| assert!(Command::new("icacls").arg(d.path()).args(args).output().unwrap().status.success());
    icacls(&["/deny", &format!("{user}:(W)")]);
    let r = exec(&job(&src, "flac"));
    icacls(&["/remove:d", &user]);
    assert_eq!(r.error_kind.as_deref(), Some("not_writable"), "{r:?}");
    unchanged(&src, &before);
}

#[test]
fn batch_continues_after_one_failure() {
    let d = tempfile::tempdir().unwrap();
    let a = d.path().join("a.wav");
    let bad = d.path().join("b.wav");
    let c = d.path().join("c.wav");
    std::fs::copy(fixture("tone16.wav"), &a).unwrap();
    std::fs::write(&bad, b"RIFF not really a wave file at all").unwrap();
    std::fs::copy(fixture("tone16.wav"), &c).unwrap();
    let report = d.path().join("report.json");
    let st = Command::new(env!("CARGO_BIN_EXE_fileconvert"))
        .env("FILECONVERT_HOME", home())
        .args(["convert", "--direct", "--no-toast", "--to", "flac", "--report"])
        .arg(&report)
        .args([&a, &bad, &c])
        .status()
        .unwrap();
    assert_eq!(st.code(), Some(2));
    let results: Vec<JobResult> = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results.iter().filter(|r| r.error.is_some()).count(), 1);
    assert!(results[1].error.is_some(), "the corrupt middle file is the failure");
    assert!(d.path().join("a.flac").is_file() && d.path().join("c.flac").is_file());
    assert!(!d.path().join("b.flac").exists());
}

#[test]
fn every_job_writes_one_history_line() {
    let (_d, ok_src, _) = staged("tone16.wav", "ok.wav");
    let (_d2, bad_src, _) = staged("tone16.wav", "bad.wav");
    std::fs::write(&bad_src, b"garbage").unwrap();
    for (src, should_fail) in [(&ok_src, false), (&bad_src, true)] {
        let j = job(src, "flac");
        let r = exec(&j);
        assert_eq!(r.error.is_some(), should_fail, "{r:?}");
        let lines: Vec<_> = history::query_in(home(), false, None).unwrap().into_iter().filter(|h| h.job_id == j.job_id).collect();
        assert_eq!(lines.len(), 1, "exactly one history line for {}", j.job_id);
        let h = &lines[0];
        assert_eq!(h.input_bytes, std::fs::metadata(src).unwrap().len());
        assert_eq!(h.millis, r.millis);
        assert_eq!(h.error_kind, r.error_kind);
        assert_eq!(h.output, r.output);
        if !should_fail {
            assert!(h.engines.iter().any(|e| e.starts_with("ffmpeg ")), "{:?}", h.engines);
            assert_eq!(h.output_bytes, Some(std::fs::metadata(h.output.as_ref().unwrap()).unwrap().len()));
        }
    }
}

#[test]
fn failed_job_logs_stderr_tail() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("junk.wav");
    std::fs::write(&src, b"RIFF....WAVEjunkjunkjunk").unwrap();
    let j = job(&src, "flac");
    let r = exec(&j);
    assert_eq!(r.error_kind.as_deref(), Some("engine"), "{r:?}");
    let ev: Vec<_> = events("job_failed").into_iter().filter(|e| e["job_id"] == j.job_id.as_str()).collect();
    assert_eq!(ev.len(), 1);
    let tail = ev[0]["stderr_tail"].as_str().unwrap_or("");
    assert!(!tail.trim().is_empty(), "engine stderr kept in the log: {}", ev[0]);
}

#[test]
fn panicking_step_is_contained() {
    let (_d, src, before) = staged("tone16.wav", "p.wav");
    let mut j = job(&src, "flac");
    j.debug_panic = true;
    hooks();
    let mut pool = OfficePool::new();
    let r = router::execute(&j, tools(), &mut pool);
    assert_eq!(r.error_kind.as_deref(), Some("panic"), "{r:?}");
    let report = r.crash_report.clone().expect("crash report path");
    assert!(std::fs::read_to_string(&report).unwrap().contains(&j.job_id), "report names the job");
    assert!(r.output.is_none());
    // the same pool keeps working for the next job
    let ok = router::execute(&job(&src, "flac"), tools(), &mut pool);
    assert!(ok.error.is_none(), "{ok:?}");
    unchanged(&src, &before);
}
