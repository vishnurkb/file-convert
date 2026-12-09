use fileconvert::tools::{doctor, Tools};
use fileconvert::ConvertError;
use std::fs;
use std::path::Path;

fn fake_tools(root: &Path) {
    let t = root.join("tools");
    fs::create_dir_all(&t).unwrap();
    let lock = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/tools.lock.json")).unwrap();
    fs::write(t.join("tools.lock.json"), &lock).unwrap();
    for rel in ["ffmpeg/bin/ffmpeg.exe", "ffmpeg/bin/ffprobe.exe", "pandoc/pandoc.exe", "imagemagick/magick.exe", "tectonic/tectonic.exe", "mupdf/mutool.exe"] {
        let p = t.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }
}

#[test]
fn locate_walks_up() {
    let d = tempfile::tempdir().unwrap();
    fake_tools(d.path());
    let three = d.path().join("a/b/c");
    fs::create_dir_all(&three).unwrap();
    let t = Tools::locate(&three).expect("tools 3 levels up must be found");
    assert_eq!(t.ffmpeg, d.path().join("tools/ffmpeg/bin/ffmpeg.exe"));
    assert_eq!(t.versions.get("pandoc").map(String::as_str), Some("3.14"));
    let four = d.path().join("a/b/c/d");
    fs::create_dir_all(&four).unwrap();
    assert!(matches!(Tools::locate(&four), Err(ConvertError::MissingTool(_))));
}

#[test]
fn locate_reports_missing_exe_by_name() {
    let d = tempfile::tempdir().unwrap();
    fake_tools(d.path());
    fs::remove_file(d.path().join("tools/mupdf/mutool.exe")).unwrap();
    assert!(matches!(Tools::locate(d.path()), Err(ConvertError::MissingTool("mutool"))));
}

#[test]
fn doctor_all_ok() {
    let exe_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("debug");
    let t = Tools::locate(&exe_dir).expect("run scripts/setup_tools.ps1 first");
    let rows = doctor(&t);
    for (name, r) in &rows {
        assert!(r.is_ok(), "{name}: {r:?}");
    }
    let names: Vec<_> = rows.iter().map(|(n, _)| *n).collect();
    for want in ["ffmpeg", "ffprobe", "magick", "pandoc", "tectonic", "mutool", "edge", "word", "excel", "powerpoint"] {
        assert!(names.contains(&want), "doctor missing {want}");
    }
}
