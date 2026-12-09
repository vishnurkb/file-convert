//! Word via COM. Run with `--test-threads=1` (one Word at a time).
mod common;
use common::*;
use fileconvert::engines::com::OfficeApp;
use fileconvert::engines::word;
use fileconvert::formats::{Fidelity, WordOp};
use fileconvert::ConvertError;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const T: Duration = Duration::from_secs(120);

fn app() -> OfficeApp {
    home();
    OfficeApp::start("Word.Application", "WINWORD.EXE").expect("start Word")
}

fn out(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

#[test]
fn docx_to_pdf_page_count_matches_word() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    let o = out(&d, "r.pdf");
    let f = word::convert(&a, "t", WordOp::SavePdf, &fixture("report.docx"), &o, T).unwrap();
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pdf_pages(&o), 3);
}

#[test]
fn every_word_source_to_docx_keeps_marker() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    for src in ["report.doc", "report.docm", "report.dotx", "report.rtf", "report.odt", "notes.txt"] {
        let o = out(&d, &format!("{src}.docx"));
        word::convert(&a, "t", WordOp::SaveDocx, &fixture(src), &o, T).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(doc_text(&o).contains("FC-MARKER-ALPHA"), "{src}");
    }
}

#[test]
fn docx_to_odt_and_back_keeps_marker() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    let odt = out(&d, "r.odt");
    assert_eq!(word::convert(&a, "t", WordOp::SaveOdt, &fixture("report.docx"), &odt, T).unwrap(), Fidelity::BestEffort);
    let back = out(&d, "back.docx");
    word::convert(&a, "t", WordOp::SaveDocx, &odt, &back, T).unwrap();
    assert!(doc_text(&back).contains("FC-MARKER-ALPHA café"));
}

#[test]
fn docx_to_doc_and_rtf() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    for (op, ext) in [(WordOp::SaveDoc, "doc"), (WordOp::SaveRtf, "rtf")] {
        let o = out(&d, &format!("r.{ext}"));
        word::convert(&a, "t", op, &fixture("report.docx"), &o, T).unwrap();
        assert!(std::fs::metadata(&o).unwrap().len() > 1000, "{ext}");
    }
}

#[test]
fn txt_output_is_utf8_with_marker() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    let o = out(&d, "r.txt");
    word::convert(&a, "t", WordOp::SaveTxt, &fixture("report.docx"), &o, T).unwrap();
    let bytes = std::fs::read(&o).unwrap();
    let text = String::from_utf8(bytes).expect("utf-8");
    assert!(text.contains("FC-MARKER-ALPHA café naïve"), "{text}");
}

#[test]
fn pdf_to_docx_best_effort_contains_marker() {
    let _g = office_lock();
    let a = app();
    let d = tempfile::tempdir().unwrap();
    let o = out(&d, "r.docx");
    let f = word::convert(&a, "t", WordOp::PdfToDocx, &fixture("sample.pdf"), &o, T).unwrap();
    assert_eq!(f, Fidelity::BestEffort);
    assert!(doc_text(&o).contains("FC-MARKER-ALPHA"));
}

#[test]
fn input_open_elsewhere_still_converts() {
    let _g = office_lock();
    // A stale/foreign "~$" owner file next to the input must not trigger a hidden "file in use" prompt.
    let a = app();
    let d = tempfile::tempdir().unwrap();
    let src = out(&d, "open.docx");
    std::fs::copy(fixture("report.docx"), &src).unwrap();
    std::fs::write(out(&d, "~$open.docx"), b"\x0bsomeone else").unwrap();
    let o = out(&d, "open.pdf");
    let t0 = Instant::now();
    word::convert(&a, "t", WordOp::SavePdf, &src, &o, Duration::from_secs(60)).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(30));
}

#[test]
fn password_docx_fails_fast() {
    let _g = office_lock();
    let a = app();
    let pid = a.pid;
    let d = tempfile::tempdir().unwrap();
    let t0 = Instant::now();
    let r = word::convert(&a, "t", WordOp::SavePdf, &fixture("locked.docx"), &out(&d, "x.pdf"), T);
    assert!(matches!(r, Err(ConvertError::PasswordProtected)), "{r:?}");
    assert_eq!(r.unwrap_err().kind(), "password_protected");
    assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
    drop(a);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!pids("WINWORD.EXE").contains(&pid), "our Word must be gone after drop");
}

#[test]
fn timeout_kills_only_our_word() {
    let _g = office_lock();
    let a = app();
    let pid = a.pid;
    let d = tempfile::tempdir().unwrap();
    let r = word::convert(&a, "t", WordOp::SavePdf, &fixture("report.docx"), &out(&d, "x.pdf"), Duration::from_millis(1));
    assert!(matches!(r, Err(ConvertError::Timeout { .. })), "{r:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!pids("WINWORD.EXE").contains(&pid));
}

#[test]
fn user_word_instance_untouched() {
    let _g = office_lock();
    let h = home();
    let before = pids("WINWORD.EXE");
    // A "user" Word: visible (minimised) with an unsaved document, held by a sleeping PowerShell.
    let mut user_ps = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "$w = New-Object -ComObject Word.Application; $w.Visible = $true; $w.WindowState = 2; \
             $d = $w.Documents.Add(); $d.Content.Text = 'user unsaved text'; Start-Sleep 300",
        ])
        .spawn()
        .unwrap();
    let t0 = Instant::now();
    let user_pid = loop {
        if let Some(p) = pids("WINWORD.EXE").into_iter().find(|p| !before.contains(p)) {
            break p;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "user Word did not start");
        std::thread::sleep(Duration::from_millis(200));
    };
    std::thread::sleep(Duration::from_secs(3)); // let it finish starting

    let ours;
    {
            let a = app();
        ours = a.pid;
        assert_ne!(ours, user_pid);
        let d = tempfile::tempdir().unwrap();
        word::convert(&a, "t", WordOp::SavePdf, &fixture("report.docx"), &out(&d, "u.pdf"), T).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    let now = pids("WINWORD.EXE");
    let user_alive = now.contains(&user_pid);
    let ours_gone = !now.contains(&ours);

    // cleanup the test-created "user" instance
    let _ = user_ps.kill();
    let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &user_pid.to_string()]).status();

    assert!(user_alive, "user Word must survive");
    assert!(ours_gone, "our Word must be gone");
    let mut office_pids = Vec::new();
    for e in std::fs::read_dir(h.join("logs")).unwrap() {
        for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            if v["kind"].as_str().is_some_and(|k| k.starts_with("office_")) {
                if let Some(p) = v["pid_office"].as_u64() {
                    office_pids.push(p as u32);
                }
            }
        }
    }
    assert!(office_pids.contains(&ours));
    assert!(!office_pids.contains(&user_pid), "never logged/touched the user's Word");
}

#[test]
fn drop_with_foreign_document_hands_over_instead_of_quitting() {
    let _g = office_lock();
    let a = app();
    let pid = a.pid;
    // simulate a user document routed into our instance
    let docs = a.app.get("Documents").unwrap().disp("Documents").unwrap();
    docs.call("Add", &[]).unwrap();
    assert_eq!(a.open_documents(), 1);
    drop(docs);
    drop(a);
    std::thread::sleep(Duration::from_secs(2));
    let alive = pids("WINWORD.EXE").contains(&pid);
    let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).status(); // test cleanup
    assert!(alive, "a Word holding someone's document must not be quit");
}
