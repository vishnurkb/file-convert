//! Logging, conversion history and crash reports (spec §6a).
use fileconvert::formats::Fidelity;
use fileconvert::logging::history::{append_in, query_in, HistoryRecord};
use fileconvert::logging::retention_in;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

fn exe() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fileconvert"))
}

fn lines_in(dir: &Path) -> Vec<serde_json::Value> {
    let mut v = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().and_then(|x| x.to_str()) == Some("jsonl") {
            for l in fs::read_to_string(&p).unwrap().lines() {
                v.push(serde_json::from_str(l).unwrap_or_else(|e| panic!("bad line {l:?}: {e}")));
            }
        }
    }
    v
}

fn rec(job: &str, ok: bool) -> HistoryRecord {
    HistoryRecord {
        ts: format!("2026-12-09T10:00:0{}+05:30", job.len() % 10),
        job_id: job.into(),
        input: PathBuf::from(format!(r"D:\in\{job}.mkv")),
        input_bytes: 10,
        target: "mp4".into(),
        output: ok.then(|| PathBuf::from(format!(r"D:\in\{job}.mp4"))),
        output_bytes: ok.then_some(9),
        fidelity: ok.then_some(Fidelity::Remux),
        notes: vec![],
        error_kind: (!ok).then(|| "engine".into()),
        error: (!ok).then(|| "boom".into()),
        millis: 5,
        engines: vec!["ffmpeg 8.1".into()],
        crash_report: None,
    }
}

#[test]
fn event_lines_are_valid_json() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    let st = exe().args(["__log-spam", "3"]).env("FILECONVERT_HOME", home.path()).status().unwrap();
    assert!(st.success());
    let lines = lines_in(&home.path().join("logs"));
    let spam: Vec<_> = lines.iter().filter(|l| l["kind"] == "spam").collect();
    assert_eq!(spam.len(), 3);
    for l in spam {
        for k in ["ts", "level", "kind", "session", "pid", "version"] {
            assert!(!l[k].is_null(), "missing {k} in {l}");
        }
    }
}

#[test]
fn concurrent_appends_do_not_interleave() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    let kids: Vec<_> = (0..20)
        .map(|_| exe().args(["__log-spam", "50"]).env("FILECONVERT_HOME", home.path()).spawn().unwrap())
        .collect();
    for mut k in kids {
        assert!(k.wait().unwrap().success());
    }
    let n = lines_in(&home.path().join("logs")).iter().filter(|l| l["kind"] == "spam").count();
    assert_eq!(n, 1000);
}

#[test]
fn history_query_newest_first_and_failed_filter() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    for (j, ok) in [("a", true), ("bb", false), ("ccc", true)] {
        append_in(home.path(), &rec(j, ok)).unwrap();
    }
    let all = query_in(home.path(), false, None).unwrap();
    assert_eq!(all.iter().map(|r| r.job_id.as_str()).collect::<Vec<_>>(), ["ccc", "bb", "a"]);
    let failed = query_in(home.path(), true, None).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].error_kind.as_deref(), Some("engine"));
    assert_eq!(query_in(home.path(), false, Some(2)).unwrap().len(), 2);
}

#[test]
fn history_rotates_at_10mb() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    append_in(home.path(), &rec("old", true)).unwrap();
    let h = home.path().join("history.jsonl");
    let pad = format!("{}\n", serde_json::to_string(&rec("pad", true)).unwrap());
    let mut big = fs::read_to_string(&h).unwrap();
    while big.len() < 10 * 1024 * 1024 {
        big.push_str(&pad);
    }
    fs::write(&h, big).unwrap();
    append_in(home.path(), &rec("new", true)).unwrap();
    assert!(fs::metadata(&h).unwrap().len() < 4096, "current history must be fresh after rotation");
    let rotated: Vec<_> = fs::read_dir(home.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("history-"))
        .collect();
    assert_eq!(rotated.len(), 1);
    let q = query_in(home.path(), false, None).unwrap();
    assert_eq!(q[0].job_id, "new");
    assert_eq!(q.last().unwrap().job_id, "old");
}

#[test]
fn panic_writes_crash_report() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    let st = exe()
        .args(["convert", "--to", "mp4", "--direct", "--no-toast", "--debug-panic", "x.mkv"])
        .env("FILECONVERT_HOME", home.path())
        .status()
        .unwrap();
    assert!(!st.success());
    let crashes: Vec<_> = fs::read_dir(home.path().join("crashes")).unwrap().map(|e| e.unwrap().path()).collect();
    let txt: Vec<_> = crashes.iter().filter(|p| p.extension().unwrap() == "txt").collect();
    assert_eq!(txt.len(), 1, "{crashes:?}");
    let body = fs::read_to_string(txt[0]).unwrap();
    assert!(body.contains("debug panic"), "{body}");
    assert!(body.contains("--debug-panic"), "args missing: {body}");
    assert!(body.contains("fileconvert::"), "backtrace missing: {body}");
    let events = lines_in(&home.path().join("logs"));
    assert!(events.iter().any(|l| l["kind"] == "crash"));
}

#[test]
fn access_violation_writes_minidump() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    let st = exe()
        .args(["convert", "--to", "mp4", "--direct", "--no-toast", "--debug-access-violation", "x.mkv"])
        .env("FILECONVERT_HOME", home.path())
        .status()
        .unwrap();
    assert!(!st.success());
    let dir = home.path().join("crashes");
    let files: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    let txt = files.iter().find(|p| p.extension().unwrap() == "txt").expect("crash txt");
    let body = fs::read_to_string(txt).unwrap();
    assert!(body.contains("0xC0000005"), "{body}");
    let dmp = files.iter().find(|p| p.extension().unwrap() == "dmp").expect("minidump");
    assert!(fs::metadata(dmp).unwrap().len() > 0);
}

#[test]
fn retention_prunes_old_logs_and_excess_crashes() {
    common::home(); // in-process events go to the test home, never the real one
    let home = tempfile::tempdir().unwrap();
    let logs = home.path().join("logs");
    let crashes = home.path().join("crashes");
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&crashes).unwrap();
    fs::write(logs.join("2026-10-30.jsonl"), "{}\n").unwrap(); // 40 days before 2026-12-09
    fs::write(logs.join("2026-12-01.jsonl"), "{}\n").unwrap();
    for i in 0..60 {
        fs::write(crashes.join(format!("crash-20261201-0000{i:02}-1.txt")), "x").unwrap();
    }
    fs::write(crashes.join("crash-20261201-000000-1.dmp"), "d").unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
    retention_in(home.path(), today);
    assert!(!logs.join("2026-10-30.jsonl").exists());
    assert!(logs.join("2026-12-01.jsonl").exists());
    let txt = fs::read_dir(&crashes).unwrap().filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "txt").count();
    assert_eq!(txt, 50);
    assert!(!crashes.join("crash-20261201-000000-1.dmp").exists(), "dump of a pruned report goes too");
}

#[test]
fn closed_stdout_does_not_crash() {
    common::home();
    let home = tempfile::tempdir().unwrap();
    let mut child = exe()
        .env("FILECONVERT_HOME", home.path())
        .arg("list")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take()); // reader goes away before anything is printed
    drop(child.stderr.take());
    let st = child.wait().unwrap();
    let crashes: Vec<_> = fs::read_dir(home.path().join("crashes")).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(crashes.is_empty(), "a closed stdout produced crash reports: {crashes:?}");
    assert_eq!(st.code(), Some(0));
}
