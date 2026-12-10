//! Single-instance runner: many `convert` processes, one runner, per-engine queues.
mod common;
use common::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

fn spawn(home: &Path, to: &str, files: &[PathBuf]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_fileconvert"))
        .env("FILECONVERT_HOME", home)
        .args(["convert", "--no-toast", "--to", to])
        .args(files)
        .spawn()
        .unwrap()
}

fn lines(home: &Path, kind: &str) -> Vec<serde_json::Value> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(home.join("logs")).unwrap() {
        for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
            let j: serde_json::Value = serde_json::from_str(l).unwrap();
            if j["kind"] == kind {
                v.push(j);
            }
        }
    }
    v
}

fn alive(c: &mut Child) -> bool {
    c.try_wait().unwrap().is_none()
}

fn wait_all(children: &mut [Child], limit: Duration) {
    let t0 = Instant::now();
    while children.iter_mut().any(alive) {
        assert!(t0.elapsed() < limit, "processes still running after {limit:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn thirty_processes_one_runner() {
    let home = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let inputs: Vec<PathBuf> = (0..30)
        .map(|i| {
            let p = d.path().join(format!("in{i:02}.wav"));
            std::fs::copy(fixture("tone16.wav"), &p).unwrap();
            p
        })
        .collect();
    let t0 = Instant::now();
    let mut kids: Vec<Child> = inputs.iter().map(|p| spawn(home.path(), "flac", std::slice::from_ref(p))).collect();
    assert!(t0.elapsed() < Duration::from_millis(1500), "spawning took {:?}", t0.elapsed());
    std::thread::sleep(Duration::from_secs(3).saturating_sub(t0.elapsed()));
    let survivors = kids.iter_mut().map(alive).filter(|a| *a).count();
    assert!(survivors <= 1, "{survivors} processes alive after 3 s (only the runner may remain)");
    wait_all(&mut kids, Duration::from_secs(60));

    for p in &inputs {
        assert!(p.with_extension("flac").is_file(), "missing output for {p:?}");
    }
    let mut names: Vec<String> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names.len(), 60, "30 inputs + 30 outputs, no duplicates or partials: {names:?}");
    let hist = fileconvert::logging::history::query_in(home.path(), false, None).unwrap();
    assert_eq!(hist.len(), 30);
    assert!(hist.iter().all(|h| h.error.is_none()), "{hist:?}");
    assert_eq!(lines(home.path(), "runner_start").len(), 1);
    assert_eq!(lines(home.path(), "client_handoff").len(), 29);
    assert_eq!(lines(home.path(), "runner_stop").len(), 1);
}

#[test]
fn small_images_not_blocked_by_big_video() {
    let home = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let big = d.path().join("big.mkv");
    std::fs::copy(fixture("big.mkv"), &big).unwrap();
    let pngs: Vec<PathBuf> = (0..5)
        .map(|i| {
            let p = d.path().join(format!("img{i}.png"));
            std::fs::copy(fixture("plasma.png"), &p).unwrap();
            p
        })
        .collect();
    let mut kids = vec![spawn(home.path(), "webm", &[big.clone()])];
    std::thread::sleep(Duration::from_millis(300));
    kids.push(spawn(home.path(), "jpg", &pngs));
    wait_all(&mut kids, Duration::from_secs(600));

    let done = lines(home.path(), "job_done");
    let ts = |input: &Path| -> String {
        done.iter().find(|e| e["output"].as_str().is_some_and(|o| Path::new(o).file_stem() == input.file_stem())).map(|e| e["ts"].as_str().unwrap().to_string()).unwrap_or_else(|| panic!("no job_done for {input:?}"))
    };
    let video_done = ts(&big);
    for p in &pngs {
        assert!(ts(p) < video_done, "{p:?} waited for the video");
    }
    let queued = lines(home.path(), "job_queued");
    assert!(queued.iter().any(|e| e["queue"] == "nvenc"));
    assert!(queued.iter().any(|e| e["queue"] == "cpu"));
}

#[test]
fn runner_exits_after_idle() {
    let home = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("one.wav");
    std::fs::copy(fixture("tone16.wav"), &p).unwrap();
    let t0 = Instant::now();
    let mut c = vec![spawn(home.path(), "flac", &[p.clone()])];
    wait_all(&mut c, Duration::from_secs(30));
    assert!(t0.elapsed() < Duration::from_secs(15), "runner took {:?}", t0.elapsed());
    assert!(p.with_extension("flac").is_file());
    let stop = lines(home.path(), "runner_stop");
    assert_eq!(stop.len(), 1);
    // idle wait (2 s) is what keeps the runner alive after the last job, not more
    let ts = |e: &serde_json::Value| chrono::DateTime::parse_from_rfc3339(e["ts"].as_str().unwrap()).unwrap();
    let done = lines(home.path(), "job_done");
    let gap = ts(&stop[0]) - ts(done.last().unwrap());
    assert!(gap >= chrono::Duration::milliseconds(1900) && gap < chrono::Duration::milliseconds(3000), "runner stopped {gap:?} after the last job");
}
