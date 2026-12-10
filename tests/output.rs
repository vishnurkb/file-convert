use fileconvert::formats::route;
use fileconvert::output::plan_output;
use fileconvert::ConvertError;
use std::fs;
use std::path::Path;

fn touch(p: &Path) {
    fs::write(p, b"x").unwrap();
}

#[test]
fn first_free_name() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.mkv");
    touch(&src);
    touch(&d.path().join("a.mp4"));
    let t = route("mkv", "mp4").unwrap().target;
    let p = plan_output(&src, t).unwrap();
    assert_eq!(p.final_path, d.path().join("a (1).mp4"));
    drop(p);
    touch(&d.path().join("a (1).mp4"));
    let p = plan_output(&src, t).unwrap();
    assert_eq!(p.final_path, d.path().join("a (2).mp4"));
}

#[test]
fn commit_renames_partial() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("song.wav");
    touch(&src);
    let p = plan_output(&src, route("wav", "flac").unwrap().target).unwrap();
    let partial = p.partial.clone();
    assert!(partial.file_name().unwrap().to_string_lossy().starts_with("song.partial-"));
    assert_eq!(partial.extension().unwrap(), "flac", "engines infer format from extension");
    fs::write(&partial, b"data").unwrap();
    let out = p.commit().unwrap();
    assert_eq!(out, d.path().join("song.flac"));
    assert_eq!(fs::read(&out).unwrap(), b"data");
    assert!(!partial.exists());
}

#[test]
fn drop_without_commit_deletes_partial() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("song.wav");
    touch(&src);
    let p = plan_output(&src, route("wav", "mp3").unwrap().target).unwrap();
    let partial = p.partial.clone();
    fs::write(&partial, b"half").unwrap();
    drop(p);
    assert!(!partial.exists());
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1, "only the source remains");
}

#[test]
fn folder_collision() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("x.pdf");
    touch(&src);
    fs::create_dir(d.path().join("x_pages")).unwrap();
    let p = plan_output(&src, route("pdf", "pages-png").unwrap().target).unwrap();
    assert_eq!(p.final_path, d.path().join("x_pages (1)"));
    assert!(p.partial.is_dir());
    fs::write(p.partial.join("page-001.png"), b"p").unwrap();
    let out = p.commit().unwrap();
    assert!(out.join("page-001.png").is_file());
}

#[test]
fn unicode_and_symbols() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Résumé & 'notes' 100% ^.docx");
    touch(&src);
    let p = plan_output(&src, route("docx", "pdf").unwrap().target).unwrap();
    assert_eq!(p.final_path, d.path().join("Résumé & 'notes' 100% ^.pdf"));
}

#[test]
fn readonly_dir_is_not_writable_error() {
    let d = tempfile::tempdir().unwrap();
    let ro = d.path().join("ro");
    fs::create_dir(&ro).unwrap();
    let src = ro.join("a.wav");
    touch(&src);
    let user = std::env::var("USERNAME").unwrap();
    let deny = |args: &[&str]| {
        let st = std::process::Command::new("icacls").arg(&ro).args(args).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stdout));
    };
    deny(&["/deny", &format!("{user}:(W)")]);
    let res = plan_output(&src, route("wav", "flac").unwrap().target);
    deny(&["/remove:d", &user]);
    assert!(matches!(res, Err(ConvertError::NotWritable(_))), "got {res:?}");
}

#[test]
fn error_kind_names() {
    assert_eq!(ConvertError::Timeout { tool: "ffmpeg", secs: 1 }.kind(), "timeout");
    assert_eq!(
        ConvertError::EngineCrashed { tool: "ffmpeg", code: 0xC0000005, stderr_tail: String::new() }.kind(),
        "engine_crashed"
    );
    assert_eq!(ConvertError::PasswordProtected.kind(), "password_protected");
}

/// Raw Win32 calls stop at MAX_PATH (260) unless given a \\?\ path; std does
/// that for us, our own MoveFileExW call must too.
#[test]
fn commit_in_folder_over_260_chars() {
    let d = tempfile::tempdir().unwrap();
    let mut dir = d.path().to_path_buf();
    while dir.as_os_str().len() < 270 {
        dir.push("a folder name long enough to pass MAX_PATH quickly");
    }
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("photo.png");
    touch(&src);
    let p = plan_output(&src, route("png", "jpg").unwrap().target).unwrap();
    fs::write(&p.partial, b"x").unwrap();
    let out = p.commit().unwrap();
    assert_eq!(out, dir.join("photo.jpg"));
    assert_eq!(fs::read(&out).unwrap(), b"x");
}
