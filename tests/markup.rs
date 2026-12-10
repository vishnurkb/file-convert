//! pandoc, Tectonic, Edge and mutool engines.
mod common;
use common::*;
use fileconvert::engines::{edge, mutool, pandoc, tectonic};
use std::path::{Path, PathBuf};
use std::process::Command;

fn pdf_text(pdf: &Path) -> String {
    let out = Command::new(&tools().mutool).args(["draw", "-F", "txt", "-o", "-", pdf.to_str().unwrap()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn mutool_info(pdf: &Path) -> String {
    let out = Command::new(&tools().mutool).args(["info", pdf.to_str().unwrap()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Copy fixtures into a fresh folder so outputs land beside their source, as in real use.
fn beside(names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
    let d = tempfile::tempdir().unwrap();
    let v = names
        .iter()
        .map(|n| {
            let dst = d.path().join(Path::new(n).file_name().unwrap());
            std::fs::copy(fixture(n), &dst).unwrap();
            dst
        })
        .collect();
    (d, v)
}

#[test]
fn tex_to_pdf_contains_marker() {
    let mut c = Ctx::new(fixture("doc.tex"), target("tex", "pdf"));
    tectonic::compile(&mut c.step()).unwrap();
    let t = pdf_text(&c.output);
    assert!(t.contains("FC-MARKER-ALPHA"), "{t}");
    assert!(t.contains("café"), "unicode survives: {t}");
    assert!(c.engines.iter().any(|e| e.starts_with("tectonic ")));
}

#[test]
fn tex_relative_include_resolves() {
    let mut c = Ctx::new(fixture("doc.tex"), target("tex", "pdf"));
    tectonic::compile(&mut c.step()).unwrap();
    assert!(mutool_info(&c.output).contains("Images (1)"), "img/fig.png included relative to the .tex");
}

#[test]
fn tex_error_is_engine_error_with_log_tail() {
    let d = tempfile::tempdir().unwrap();
    let bad = d.path().join("bad.tex");
    std::fs::write(&bad, "\\documentclass{article}\\begin{document}\\undefinedmacro\\end{document}\n").unwrap();
    let mut c = Ctx::new(bad, target("tex", "pdf"));
    match tectonic::compile(&mut c.step()) {
        Err(fileconvert::ConvertError::Engine { stderr_tail, .. }) => assert!(stderr_tail.contains("undefinedmacro"), "{stderr_tail}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn md_to_docx_has_table_and_marker() {
    let mut c = Ctx::new(fixture("doc.md"), target("md", "docx"));
    pandoc::convert(&mut c.step()).unwrap();
    let xml = zip_entry(&c.output, "word/document.xml");
    assert!(xml.contains("<w:tbl>"), "table kept");
    assert!(xml.contains("FC-MARKER-ALPHA café"));
    assert!(xml.contains("<w:drawing>") || xml.contains("<pic:pic"), "image embedded (relative to the .md)");
}

#[test]
fn md_to_pdf_via_tectonic() {
    let mut c = Ctx::new(fixture("doc.md"), target("md", "pdf"));
    pandoc::convert(&mut c.step()).unwrap();
    assert!(pdf_text(&c.output).contains("FC-MARKER-ALPHA"));
}

#[test]
fn every_markup_source_keeps_marker() {
    for (src, to) in [("doc.md", "html"), ("doc.rst", "html"), ("book.epub", "html"), ("doc.tex", "html"), ("page.html", "md")] {
        let ext = Path::new(src).extension().unwrap().to_str().unwrap();
        let mut c = Ctx::new(fixture(src), target(ext, to));
        pandoc::convert(&mut c.step()).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        assert!(std::fs::read_to_string(&c.output).unwrap().contains("FC-MARKER-ALPHA"), "{src}");
    }
}

#[test]
fn md_to_txt_is_plain() {
    let mut c = Ctx::new(fixture("doc.md"), target("md", "txt"));
    pandoc::convert(&mut c.step()).unwrap();
    let t = std::fs::read_to_string(&c.output).unwrap();
    assert!(t.contains("FC-MARKER-ALPHA café") && !t.contains("<p>") && !t.contains("# Markup"), "{t}");
}

#[test]
fn docx_to_md_extracts_media_folder() {
    let (d, v) = beside(&["report.docx"]);
    let mut c = Ctx::new(v[0].clone(), target("docx", "md"));
    c.output = d.path().join("report.partial-0001.md");
    pandoc::convert(&mut c.step()).unwrap();
    let media = d.path().join("report_media");
    assert!(media.is_dir(), "media folder beside the output");
    assert!(walk(&media).iter().any(|p| p.extension().is_some_and(|e| e == "png")));
    let md = std::fs::read_to_string(&c.output).unwrap();
    assert!(md.contains("](report_media/"), "relative links: {md}");

    // second conversion: folder name taken → next free name
    let mut c2 = Ctx::new(v[0].clone(), target("docx", "md"));
    c2.output = d.path().join("report.partial-0002.md");
    pandoc::convert(&mut c2.step()).unwrap();
    assert!(d.path().join("report_media (1)").is_dir());
    let md2 = std::fs::read_to_string(&c2.output).unwrap();
    assert!(md2.contains("report_media (1)/") || md2.contains("report_media%20(1)/"), "{md2}");
}

#[test]
fn failed_pandoc_leaves_no_media_folder() {
    let (d, _) = beside(&[]);
    let bad = d.path().join("broken.docx");
    std::fs::write(&bad, b"not a zip").unwrap();
    let mut c = Ctx::new(bad, target("docx", "md"));
    c.output = d.path().join("broken.partial-0001.md");
    assert!(pandoc::convert(&mut c.step()).is_err());
    assert!(!d.path().join("broken_media").exists());
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(d).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            v.extend(walk(&p));
        } else {
            v.push(p);
        }
    }
    v
}

#[test]
fn html_to_pdf_keeps_css_colour() {
    let (_d, v) = beside(&["page.html"]);
    // a name that needs percent-encoding in the file:/// URL
    let odd = v[0].with_file_name("my page #1 & 50%.html");
    std::fs::rename(&v[0], &odd).unwrap();
    let mut c = Ctx::new(odd, target("html", "pdf"));
    edge::print_pdf(&mut c.step()).unwrap();
    assert!(pdf_text(&c.output).contains("FC-MARKER-ALPHA café"));
    let png = c.output.with_extension("png");
    let st = Command::new(&tools().mutool).args(["draw", "-r", "96", "-o", png.to_str().unwrap(), c.output.to_str().unwrap(), "1"]).status().unwrap();
    assert!(st.success());
    // box is 400x300 CSS px from the top-left margin; sample well inside it
    let px = magick_out(&[png.to_str().unwrap(), "-format", "%[fx:int(255*p{200,150}.r)] %[fx:int(255*p{200,150}.g)] %[fx:int(255*p{200,150}.b)]", "info:"]);
    let rgb: Vec<i32> = px.split_whitespace().map(|n| n.parse().unwrap()).collect();
    for (got, want) in rgb.iter().zip([0x1e, 0x90, 0xff]) {
        assert!((got - want).abs() <= 5, "pixel {rgb:?} != #1e90ff");
    }
}

#[test]
fn edge_uses_temp_profile() {
    let mut c = Ctx::new(fixture("page.html"), target("html", "pdf"));
    edge::print_pdf(&mut c.step()).unwrap();
    // only this test's Edge: others may still be running in parallel tests
    let mine = format!("--print-to-pdf={}", c.output.display());
    let spawns: Vec<_> = events("tool_spawn")
        .into_iter()
        .filter(|e| e["tool"] == "edge" && e["args"].as_array().unwrap().iter().any(|a| a.as_str() == Some(mine.as_str())))
        .collect();
    assert_eq!(spawns.len(), 1);
    for s in spawns {
        let args: Vec<String> = s["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect();
        let dir = args.iter().find_map(|a| a.strip_prefix("--user-data-dir=")).expect("explicit profile dir");
        let dir = Path::new(dir.trim_matches('"'));
        assert!(dir.starts_with(std::env::temp_dir()), "{dir:?} is a temp profile");
        let left: Vec<String> = if dir.exists() { walk(dir).iter().map(|p| p.display().to_string()).collect() } else { vec![] };
        assert!(!dir.exists(), "temp profile removed afterwards; still there: {left:?}");
    }
}

#[test]
fn pdf_pages_png_count_equals_page_count() {
    let pdf = fixture("sample.pdf");
    let n = mutool::page_count(tools(), "test", &pdf).unwrap();
    assert_eq!(n, pdf_pages(&pdf));
    for (id, ext) in [("pages-png", "png"), ("pages-jpg", "jpg")] {
        let mut c = Ctx::new(pdf.clone(), target("pdf", id));
        let dir = tempfile::tempdir().unwrap();
        c.output = dir.path().to_path_buf();
        mutool::pages(&mut c.step(), ext).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let want: Vec<String> = (1..=n).map(|i| format!("page-{i:03}.{ext}")).collect();
        assert_eq!(names, want);
        // 300 dpi: US Letter/A4 width is > 2400 px
        let w: u32 = magick_out(&["identify", "-format", "%w", dir.path().join(&names[0]).to_str().unwrap()]).trim().parse().unwrap();
        assert!(w > 2400, "{id}: {w}px wide");
    }
}

#[test]
fn pdf_to_txt_contains_marker() {
    let mut c = Ctx::new(fixture("sample.pdf"), target("pdf", "txt"));
    mutool::text(&mut c.step()).unwrap();
    let t = std::fs::read_to_string(&c.output).expect("UTF-8 text");
    assert!(t.contains("FC-MARKER-ALPHA café"), "{t}");
}
