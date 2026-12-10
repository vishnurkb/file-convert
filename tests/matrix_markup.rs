//! Full matrix: markup sources (md, tex, html, epub, rst) to every target.
//! Run: cargo test --release --test matrix_markup
mod common;
use common::matrix::*;
use fileconvert::formats::Family;

fn markup_check(c: &Case) -> Result<(), String> {
    if c.route.target.ext == "pdf" && common::pdf_pages(c.out()) == 0 {
        return Err("pdf has no pages".into());
    }
    reopens_with(c.out(), MARKER)
}

#[test]
fn markup_matrix() {
    run_matrix(&[Family::Markup], true, markup_check);
}
