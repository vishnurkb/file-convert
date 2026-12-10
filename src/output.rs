//! Output naming, partial files, atomic commit, and the crate-wide error type.
//!
//! Rules (spec §6): output goes beside the source with the same stem; never
//! overwrite (collisions become `name (1).ext`); engines write into a partial
//! that is renamed into place only after verification; a partial that is not
//! committed is deleted when dropped.

use crate::formats::{OutKind, Target};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(thiserror::Error, Debug)]
pub enum ConvertError {
    #[error("required tool `{0}` was not found next to fileconvert.exe (run scripts\\setup_tools.ps1)")]
    MissingTool(&'static str),
    #[error("converting .{src} to {target} is not supported")]
    Unsupported { src: String, target: String },
    #[error("{tool} failed (exit code {code:?}): {stderr_tail}")]
    Engine { tool: &'static str, code: Option<i32>, stderr_tail: String },
    #[error("{tool} crashed (status 0x{code:08X}): {stderr_tail}")]
    EngineCrashed { tool: &'static str, code: u32, stderr_tail: String },
    #[error("{tool} did not finish within {secs} s and was stopped")]
    Timeout { tool: &'static str, secs: u64 },
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file is password-protected")]
    PasswordProtected,
    #[error("the output failed verification: {0}")]
    Verify(String),
    #[error("Office automation error: {0}")]
    Com(String),
    #[error("cannot write to folder {0}")]
    NotWritable(PathBuf),
}

impl ConvertError {
    /// Stable snake_case name used in logs and history.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MissingTool(_) => "missing_tool",
            Self::Unsupported { .. } => "unsupported",
            Self::Engine { .. } => "engine",
            Self::EngineCrashed { .. } => "engine_crashed",
            Self::Timeout { .. } => "timeout",
            Self::Io(_) => "io",
            Self::PasswordProtected => "password_protected",
            Self::Verify(_) => "verify",
            Self::Com(_) => "com",
            Self::NotWritable(_) => "not_writable",
        }
    }
}

/// An output being produced. Dropping it without `commit` deletes the partial.
#[derive(Debug)]
pub struct Pending {
    pub partial: PathBuf,
    pub final_path: PathBuf,
    kind: OutKind,
    dir: PathBuf,
    base: String,
    ext: Option<&'static str>,
    committed: bool,
}

fn rand_hex() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:08x}", h.finish() as u32)
}

fn folder_suffix(target: &Target) -> &'static str {
    if target.id.starts_with("pages-") {
        "_pages"
    } else if target.id.starts_with("slides-") {
        "_slides"
    } else {
        "_csv"
    }
}

fn candidate(dir: &Path, base: &str, ext: Option<&str>, n: u32) -> PathBuf {
    let name = match (n, ext) {
        (0, Some(e)) => format!("{base}.{e}"),
        (0, None) => base.to_string(),
        (n, Some(e)) => format!("{base} ({n}).{e}"),
        (n, None) => format!("{base} ({n})"),
    };
    dir.join(name)
}

/// First of `base.ext`, `base (1).ext`, ... that does not exist in `dir`.
pub fn first_free(dir: &Path, base: &str, ext: Option<&str>) -> PathBuf {
    (0..).map(|n| candidate(dir, base, ext, n)).find(|p| !p.exists()).expect("unbounded range")
}

fn map_create_err(e: std::io::Error, dir: &Path) -> ConvertError {
    match e.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => ConvertError::NotWritable(dir.to_path_buf()),
        _ => ConvertError::Io(e),
    }
}

/// Reserve an output for `src` converted to `target`, creating the partial
/// (which also proves the folder is writable).
pub fn plan_output(src: &Path, target: &'static Target) -> Result<Pending, ConvertError> {
    let dir = src.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
    let tag = rand_hex();
    let (base, ext, partial) = match target.out {
        OutKind::File => {
            let partial = dir.join(format!("{stem}.partial-{tag}.{}", target.ext));
            std::fs::OpenOptions::new().write(true).create_new(true).open(&partial).map_err(|e| map_create_err(e, &dir))?;
            (stem, Some(target.ext), partial)
        }
        OutKind::Folder => {
            let base = format!("{stem}{}", folder_suffix(target));
            let partial = dir.join(format!("{base}.partial-{tag}"));
            std::fs::create_dir(&partial).map_err(|e| map_create_err(e, &dir))?;
            (base, None, partial)
        }
    };
    let final_path = first_free(&dir, &base, ext);
    Ok(Pending { partial, final_path, kind: target.out, dir, base, ext, committed: false })
}

impl Pending {
    /// Rename the partial into place. Never replaces an existing file: if the
    /// planned name was taken meanwhile, the next free number is used.
    pub fn commit(mut self) -> Result<PathBuf, ConvertError> {
        let mut target = self.final_path.clone();
        for _ in 0..1000 {
            match move_no_replace(&self.partial, &target) {
                Ok(()) => {
                    self.committed = true;
                    return Ok(target);
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists || target.exists() => {
                    target = first_free(&self.dir, &self.base, self.ext);
                }
                Err(e) => return Err(ConvertError::Io(e)),
            }
        }
        Err(ConvertError::Verify("no free output name".into()))
    }

    pub fn abort(self) {}

    pub fn is_folder(&self) -> bool {
        self.kind == OutKind::Folder
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.committed {
            let _ = if self.partial.is_dir() {
                std::fs::remove_dir_all(&self.partial)
            } else {
                std::fs::remove_file(&self.partial)
            };
        }
    }
}

/// `p` in the `\\?\` form when it is too long for programs and Win32 calls
/// that are not long-path aware (MAX_PATH = 260; 248 for folders). Short,
/// relative or already-prefixed paths come back unchanged.
pub fn extended(p: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    // wide chars throughout: Windows names may hold unpaired surrogates
    let w: Vec<u16> = p.as_os_str().encode_wide().map(|c| if c == u16::from(b'/') { u16::from(b'\\') } else { c }).collect();
    let starts = |pre: &str| w.starts_with(&pre.encode_utf16().collect::<Vec<u16>>());
    if w.len() < 248 || starts(r"\\?\") || !p.is_absolute() {
        return p.to_path_buf();
    }
    let out: Vec<u16> = if starts(r"\\") {
        r"\\?\UNC\".encode_utf16().chain(w[2..].iter().copied()).collect()
    } else {
        r"\\?\".encode_utf16().chain(w.iter().copied()).collect()
    };
    PathBuf::from(std::ffi::OsString::from_wide(&out))
}

/// MoveFileExW without MOVEFILE_REPLACE_EXISTING: fails instead of overwriting.
fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
    let w = |p: &Path| extended(p).as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (f, t) = (w(from), w(to));
    unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), MOVE_FILE_FLAGS(0)) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}
