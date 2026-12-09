//! Conversion history: exactly one JSON line per finished job, success or failure.

use crate::formats::Fidelity;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
const FILE: &str = "history.jsonl";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub ts: String,
    pub job_id: String,
    pub input: PathBuf,
    pub input_bytes: u64,
    pub target: String,
    pub output: Option<PathBuf>,
    pub output_bytes: Option<u64>,
    pub fidelity: Option<Fidelity>,
    pub notes: Vec<String>,
    pub error_kind: Option<String>,
    pub error: Option<String>,
    pub millis: u64,
    pub engines: Vec<String>,
    pub crash_report: Option<PathBuf>,
}

pub fn append(rec: &HistoryRecord) -> std::io::Result<()> {
    append_in(&super::home(), rec)
}

pub fn append_in(home: &Path, rec: &HistoryRecord) -> std::io::Result<()> {
    let path = home.join(FILE);
    if std::fs::metadata(&path).map(|m| m.len() >= ROTATE_BYTES).unwrap_or(false) {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
        let _ = std::fs::rename(&path, home.join(format!("history-{stamp}.jsonl")));
    }
    let line = serde_json::to_string(rec).map_err(std::io::Error::other)?;
    super::append_line(&path, &line)
}

pub fn query(failed_only: bool, last: Option<usize>) -> std::io::Result<Vec<HistoryRecord>> {
    query_in(&super::home(), failed_only, last)
}

/// Newest first, across rotated files. Unparseable lines are skipped.
pub fn query_in(home: &Path, failed_only: bool, last: Option<usize>) -> std::io::Result<Vec<HistoryRecord>> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(home) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                n.starts_with("history-") && n.ends_with(".jsonl")
            })
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    files.sort(); // rotated names sort chronologically
    files.push(home.join(FILE));
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        out.extend(text.lines().filter_map(|l| serde_json::from_str::<HistoryRecord>(l).ok()));
    }
    out.reverse();
    if failed_only {
        out.retain(|r| r.error_kind.is_some());
    }
    if let Some(n) = last {
        out.truncate(n);
    }
    Ok(out)
}
