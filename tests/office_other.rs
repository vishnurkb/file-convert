//! Excel and PowerPoint via COM.
mod common;
use common::*;
use fileconvert::engines::com::OfficeApp;
use fileconvert::engines::{excel, powerpoint};
use fileconvert::formats::{ExcelOp, Fidelity, PptOp};
use std::path::{Path, PathBuf};
use std::time::Duration;

const T: Duration = Duration::from_secs(180);

fn excel_app() -> OfficeApp {
    home();
    OfficeApp::start("Excel.Application", "EXCEL.EXE").expect("start Excel")
}

fn ppt_app() -> OfficeApp {
    home();
    OfficeApp::start("PowerPoint.Application", "POWERPNT.EXE").expect("start PowerPoint")
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn read_utf8(p: &Path) -> String {
    let b = std::fs::read(p).unwrap();
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b);
    String::from_utf8(b.to_vec()).expect("csv must be UTF-8")
}

fn csv_of(a: &OfficeApp, input: &Path) -> (tempfile::TempDir, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    excel::convert(a, "t", ExcelOp::CsvPerSheet, input, dir.path(), T).unwrap();
    let f = files(dir.path());
    (dir, f)
}

#[test]
fn xlsx_to_csv_one_file_per_sheet() {
    let _g = office_lock();
    let a = excel_app();
    let (dir, f) = csv_of(&a, &fixture("book.xlsx"));
    assert_eq!(f, vec!["book - Data.csv".to_string(), "book - Summary.csv".to_string()]);
    let data = read_utf8(&dir.path().join("book - Data.csv"));
    assert!(data.contains(r#""naïve, ""quoted""""#), "quoted cell round-trips: {data}");
    assert_eq!(data.lines().count(), 10);
    assert_eq!(read_utf8(&dir.path().join("book - Summary.csv")).trim(), "55");
}

#[test]
fn xlsx_to_ods_keeps_formula() {
    let _g = office_lock();
    let a = excel_app();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("book.ods");
    let fid = excel::convert(&a, "t", ExcelOp::Ods, &fixture("book.xlsx"), &out, T).unwrap();
    assert_eq!(fid, Fidelity::BestEffort);
    let content = zip_entry(&out, "content.xml");
    assert!(content.contains("SUM("), "formula kept, not just its value");
}

#[test]
fn xlsx_to_pdf_pages_ge_2() {
    let _g = office_lock();
    let a = excel_app();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("book.pdf");
    excel::convert(&a, "t", ExcelOp::Pdf, &fixture("book.xlsx"), &out, T).unwrap();
    assert!(pdf_pages(&out) >= 2, "every sheet exported");
}

#[test]
fn every_sheet_source_to_xlsx_keeps_values() {
    let _g = office_lock();
    let a = excel_app();
    for src in ["book.xls", "book.xlsm", "book.ods", "book.csv"] {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.xlsx");
        excel::convert(&a, "t", ExcelOp::Xlsx, &fixture(src), &out, T).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let (cdir, f) = csv_of(&a, &out);
        let all: String = f.iter().map(|n| read_utf8(&cdir.path().join(n))).collect();
        assert!(all.contains("naïve"), "{src}: text survives with its accent: {all}");
    }
}

#[test]
fn xlsx_to_xls_reopens() {
    let _g = office_lock();
    let a = excel_app();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("book.xls");
    excel::convert(&a, "t", ExcelOp::Xls, &fixture("book.xlsx"), &out, T).unwrap();
    let (cdir, f) = csv_of(&a, &out);
    assert_eq!(f.len(), 2);
    assert_eq!(f[1], "book - Summary.csv");
    assert_eq!(read_utf8(&cdir.path().join(&f[1])).trim(), "55");
}

#[test]
fn pptx_to_pdf_4_pages() {
    let _g = office_lock();
    let a = ppt_app();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("deck.pdf");
    let fid = powerpoint::convert(&a, "t", PptOp::Pdf, &fixture("deck.pptx"), &out, T).unwrap();
    assert_eq!(fid, Fidelity::Lossless);
    assert_eq!(pdf_pages(&out), 4);
}

#[test]
fn pptx_slides_png_4_files_1920_wide() {
    let _g = office_lock();
    let a = ppt_app();
    let dir = tempfile::tempdir().unwrap();
    powerpoint::convert(&a, "t", PptOp::SlidesPng, &fixture("deck.pptx"), dir.path(), T).unwrap();
    let f = files(dir.path());
    assert_eq!(f, ["slide-001.png", "slide-002.png", "slide-003.png", "slide-004.png"]);
    for n in &f {
        let wh = magick_out(&["identify", "-format", "%w %h", dir.path().join(n).to_str().unwrap()]);
        assert_eq!(wh, "1920 1080", "{n}");
    }
    let jdir = tempfile::tempdir().unwrap();
    let fid = powerpoint::convert(&a, "t", PptOp::SlidesJpg, &fixture("deck.pptx"), jdir.path(), T).unwrap();
    assert_eq!(fid, Fidelity::Lossy);
    assert_eq!(files(jdir.path()).len(), 4);
}

#[test]
fn pptx_to_odp_reopens_with_4_slides() {
    let _g = office_lock();
    let a = ppt_app();
    let dir = tempfile::tempdir().unwrap();
    let odp = dir.path().join("deck.odp");
    powerpoint::convert(&a, "t", PptOp::Odp, &fixture("deck.pptx"), &odp, T).unwrap();
    let pdf = dir.path().join("back.pdf");
    powerpoint::convert(&a, "t", PptOp::Pdf, &odp, &pdf, T).unwrap();
    assert_eq!(pdf_pages(&pdf), 4);
}

#[test]
fn every_slides_source_to_pptx() {
    let _g = office_lock();
    let a = ppt_app();
    for src in ["deck.ppt", "deck.pptm", "deck.odp"] {
        let dir = tempfile::tempdir().unwrap();
        let out: PathBuf = dir.path().join("out.pptx");
        powerpoint::convert(&a, "t", PptOp::Pptx, &fixture(src), &out, T).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let slides = zip_entry(&out, "docProps/app.xml");
        assert!(slides.contains("<Slides>4</Slides>"), "{src}: 4 slides");
    }
}

#[test]
fn powerpoint_already_open_refuses_and_leaves_it_alone() {
    let _g = office_lock();
    home();
    let deck = fixture("deck.pptx");
    let before = pids("POWERPNT.EXE");
    // a "user" PowerPoint with a deck open
    let mut user = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$p = New-Object -ComObject PowerPoint.Application; [void]$p.Presentations.Open('{}', -1, 0, 0); Start-Sleep 40", deck.display()),
        ])
        .spawn()
        .unwrap();
    let t0 = std::time::Instant::now();
    let user_pid = loop {
        if let Some(p) = pids("POWERPNT.EXE").into_iter().find(|p| !before.contains(p)) {
            break p;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "user PowerPoint did not start");
        std::thread::sleep(Duration::from_millis(250));
    };
    std::thread::sleep(Duration::from_secs(3)); // let the deck open
    let r = OfficeApp::start("PowerPoint.Application", "POWERPNT.EXE");
    let err = format!("{:?}", r.err().expect("must refuse a PowerPoint it did not start"));
    let alive = pids("POWERPNT.EXE").contains(&user_pid);
    let _ = user.kill();
    let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &user_pid.to_string()]).status(); // test cleanup
    wait_gone("POWERPNT.EXE", &before);
    assert!(err.contains("already open"), "{err}");
    assert!(alive, "the user's PowerPoint must survive");
}
