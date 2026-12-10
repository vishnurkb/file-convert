//! Full matrix: Word-type documents, PDF, spreadsheets and slides to every target.
//! Run: cargo test --release --test matrix_office -- --test-threads=1
mod common;
use common::matrix::*;
use common::*;
use fileconvert::formats::{Family, OutKind};

/// Text every fixture of the family carries.
fn marker(f: Family) -> &'static str {
    if f == Family::Sheet {
        "quoted"
    } else {
        MARKER
    }
}

pub fn doc_check(c: &Case) -> Result<(), String> {
    let out = c.out();
    let m = marker(c.route.family);
    if c.route.target.out == OutKind::Folder {
        let files = folder_files(out);
        let want = match c.id() {
            "pages-png" | "pages-jpg" => Some(pdf_pages(&c.src) as usize),
            "slides-png" | "slides-jpg" => Some(4),
            _ => None,
        };
        if files.is_empty() || want.is_some_and(|w| w != files.len()) {
            return Err(format!("folder holds {} files, want {want:?}", files.len()));
        }
        if c.id() == "csv" {
            return if files.iter().any(|f| reopens_with(f, m).is_ok()) { Ok(()) } else { Err(format!("no csv contains {m:?}")) };
        }
        for f in &files {
            dims(f).ok_or_else(|| format!("{} does not decode", f.display()))?;
        }
        return Ok(());
    }
    if c.route.target.ext == "pdf" {
        let n = pdf_pages(out);
        if n == 0 {
            return Err("pdf has no pages".into());
        }
        if c.route.family == Family::WordDoc && c.ext != "txt" && n != 3 {
            return Err(format!("pdf has {n} pages, want 3"));
        }
    }
    reopens_with(out, m)
}

#[test]
fn word_and_pdf_matrix() {
    let _g = office_lock();
    run_matrix(&[Family::WordDoc, Family::Pdf], false, doc_check);
}

#[test]
fn sheet_matrix() {
    let _g = office_lock();
    run_matrix(&[Family::Sheet], false, doc_check);
}

#[test]
fn slides_matrix() {
    let _g = office_lock();
    run_matrix(&[Family::Slides], false, doc_check);
}
