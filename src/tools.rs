//! Locate vendored engines (never PATH) and check they run.
//!
//! Explorer-launched processes inherit Explorer's PATH from login, so tools
//! installed later would be invisible; we resolve everything from `tools/`
//! next to the exe (walking up at most 3 parents, which covers
//! `target/{debug,release}` during development).

use crate::ConvertError;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct Tools {
    pub dir: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub magick: PathBuf,
    pub pandoc: PathBuf,
    pub tectonic: PathBuf,
    pub mutool: PathBuf,
    pub edge: Option<PathBuf>,
    /// Lock-file name -> pinned version (logged with every job).
    pub versions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct LockEntry {
    name: String,
    version: String,
    exes: BTreeMap<String, String>,
}

const LOCK: &str = "tools.lock.json";

fn find_tools_dir(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir.ancestors().take(4).map(|d| d.join("tools")).find(|t| t.join(LOCK).is_file())
}

impl Tools {
    pub fn locate(exe_dir: &Path) -> Result<Tools, ConvertError> {
        let dir = find_tools_dir(exe_dir).ok_or(ConvertError::MissingTool("tools"))?;
        let raw = std::fs::read_to_string(dir.join(LOCK))?;
        let text = raw.trim_start_matches('\u{feff}'); // PowerShell 5 writes a BOM
        let lock: Vec<LockEntry> =
            serde_json::from_str(text).map_err(|e| ConvertError::Verify(format!("tools.lock.json: {e}")))?;
        let mut exes = BTreeMap::new();
        let mut versions = BTreeMap::new();
        for e in lock {
            versions.insert(e.name.clone(), e.version.clone());
            for (k, rel) in e.exes {
                exes.insert(k, dir.join(rel));
            }
        }
        let get = |name: &'static str| -> Result<PathBuf, ConvertError> {
            exes.get(name).filter(|p| p.is_file()).cloned().ok_or(ConvertError::MissingTool(name))
        };
        Ok(Tools {
            ffmpeg: get("ffmpeg")?,
            ffprobe: get("ffprobe")?,
            magick: get("magick")?,
            pandoc: get("pandoc")?,
            tectonic: get("tectonic")?,
            mutool: get("mutool")?,
            edge: find_edge(),
            versions,
            dir,
        })
    }

    /// Locate relative to the running exe.
    pub fn from_current_exe() -> Result<Tools, ConvertError> {
        let exe = std::env::current_exe()?;
        Tools::locate(exe.parent().unwrap_or(Path::new(".")))
    }
}

fn find_edge() -> Option<PathBuf> {
    use winreg::enums::*;
    use winreg::RegKey;
    let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe";
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Ok(k) = RegKey::predef(hive).open_subkey(key) {
            if let Ok(p) = k.get_value::<String, _>("") {
                let p = PathBuf::from(p.trim_matches('"'));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let fallback = PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
    fallback.is_file().then_some(fallback)
}

fn capture(exe: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    if !out.status.success() {
        return Err(format!("exit {:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(s)
}

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string()
}

fn prog_id_registered(prog_id: &str) -> Result<String, String> {
    use winreg::enums::HKEY_CLASSES_ROOT;
    winreg::RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey(format!(r"{prog_id}\CLSID"))
        .map(|_| format!("{prog_id} registered"))
        .map_err(|_| format!("{prog_id} not registered (Microsoft Office missing?)"))
}

/// One row per engine: Ok(version/description) or Err(reason).
pub fn doctor(t: &Tools) -> Vec<(&'static str, Result<String, String>)> {
    let mut rows = Vec::new();
    rows.push((
        "ffmpeg",
        capture(&t.ffmpeg, &["-hide_banner", "-encoders"]).and_then(|enc| {
            let missing: Vec<_> = ["h264_nvenc", "av1_nvenc", "libmp3lame", "libopus", "libvorbis", "libvpx-vp9"]
                .into_iter()
                .filter(|e| !enc.contains(e))
                .collect();
            if missing.is_empty() {
                capture(&t.ffmpeg, &["-hide_banner", "-version"]).map(|v| first_line(&v))
            } else {
                Err(format!("encoders missing: {}", missing.join(", ")))
            }
        }),
    ));
    rows.push(("ffprobe", capture(&t.ffprobe, &["-hide_banner", "-version"]).map(|v| first_line(&v))));
    rows.push((
        "magick",
        capture(&t.magick, &["-list", "format"]).and_then(|f| {
            let ok = |fmt: &str| f.lines().any(|l| l.trim_start().starts_with(fmt));
            if ok("HEIC") && ok("AVIF") && ok("WEBP") {
                capture(&t.magick, &["-version"]).map(|v| first_line(&v))
            } else {
                Err("ImageMagick build lacks HEIC/AVIF/WEBP".into())
            }
        }),
    ));
    rows.push(("pandoc", capture(&t.pandoc, &["--version"]).map(|v| first_line(&v))));
    rows.push(("tectonic", capture(&t.tectonic, &["--version"]).map(|v| first_line(&v))));
    rows.push(("mutool", capture(&t.mutool, &["-v"]).map(|v| first_line(&v))));
    rows.push((
        "edge",
        t.edge.as_ref().map(|p| p.display().to_string()).ok_or_else(|| "Microsoft Edge not found".to_string()),
    ));
    rows.push(("word", prog_id_registered("Word.Application")));
    rows.push(("excel", prog_id_registered("Excel.Application")));
    rows.push(("powerpoint", prog_id_registered("PowerPoint.Application")));
    rows
}
