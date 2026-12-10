//! The Explorer "File Convert" submenu (classic menu: "Show more options" /
//! Shift+right-click on Windows 11), registered per user under
//! `Software\Classes`, no admin needed.
//!
//! Per source extension: `SystemFileAssociations\.<ext>\shell\FileConvert`
//! with one sub-verb per target, `<NN>_<id>` so Explorer's by-name ordering
//! keeps the format table's order; a separator (`CommandFlags=0x20`) sits
//! between the lossless and the lossy group. The extensions written are kept
//! in `InstalledExts` so a later install or uninstall can remove ones that
//! are no longer supported.

use crate::formats;
use crate::logging::{self, Level};
use crate::notify::AUMID;
use crate::ConvertError;
use serde_json::json;
use std::path::Path;
use winreg::RegKey;

const VERB: &str = "FileConvert";
const ECF_SEPARATORBEFORE: u32 = 0x20;
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
const ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");

/// The command Explorer runs; `%1` is replaced by the file's path.
pub fn command_line(exe: &Path, target_id: &str) -> String {
    format!(r#""{}" convert --to {target_id} "%1""#, exe.display())
}

fn assoc(ext: &str) -> String {
    format!(r"SystemFileAssociations\.{ext}")
}

/// Remove our verb for `ext`, then the `shell` and `.ext` keys if that left them empty.
fn remove_ext(classes: &RegKey, ext: &str) {
    let base = assoc(ext);
    let _ = classes.delete_subkey_all(format!(r"{base}\shell\{VERB}"));
    let _ = classes.delete_subkey(format!(r"{base}\shell")); // fails unless empty
    if let Ok(k) = classes.open_subkey(&base) {
        let empty = k.enum_keys().next().is_none() && k.enum_values().next().is_none();
        drop(k);
        if empty {
            let _ = classes.delete_subkey(&base);
        }
    }
    let _ = classes.delete_subkey("SystemFileAssociations"); // only if now empty
}

fn installed(state: &RegKey) -> Vec<String> {
    state.get_value::<Vec<String>, _>("InstalledExts").unwrap_or_default()
}

/// Write the menu for every source extension and the toast AUMID. Returns the
/// number of extensions registered. Icons are written next to `exe`.
pub fn install(classes: &RegKey, state: &RegKey, exe: &Path) -> Result<usize, ConvertError> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let (png, ico) = (dir.join("icon.png"), dir.join("icon.ico"));
    std::fs::write(&png, ICON_PNG)?;
    std::fs::write(&ico, ICON_ICO)?;

    let exts = formats::all_source_exts();
    for old in installed(state) {
        if !exts.contains(&old.as_str()) {
            remove_ext(classes, &old);
        }
    }
    for ext in &exts {
        let path = format!(r"{}\shell\{VERB}", assoc(ext));
        let _ = classes.delete_subkey_all(&path); // start clean: no leftover sub-verbs
        let (v, _) = classes.create_subkey(&path)?;
        v.set_value("MUIVerb", &"File Convert")?;
        v.set_value("SubCommands", &"")?;
        v.set_value("Icon", &ico.display().to_string())?;
        // "Player": shown for any number of selected files (the default hides
        // the verb above 15); Explorer still starts one process per file.
        v.set_value("MultiSelectModel", &"Player")?;
        let mut prev_group = None;
        for (i, r) in formats::targets_for(ext).iter().enumerate() {
            let (sk, _) = v.create_subkey(format!(r"shell\{:02}_{}", i + 1, r.target.id))?;
            sk.set_value("MUIVerb", &r.target.label)?;
            sk.set_value("MultiSelectModel", &"Player")?;
            if prev_group == Some(0) && r.target.group == 1 {
                sk.set_value("CommandFlags", &ECF_SEPARATORBEFORE)?;
            }
            prev_group = Some(r.target.group);
            let (c, _) = sk.create_subkey("command")?;
            c.set_value("", &command_line(exe, r.target.id))?;
        }
    }
    let (a, _) = classes.create_subkey(format!(r"AppUserModelId\{AUMID}"))?;
    a.set_value("DisplayName", &"File Convert")?;
    a.set_value("IconUri", &png.display().to_string())?;
    let list: Vec<String> = exts.iter().map(|e| e.to_string()).collect();
    state.set_value("InstalledExts", &list)?;
    logging::event(Level::Info, "install", json!({ "exts": list, "exe": exe }));
    Ok(exts.len())
}

/// Remove every key `install` wrote (and any extension it wrote before).
pub fn uninstall(classes: &RegKey, state: &RegKey) -> Result<(), ConvertError> {
    let mut exts = installed(state);
    exts.extend(formats::all_source_exts().iter().map(|e| e.to_string()));
    exts.sort();
    exts.dedup();
    for ext in &exts {
        remove_ext(classes, ext);
    }
    let _ = classes.delete_subkey_all(format!(r"AppUserModelId\{AUMID}"));
    let _ = classes.delete_subkey("AppUserModelId"); // only if now empty
    let _ = state.delete_value("InstalledExts");
    logging::event(Level::Info, "uninstall", json!({ "exts": exts.len() }));
    Ok(())
}
