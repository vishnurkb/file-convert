//! Toast XML (pure): what the final toast says and where its buttons go.
use fileconvert::formats::Fidelity;
use fileconvert::notify::build_final_xml;
use fileconvert::router::JobResult;
use std::path::PathBuf;
use std::time::Duration;

fn ok(out: &str) -> JobResult {
    JobResult {
        job_id: "s-1".into(),
        input: PathBuf::from(r"D:\My Files\in.wav"),
        target: "flac".into(),
        output: Some(PathBuf::from(out)),
        fidelity: Some(Fidelity::Lossless),
        notes: vec![],
        error_kind: None,
        error: None,
        crash_report: None,
        millis: 700,
    }
}

fn failed(err: &str, crash: Option<&str>) -> JobResult {
    JobResult { output: None, fidelity: None, error_kind: Some("engine".into()), error: Some(err.into()), crash_report: crash.map(PathBuf::from), ..ok("") }
}

#[test]
fn final_xml_success() {
    let r = vec![ok(r"D:\My Files\café 1.flac"), ok(r"D:\My Files\b.flac"), ok(r"D:\My Files\c.flac")];
    let x = build_final_xml(&r, Duration::from_millis(2100));
    assert!(x.contains("Converted 3 file(s)"), "{x}");
    assert!(x.contains("café 1.flac · 2.1 s"), "{x}");
    assert!(x.contains(r#"content="Open folder""#), "{x}");
    assert!(x.contains("file:///D:/My%20Files"), "folder URL not percent-encoded: {x}");
    assert!(!x.contains("Open log"), "{x}");
}

#[test]
fn final_xml_failure_has_log_and_crash_buttons() {
    let r = vec![ok(r"D:\x\a.flac"), failed("ffmpeg failed: bad header", Some(r"C:\h\crashes\crash-1.txt"))];
    let x = build_final_xml(&r, Duration::from_secs(1));
    assert!(x.contains("1 of 2 failed"), "{x}");
    assert!(x.contains("ffmpeg failed: bad header"), "{x}");
    assert!(x.contains(r#"content="Open log""#), "{x}");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert!(x.contains(&format!("logs/{today}.jsonl")), "{x}");
    assert!(x.contains(r#"content="Open crash report""#), "{x}");
    assert!(x.contains("crash-1.txt"), "{x}");
    // no crash report → no crash button
    let x2 = build_final_xml(&[failed("boom", None)], Duration::from_secs(1));
    assert!(x2.contains("1 of 1 failed") && !x2.contains("Open crash report"), "{x2}");
}

#[test]
fn xml_escapes_filenames() {
    let mut a = ok(r"D:\x\<a&b>.png");
    a.notes = vec!["source is lossy \"jpg\"".into()];
    let x = build_final_xml(&[a], Duration::from_secs(1));
    assert!(x.contains("&lt;a&amp;b&gt;.png"), "{x}");
    assert!(!x.contains("<a&b>"), "{x}");
    assert!(x.contains("source is lossy &quot;jpg&quot;"), "{x}");
}
