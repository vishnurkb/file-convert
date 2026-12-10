//! Explorer menu registration, against a throwaway HKCU test key.
use fileconvert::formats;
use fileconvert::registry::{command_line, install, uninstall};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

mod common;

/// `HKCU\Software\FileConvertTest\<name>\{Classes,State}`, deleted on drop.
struct TestRoot {
    name: String,
    classes: RegKey,
    state: RegKey,
}

impl TestRoot {
    fn new(name: &str) -> TestRoot {
        common::home(); // install/uninstall events go to the test home, never the real log
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let base = format!(r"Software\FileConvertTest\{name}");
        let _ = hkcu.delete_subkey_all(&base);
        let (classes, _) = hkcu.create_subkey(format!(r"{base}\Classes")).unwrap();
        let (state, _) = hkcu.create_subkey(format!(r"{base}\State")).unwrap();
        TestRoot { name: base, classes, state }
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(&self.name);
        let _ = hkcu.delete_subkey(r"Software\FileConvertTest"); // only if now empty
    }
}

fn exe() -> PathBuf {
    std::env::temp_dir().join("fc reg test").join("fileconvert.exe")
}

fn verb(classes: &RegKey, ext: &str) -> Option<RegKey> {
    classes.open_subkey(format!(r"SystemFileAssociations\.{ext}\shell\FileConvert")).ok()
}

#[test]
fn install_creates_menu_for_every_source_ext() {
    let t = TestRoot::new("install");
    let n = install(&t.classes, &t.state, &exe()).unwrap();
    let exts = formats::all_source_exts();
    assert_eq!(n, exts.len());
    for ext in &exts {
        let v = verb(&t.classes, ext).unwrap_or_else(|| panic!("no verb for .{ext}"));
        assert_eq!(v.get_value::<String, _>("MUIVerb").unwrap(), "File Convert");
        assert_eq!(v.get_value::<String, _>("SubCommands").unwrap(), "");
        assert_eq!(v.get_value::<String, _>("MultiSelectModel").unwrap(), "Player");
        let shell = v.open_subkey("shell").unwrap();
        let mut keys: Vec<String> = shell.enum_keys().map(Result::unwrap).collect();
        keys.sort(); // Explorer orders sub-verbs by key name
        let routes = formats::targets_for(ext);
        assert_eq!(keys.len(), routes.len(), ".{ext}");
        let mut separators = 0;
        for (k, r) in keys.iter().zip(&routes) {
            assert!(k.ends_with(&format!("_{}", r.target.id)), ".{ext}: {k} vs {}", r.target.id);
            let sk = shell.open_subkey(k).unwrap();
            assert_eq!(sk.get_value::<String, _>("MUIVerb").unwrap(), r.target.label);
            assert_eq!(sk.get_value::<String, _>("MultiSelectModel").unwrap(), "Player");
            let cmd: String = sk.open_subkey("command").unwrap().get_value("").unwrap();
            assert_eq!(cmd, command_line(&exe(), r.target.id));
            if let Ok(f) = sk.get_value::<u32, _>("CommandFlags") {
                assert_eq!(f, 0x20);
                separators += 1;
            }
        }
        let has_both = routes.iter().any(|r| r.target.group == 0) && routes.iter().any(|r| r.target.group == 1);
        assert_eq!(separators, usize::from(has_both), ".{ext}: one separator between lossless and lossy groups");
    }
    let mkv = formats::targets_for("mkv");
    assert_eq!(mkv[0].target.id, "mp4", "MP4 first for .mkv");
    let a = t.classes.open_subkey(r"AppUserModelId\FileConvert.App").unwrap();
    assert_eq!(a.get_value::<String, _>("DisplayName").unwrap(), "File Convert");
    let listed: Vec<String> = t.state.get_value("InstalledExts").unwrap();
    assert_eq!(listed.len(), exts.len());
}

