//! Hidden process runner: timeouts, exit-code mapping, crash reports, logging.
use fileconvert::proc::run;
use fileconvert::ConvertError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// All tests in this binary share one temp FILECONVERT_HOME (env is process-global).
fn home() -> &'static Path {
    static H: OnceLock<PathBuf> = OnceLock::new();
    H.get_or_init(|| {
        let d = tempfile::tempdir().unwrap().keep();
        std::env::set_var("FILECONVERT_HOME", &d);
        d
    })
}

fn os(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsString::from).collect()
}

fn cmd() -> PathBuf {
    PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()))
}

fn count_ping() -> usize {
    let out = std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq PING.EXE", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).matches("PING.EXE").count()
}

#[test]
fn timeout_kills_child() {
    home();
    let before = count_ping();
    let t0 = Instant::now();
    let r = run("t1", "ping", Path::new(r"C:\Windows\System32\PING.EXE"), &os(&["-n", "30", "127.0.0.1"]), None, Duration::from_secs(1));
    assert!(matches!(r, Err(ConvertError::Timeout { tool: "ping", secs: 1 })), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(count_ping(), before, "ping child must be killed");
}

#[test]
fn nonzero_exit_is_engine_error() {
    home();
    let r = run("t2", "cmd", &cmd(), &os(&["/c", "echo oops 1>&2 & exit 3"]), None, Duration::from_secs(10));
    match r {
        Err(ConvertError::Engine { tool: "cmd", code: Some(3), stderr_tail }) => assert!(stderr_tail.contains("oops")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn ntstatus_exit_is_engine_crash_with_report() {
    let h = home();
    let r = run("t3", "cmd", &cmd(), &os(&["/c", "exit -1073741819"]), None, Duration::from_secs(10));
    assert!(matches!(r, Err(ConvertError::EngineCrashed { code: 0xC0000005, .. })), "{r:?}");
    let report = fileconvert::logging::crash::take_last_report().expect("report path recorded");
    assert!(report.starts_with(h));
    let body = std::fs::read_to_string(report).unwrap();
    assert!(body.contains("0xC0000005") && body.contains("job: t3"), "{body}");
}

#[test]
fn ffmpeg_style_negative_exit_is_not_a_crash() {
    home();
    // AVERROR(EINVAL) = -22 -> 0xFFFFFFEA: an ordinary failure, not an NTSTATUS crash
    let r = run("t4", "cmd", &cmd(), &os(&["/c", "exit -22"]), None, Duration::from_secs(10));
    assert!(matches!(r, Err(ConvertError::Engine { code: Some(-22), .. })), "{r:?}");
}

#[test]
fn args_with_quotes_and_ampersand_pass_verbatim() {
    home();
    let tricky = ["a&b", "'c'", "d \"e\"", "100% ^x", "Résumé"];
    let mut args = os(&["__echo-args"]);
    args.extend(tricky.iter().map(OsString::from));
    let out = run("t5", "self", Path::new(env!("CARGO_BIN_EXE_fileconvert")), &args, None, Duration::from_secs(10)).unwrap();
    let got: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got, tricky);
}

#[test]
fn spawn_and_exit_logged() {
    let h = home();
    run("t6", "cmd", &cmd(), &os(&["/c", "exit 0"]), None, Duration::from_secs(10)).unwrap();
    let mut kinds = Vec::new();
    for e in std::fs::read_dir(h.join("logs")).unwrap() {
        for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            if v["job_id"] == "t6" {
                kinds.push(v["kind"].as_str().unwrap().to_string());
            }
        }
    }
    assert_eq!(kinds, ["tool_spawn", "tool_exit"]);
}
