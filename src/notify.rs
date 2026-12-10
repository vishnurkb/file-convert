//! Windows toasts: a progress toast while a batch runs (only once it has
//! taken over 1 s, at most 4 updates/s) and a final toast with the outcome.
//! Toasts need the `FileConvert.App` AUMID that `install` registers; without
//! it every call is a no-op that logs `toast_unavailable` once.

use crate::engines::edge::file_url;
use crate::logging::{self, Level};
use crate::router::JobResult;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{NotificationData, ToastNotification, ToastNotificationManager};

pub const AUMID: &str = "FileConvert.App";
const GROUP: &str = "FileConvert";
const SHOW_AFTER: Duration = Duration::from_secs(1);
const MIN_GAP: Duration = Duration::from_millis(250);

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn action(label: &str, target: &Path) -> String {
    format!(r#"<action content="{}" activationType="protocol" arguments="{}"/>"#, esc(label), esc(&file_url(target)))
}

/// The final toast for a batch (pure, for tests).
pub fn build_final_xml(results: &[JobResult], elapsed: Duration) -> String {
    let total = results.len();
    let failed: Vec<&JobResult> = results.iter().filter(|r| r.error.is_some()).collect();
    let mut notes: Vec<&str> = Vec::new();
    for n in results.iter().flat_map(|r| r.notes.iter()) {
        if !notes.contains(&n.as_str()) {
            notes.push(n);
        }
    }
    let secs = format!("{:.1} s", elapsed.as_secs_f64());
    let (title, body, mut actions) = if failed.is_empty() {
        let first = results.iter().find_map(|r| r.output.as_deref());
        let body = match first {
            Some(o) => format!("{} · {secs}", name_of(o)),
            None => secs.clone(),
        };
        let folder = first.and_then(Path::parent).map(|d| action("Open folder", d)).unwrap_or_default();
        (format!("Converted {total} file(s)"), body, folder)
    } else {
        let f = failed[0];
        let body = format!("{}: {}", name_of(&f.input), f.error.as_deref().unwrap_or(""));
        let log = logging::home().join("logs").join(format!("{}.jsonl", chrono::Local::now().format("%Y-%m-%d")));
        let mut a = action("Open log", &log);
        if let Some(c) = failed.iter().find_map(|r| r.crash_report.as_deref()) {
            a.push_str(&action("Open crash report", c));
        }
        (format!("{} of {total} failed", failed.len()), body, a)
    };
    let notes_line = if notes.is_empty() { String::new() } else { format!("<text>{}</text>", esc(&notes.join("; "))) };
    if !actions.is_empty() {
        actions = format!("<actions>{actions}</actions>");
    }
    format!(
        r#"<toast duration="short"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{notes_line}</binding></visual>{actions}</toast>"#,
        esc(&title),
        esc(&body)
    )
}

fn available() -> bool {
    static WARNED: AtomicBool = AtomicBool::new(false);
    let key = format!(r"Software\Classes\AppUserModelId\{AUMID}");
    let ok = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(&key).is_ok();
    if !ok && !WARNED.swap(true, Ordering::Relaxed) {
        logging::event(Level::Warn, "toast_unavailable", json!({ "reason": "AUMID not registered (run install)", "aumid": AUMID }));
    }
    ok
}

fn warn(what: &str, e: &windows::core::Error) {
    logging::event(Level::Warn, "toast_failed", json!({ "what": what, "error": e.to_string() }));
}

struct Progress {
    tag: String,
    first: Instant,
    last: Option<Instant>,
    shown: bool,
    seq: u32,
    state: (usize, usize, String),
}

static PROGRESS: Mutex<Option<Progress>> = Mutex::new(None);

fn data(seq: u32, done: usize, total: usize, current: &str) -> windows::core::Result<NotificationData> {
    let d = NotificationData::new()?;
    let v = d.Values()?;
    v.Insert(&HSTRING::from("value"), &HSTRING::from(format!("{:.3}", if total == 0 { 0.0 } else { done as f64 / total as f64 })))?;
    v.Insert(&HSTRING::from("count"), &HSTRING::from(format!("{done}/{total}")))?;
    v.Insert(&HSTRING::from("status"), &HSTRING::from(current))?;
    d.SetSequenceNumber(seq)?;
    Ok(d)
}

fn show_progress(p: &Progress, done: usize, total: usize, current: &str) -> windows::core::Result<()> {
    let xml = format!(
        r#"<toast duration="long"><visual><binding template="ToastGeneric"><text>Converting {total} file(s)</text><progress value="{{value}}" valueStringOverride="{{count}}" status="{{status}}"/></binding></visual></toast>"#
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from(p.tag.as_str()))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    toast.SetData(&data(p.seq, done, total, current)?)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
}

fn update_progress(p: &Progress, done: usize, total: usize, current: &str) -> windows::core::Result<()> {
    let n = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    n.UpdateWithTagAndGroup(&data(p.seq, done, total, current)?, &HSTRING::from(p.tag.as_str()), &HSTRING::from(GROUP))?;
    Ok(())
}

/// Report batch progress. Call freely (e.g. every 100 ms): nothing shows until
/// the batch has run for 1 s, and updates are sent at most 4 times a second.
pub fn progress(batch_id: &str, done: usize, total: usize, current: &str) {
    let mut g = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|p| p.tag != batch_id) {
        *g = Some(Progress { tag: batch_id.to_string(), first: Instant::now(), last: None, shown: false, seq: 0, state: (0, 0, String::new()) });
    }
    let p = g.as_mut().expect("set above");
    let now = Instant::now();
    if now.duration_since(p.first) < SHOW_AFTER || p.last.is_some_and(|l| now.duration_since(l) < MIN_GAP) {
        return;
    }
    let state = (done, total, current.to_string());
    if p.shown && p.state == state {
        return;
    }
    if !available() {
        return;
    }
    p.seq += 1;
    p.last = Some(now);
    p.state = state;
    let r = if p.shown { update_progress(p, done, total, current) } else { show_progress(p, done, total, current) };
    match r {
        Ok(()) => p.shown = true,
        Err(e) => warn("progress", &e),
    }
}

/// Replace any progress toast with the final outcome of the batch.
pub fn finished(results: &[JobResult], elapsed: Duration) {
    if results.is_empty() {
        return;
    }
    if let Some(p) = PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if p.shown {
            if let Ok(h) = ToastNotificationManager::History() {
                let _ = h.RemoveGroupedTagWithId(&HSTRING::from(p.tag.as_str()), &HSTRING::from(GROUP), &HSTRING::from(AUMID));
            }
        }
    }
    if !available() {
        return;
    }
    let show = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(build_final_xml(results, elapsed)))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
    };
    match show() {
        Ok(()) => logging::event(Level::Info, "toast_shown", json!({ "jobs": results.len(), "failed": results.iter().filter(|r| r.error.is_some()).count() })),
        Err(e) => warn("final", &e),
    }
}