#[test]
fn uninstall_removes_everything() {
    let t = TestRoot::new("uninstall");
    install(&t.classes, &t.state, &exe()).unwrap();
    uninstall(&t.classes, &t.state).unwrap();
    for ext in formats::all_source_exts() {
        assert!(verb(&t.classes, ext).is_none(), ".{ext} left behind");
    }
    assert!(t.classes.open_subkey(r"AppUserModelId\FileConvert.App").is_err());
    assert!(t.state.get_value::<Vec<String>, _>("InstalledExts").is_err());
    // keys we created and left empty are gone too; nothing else of ours remains
    assert_eq!(t.classes.enum_keys().count(), 0, "{:?}", t.classes.enum_keys().collect::<Vec<_>>());
}

#[test]
fn uninstall_keeps_other_apps_verbs() {
    let t = TestRoot::new("foreign");
    let (other, _) = t.classes.create_subkey(r"SystemFileAssociations\.mp4\shell\OtherApp").unwrap();
    other.set_value("MUIVerb", &"Other").unwrap();
    install(&t.classes, &t.state, &exe()).unwrap();
    uninstall(&t.classes, &t.state).unwrap();
    assert!(t.classes.open_subkey(r"SystemFileAssociations\.mp4\shell\OtherApp").is_ok());
    assert!(verb(&t.classes, "mp4").is_none());
}

#[test]
fn uninstall_removes_stale_ext() {
    let t = TestRoot::new("stale");
    let (k, _) = t.classes.create_subkey(r"SystemFileAssociations\.zzz\shell\FileConvert").unwrap();
    k.set_value("MUIVerb", &"File Convert").unwrap();
    t.state.set_value("InstalledExts", &vec!["zzz".to_string()]).unwrap();
    // a re-install drops extensions that are no longer supported
    install(&t.classes, &t.state, &exe()).unwrap();
    assert!(verb(&t.classes, "zzz").is_none());
    let (k, _) = t.classes.create_subkey(r"SystemFileAssociations\.zzz\shell\FileConvert").unwrap();
    k.set_value("MUIVerb", &"File Convert").unwrap();
    let mut listed: Vec<String> = t.state.get_value("InstalledExts").unwrap();
    listed.push("zzz".into());
    t.state.set_value("InstalledExts", &listed).unwrap();
    uninstall(&t.classes, &t.state).unwrap();
    assert!(verb(&t.classes, "zzz").is_none());
}

#[test]
fn command_line_quotes() {
    assert_eq!(command_line(Path::new(r"C:\A & B\fileconvert.exe"), "mp4"), r#""C:\A & B\fileconvert.exe" convert --to mp4 "%1""#);
}

fn argv(cmdline: &str) -> Vec<String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    let mut n = 0;
    let p = unsafe { CommandLineToArgvW(&HSTRING::from(cmdline), &mut n) };
    let v = (0..n as usize).map(|i| unsafe { (*p.add(i)).to_string().unwrap() }).collect();
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(p as _)));
    }
    v
}

#[test]
fn percent_in_path_survives_round_trip() {
    let path = r"D:\x\100% 'a'&^b.mkv";
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_fileconvert"));
    // Explorer substitutes %1 literally (REG_SZ: no %VAR% expansion)
    let line = command_line(&exe, "mp4").replace("%1", path);
    let a = argv(&line);
    assert_eq!(a[1..], ["convert", "--to", "mp4", path]);
    // and our own CLI parses those same arguments back to the same path
    let home = tempfile::tempdir().unwrap();
    let report = home.path().join("r.json");
    let st = std::process::Command::new(&exe)
        .env("FILECONVERT_HOME", home.path())
        .args(["convert", "--direct", "--no-toast", "--report"])
        .arg(&report)
        .args(&a[2..])
        .status()
        .unwrap();
    assert_eq!(st.code(), Some(2), "missing file must fail, not crash");
    let r: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(r[0]["input"].as_str().unwrap(), path);
    assert_eq!(r[0]["target"].as_str().unwrap(), "mp4");
}
