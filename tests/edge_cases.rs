//! Edge cases the matrix does not reach: long paths, hostile file names, and a
//! document the user already has open in Word.
mod common;
use common::matrix::hooks;
use common::*;
use fileconvert::logging::{self, history};
use fileconvert::router::{self, Job, OfficePool};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

fn exec(input: &Path, to: &str, pool: &mut OfficePool) -> router::JobResult {
    hooks();
    let job = Job { job_id: logging::new_job_id(), input: input.to_path_buf(), target_id: to.into(), debug_panic: false };
    router::execute(&job, tools(), pool)
}

#[test]
fn long_path_over_260() {
    let _g = office_lock();
    let d = tempfile::tempdir().unwrap();
    let mut dir = d.path().to_path_buf();
    while dir.as_os_str().len() < 270 {
        dir.push("a folder name long enough to pass MAX_PATH quickly");
    }
    std::fs::create_dir_all(&dir).unwrap();
    let mut pool = OfficePool::new();
    let mut fails = Vec::new();
    for (fx, ext, to) in [("plasma.png", "png", "jpg"), ("clip.mp4", "mp4", "mkv"), ("tone16.wav", "wav", "flac"), ("doc.rst", "rst", "html"), ("sample.pdf", "pdf", "txt"), ("report.docx", "docx", "pdf")] {
        let src = dir.join(format!("src.{ext}"));
        std::fs::copy(fixture(fx), &src).unwrap();
        assert!(src.as_os_str().len() > 260);
        let r = exec(&src, to, &mut pool);
        match (&r.error, &r.output) {
            (None, Some(o)) if std::fs::metadata(o).map(|m| m.len() > 0).unwrap_or(false) => {}
            _ => fails.push(format!("{ext} -> {to}: {:?} {:?}", r.error_kind, r.error)),
        }
    }
    assert!(fails.is_empty(), "long-path failures:\n{}", fails.join("\n"));
}

#[test]
fn unicode_symbol_names_all_families() {
    let _g = office_lock();
    hooks();
    let d = tempfile::tempdir().unwrap();
    let stem = "Ünï 'q' & 100% ^";
    std::fs::create_dir_all(d.path().join("img")).unwrap();
    std::fs::copy(fixtures_dir().join("img").join("fig.png"), d.path().join("img").join("fig.png")).unwrap();
    let cases = [
        ("clip.mp4", "mp4", "mkv"),
        ("tone16.wav", "wav", "flac"),
        ("plasma.png", "png", "jpg"),
        ("report.docx", "docx", "pdf"),
        ("sample.pdf", "pdf", "txt"),
        ("doc.md", "md", "html"),
        ("book.xlsx", "xlsx", "csv"),
        ("deck.pptx", "pptx", "pdf"),
    ];
    let mut fails = Vec::new();
    for (fx, ext, to) in cases {
        let src = d.path().join(format!("{stem}.{ext}"));
        std::fs::copy(fixture(fx), &src).unwrap();
        // the real exe, as Explorer runs it, sharing this binary's log home
        let st = Command::new(env!("CARGO_BIN_EXE_fileconvert")).args(["convert", "--direct", "--no-toast", "--to", to]).arg(&src).status().unwrap();
        let recs: Vec<_> = history::query(false, None).unwrap().into_iter().filter(|h| h.input == src && h.target == to).collect();
        match recs.as_slice() {
            [h] if st.success() && h.error.is_none() && h.output.as_ref().is_some_and(|o| o.exists() && o.parent() == Some(d.path())) => {}
            [h] => fails.push(format!("{ext} -> {to}: exit {st}, error {:?}, output {:?}", h.error, h.output)),
            v => fails.push(format!("{ext} -> {to}: exit {st}, {} history lines with the exact input path", v.len())),
        }
    }
    assert!(fails.is_empty(), "unicode-name failures:\n{}", fails.join("\n"));
}

/// A second Word instance (standing in for the user's) holds the document
/// open for editing; converting it must work, leave that instance running with
/// the document still open, and leave no Word of ours behind.
#[test]
fn office_file_already_open_in_user_word() {
    let _g = office_lock();
    hooks();
    let d = tempfile::tempdir().unwrap();
    let doc = d.path().join("open.docx");
    std::fs::copy(fixture("report.docx"), &doc).unwrap();
    let ready = d.path().join("ready.txt");
    let release = d.path().join("release.txt");
    let result = d.path().join("result.txt");
    let before = pids("WINWORD.EXE");
    let script = format!(
        "$ErrorActionPreference='Stop'; $w = New-Object -ComObject Word.Application; $w.DisplayAlerts = 0; \
         try {{ $null = $w.Documents.Open('{}', $false, $false, $false); Set-Content -LiteralPath '{}' 'open'; \
         $t = 0; while (-not (Test-Path -LiteralPath '{}') -and $t -lt 240) {{ Start-Sleep -Milliseconds 500; $t++ }}; \
         Set-Content -LiteralPath '{}' ('count=' + $w.Documents.Count); $w.Documents.Item(1).Close(0) }} finally {{ $w.Quit() }}",
        doc.display(),
        ready.display(),
        release.display(),
        result.display()
    );
    let mut user = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).spawn().unwrap();
    let t0 = Instant::now();
    while !ready.exists() {
        assert!(t0.elapsed() < Duration::from_secs(60), "user Word never opened the document");
        assert!(user.try_wait().unwrap().is_none(), "user Word script exited early");
        std::thread::sleep(Duration::from_millis(200));
    }
    let user_word: Vec<u32> = pids("WINWORD.EXE").into_iter().filter(|p| !before.contains(p)).collect();
    assert_eq!(user_word.len(), 1, "expected one stand-in user Word, got {user_word:?}");

    let r = {
        let mut pool = OfficePool::new();
        exec(&doc, "pdf", &mut pool)
    }; // pool dropped: our Word quits here
    let ours_gone = {
        let t = Instant::now();
        while pids("WINWORD.EXE").iter().any(|p| !before.contains(p) && !user_word.contains(p)) && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(250));
        }
        !pids("WINWORD.EXE").iter().any(|p| !before.contains(p) && !user_word.contains(p))
    };
    let user_alive = pids("WINWORD.EXE").contains(&user_word[0]);
    std::fs::write(&release, "go").unwrap();
    let st = user.wait().unwrap();
    let counted = std::fs::read_to_string(&result).unwrap_or_default();

    assert!(r.error.is_none(), "conversion of an open document failed: {r:?}");
    assert_eq!(pdf_pages(r.output.as_ref().unwrap()), 3);
    assert!(user_alive, "the user's Word was closed");
    assert!(st.success(), "user Word script failed");
    assert_eq!(counted.trim(), "count=1", "the user's document was closed under them");
    assert!(ours_gone, "our Word instance was left running");
}
