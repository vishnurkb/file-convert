//! Local logging (spec §6a): a JSONL event log per day, a conversion history,
//! and crash reports. Everything lives under `home()`; nothing is uploaded.
//!
//! Many processes append at once (one per file on multi-select), so every
//! line is written whole under an exclusive file lock.

pub mod crash;
pub mod history;

use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LOG_DAYS: i64 = 30;
const KEEP_CRASHES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Runner,
    Client,
    Cli,
}

#[derive(Debug, Clone)]
pub struct LogCtx {
    pub session: String,
    pub pid: u32,
    pub home: PathBuf,
}

#[derive(Debug, Clone, Copy)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

static CTX: OnceLock<LogCtx> = OnceLock::new();
static SEQ: AtomicU64 = AtomicU64::new(0);

/// `FILECONVERT_HOME` or `%LOCALAPPDATA%\FileConvert`.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("FILECONVERT_HOME") {
        return PathBuf::from(h);
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("FileConvert")
}

fn new_session() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    format!("{:08x}", h.finish() as u32)
}

fn ctx() -> &'static LogCtx {
    CTX.get_or_init(|| {
        let home = home();
        let _ = std::fs::create_dir_all(home.join("logs"));
        let _ = std::fs::create_dir_all(home.join("crashes"));
        LogCtx { session: new_session(), pid: std::process::id(), home }
    })
}

/// Create the folders, fix this process's session id; the runner also prunes old files.
pub fn init(role: Role) -> LogCtx {
    let c = ctx().clone();
    if role == Role::Runner {
        retention_in(&c.home, chrono::Local::now().date_naive());
    }
    c
}

pub fn new_job_id() -> String {
    format!("{}-{}", ctx().session, SEQ.fetch_add(1, Ordering::Relaxed) + 1)
}

pub fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
}

/// Write one event line into `logs\YYYY-MM-DD.jsonl`. Never fails the caller.
pub fn event(level: Level, kind: &'static str, fields: Value) {
    let c = ctx();
    let mut obj = Map::new();
    obj.insert("ts".into(), json!(now_rfc3339()));
    obj.insert("level".into(), json!(level.as_str()));
    obj.insert("kind".into(), json!(kind));
    obj.insert("session".into(), json!(c.session));
    obj.insert("pid".into(), json!(c.pid));
    obj.insert("version".into(), json!(VERSION));
    if let Value::Object(m) = fields {
        for (k, v) in m {
            obj.insert(k, v);
        }
    }
    let path = c.home.join("logs").join(format!("{}.jsonl", chrono::Local::now().format("%Y-%m-%d")));
    let _ = append_line(&path, &Value::Object(obj).to_string());
}

/// Append `line` + newline with a single write under an exclusive lock.
pub fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{LockFileEx, UnlockFileEx, LOCKFILE_EXCLUSIVE_LOCK};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // read access is required by LockFileEx; append keeps writes at end-of-file
    let mut f = std::fs::OpenOptions::new().create(true).append(true).read(true).open(path)?;
    let h = HANDLE(f.as_raw_handle());
    // Lock one byte far beyond EOF: serialises writers without blocking readers.
    let mut ov = lock_ov();
    unsafe { LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK, None, 1, 0, &mut ov) }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut buf = String::with_capacity(line.len() + 1);
    buf.push_str(line);
    buf.push('\n');
    let res = f.write_all(buf.as_bytes());
    let mut ov = lock_ov();
    let _ = unsafe { UnlockFileEx(h, None, 1, 0, &mut ov) };
    res
}

fn lock_ov() -> windows::Win32::System::IO::OVERLAPPED {
    let mut ov = windows::Win32::System::IO::OVERLAPPED::default();
    ov.Anonymous.Anonymous.Offset = 0xFFFF_FFFE;
    ov.Anonymous.Anonymous.OffsetHigh = 0x7FFF_FFFF;
    ov
}

/// Delete day logs older than 30 days and all but the newest 50 crash reports
/// (with their minidumps). Crash names embed a sortable timestamp.
pub fn retention_in(home: &Path, today: chrono::NaiveDate) {
    let mut deleted = 0u32;
    if let Ok(rd) = std::fs::read_dir(home.join("logs")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(day) = name.strip_suffix(".jsonl").and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
                if (today - day).num_days() > LOG_DAYS && std::fs::remove_file(e.path()).is_ok() {
                    deleted += 1;
                }
            }
        }
    }
    let crashes = home.join("crashes");
    if let Ok(rd) = std::fs::read_dir(&crashes) {
        let mut reports: Vec<String> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".txt"))
            .collect();
        reports.sort_by_key(|n| crash_sort_key(n));
        let excess = reports.len().saturating_sub(KEEP_CRASHES);
        for name in reports.into_iter().take(excess) {
            if std::fs::remove_file(crashes.join(&name)).is_ok() {
                deleted += 1;
            }
            let _ = std::fs::remove_file(crashes.join(name.replace(".txt", ".dmp")));
        }
    }
    if deleted > 0 {
        event(Level::Info, "retention", json!({ "deleted": deleted }));
    }
}

/// `crash-YYYYMMDD-HHMMSS-pid.txt` / `engine-crash-...` -> "YYYYMMDD-HHMMSS-pid".
fn crash_sort_key(name: &str) -> String {
    name.trim_start_matches("engine-").trim_start_matches("crash-").to_string()
}
