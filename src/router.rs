//! One conversion job, end to end: route lookup, output reservation, engine
//! steps (chained through a private temp folder when there are two),
//! verification, commit, and exactly one history line, whatever happens.

use crate::engines::com::{OfficeApp, Variant, WorkDir};
use crate::engines::{self, excel, ffprobe, powerpoint, word, StepCtx};
use crate::formats::{self, Family, Fidelity, Route, StepKind, WordOp};
use crate::logging::{self, crash, history, Level};
use crate::output::{self, Pending};
use crate::tools::Tools;
use crate::ConvertError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Deadline for one Office operation.
const OFFICE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub job_id: String,
    pub input: PathBuf,
    pub target: String,
    pub output: Option<PathBuf>,
    pub fidelity: Option<Fidelity>,
    pub notes: Vec<String>,
    pub error_kind: Option<String>,
    pub error: Option<String>,
    pub crash_report: Option<PathBuf>,
    pub millis: u64,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub job_id: String,
    pub input: PathBuf,
    pub target_id: String,
    /// Test hook (`convert --debug-panic`): panic inside this job.
    pub debug_panic: bool,
}

/// Office instances started on demand and reused for a whole batch; each is
/// quit when the pool is dropped. Must stay on the thread that created it (STA).
#[derive(Default)]
pub struct OfficePool {
    apps: Vec<(&'static str, OfficeApp, String)>,
}

impl OfficePool {
    pub fn new() -> OfficePool {
        OfficePool::default()
    }

    /// The running instance for `exe` (restarted if it died), plus its "<tool> <version>" tag.
    fn get(&mut self, prog_id: &str, exe: &'static str, tool: &str) -> Result<(&OfficeApp, &str), ConvertError> {
        self.apps.retain(|(e, a, _)| !(*e == exe && a.is_dead()));
        if !self.apps.iter().any(|(e, _, _)| *e == exe) {
            let app = OfficeApp::start(prog_id, exe)?;
            let ver = match app.app.get("Version") {
                Ok(Variant::Str(v)) => v,
                _ => "unknown".into(),
            };
            self.apps.push((exe, app, format!("{tool} {ver}")));
        }
        let (_, app, tag) = self.apps.iter().find(|(e, _, _)| *e == exe).expect("just inserted");
        Ok((app, tag.as_str()))
    }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn stderr_tail(e: &ConvertError) -> Option<&str> {
    match e {
        ConvertError::Engine { stderr_tail, .. } | ConvertError::EngineCrashed { stderr_tail, .. } => Some(stderr_tail),
        _ => None,
    }
}

fn panic_message(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())
}

/// Run one job. Never panics outward and always appends one history line.
pub fn execute(job: &Job, tools: &Tools, office: &mut OfficePool) -> JobResult {
    let t0 = Instant::now();
    let input_bytes = std::fs::metadata(&job.input).map(|m| m.len()).unwrap_or(0);
    crash::set_current_job(Some(&job.job_id), Some(&format!("{} -> {}", job.input.display(), job.target_id)));
    let _ = crash::take_last_report(); // drop any stale report from an earlier job on this thread
    logging::event(
        Level::Info,
        "job_start",
        json!({ "job_id": job.job_id, "input": job.input, "target": job.target_id, "input_bytes": input_bytes }),
    );
    let mut notes = Vec::new();
    let mut engines_used = Vec::new();
    let outcome = catch_unwind(AssertUnwindSafe(|| run(job, tools, office, &mut notes, &mut engines_used)));
    let millis = t0.elapsed().as_millis() as u64;

    let (output, fidelity, error_kind, error, tail) = match outcome {
        Ok(Ok((out, fid))) => (Some(out), Some(fid), None, None, None),
        Ok(Err(e)) => (None, None, Some(e.kind().to_string()), Some(e.to_string()), stderr_tail(&e).map(str::to_string)),
        Err(p) => (None, None, Some("panic".to_string()), Some(format!("internal error: {}", panic_message(&*p))), None),
    };
    let crash_report = crash::take_last_report();
    crash::set_current_job(None, None);
    let output_bytes = output.as_ref().and_then(|p| dir_or_file_size(p));
    if error.is_none() {
        logging::event(
            Level::Info,
            "job_done",
            json!({ "job_id": job.job_id, "output": output, "fidelity": fidelity, "notes": notes, "millis": millis, "engines": engines_used }),
        );
    } else {
        logging::event(
            Level::Error,
            "job_failed",
            json!({ "job_id": job.job_id, "error_kind": error_kind, "error": error, "stderr_tail": tail, "crash_report": crash_report, "millis": millis }),
        );
    }
    let rec = history::HistoryRecord {
        ts: logging::now_rfc3339(),
        job_id: job.job_id.clone(),
        input: job.input.clone(),
        input_bytes,
        target: job.target_id.clone(),
        output: output.clone(),
        output_bytes,
        fidelity,
        notes: notes.clone(),
        error_kind: error_kind.clone(),
        error: error.clone(),
        millis,
        engines: engines_used,
        crash_report: crash_report.clone(),
    };
    if let Err(e) = history::append(&rec) {
        logging::event(Level::Warn, "history_write_failed", json!({ "job_id": job.job_id, "error": e.to_string() }));
    }
    JobResult { job_id: job.job_id.clone(), input: job.input.clone(), target: job.target_id.clone(), output, fidelity, notes, error_kind, error, crash_report, millis }
}

fn dir_or_file_size(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?;
    if m.is_dir() {
        Some(std::fs::read_dir(p).ok()?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
    } else {
        Some(m.len())
    }
}

fn run(job: &Job, tools: &Tools, office: &mut OfficePool, notes: &mut Vec<String>, used: &mut Vec<String>) -> Result<(PathBuf, Fidelity), ConvertError> {
    let ext = ext_of(&job.input);
    let route = formats::route(&ext, &job.target_id).ok_or_else(|| ConvertError::Unsupported { src: ext.clone(), target: job.target_id.clone() })?;
    if job.debug_panic {
        panic!("debug panic requested for job {}", job.job_id);
    }
    let meta = std::fs::metadata(&job.input)?;
    if meta.len() == 0 {
        return Err(ConvertError::Verify("the input file is empty (0 bytes)".into()));
    }
    let pending = output::plan_output(&job.input, route.target)?;
    let stem = job.input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "input".into());
    // Intermediate files live in %TEMP%\FileConvert\<rand>, removed on any exit.
    let chain = if route.steps.len() > 1 { Some(WorkDir::under(&std::env::temp_dir().join("FileConvert"))?) } else { None };

    let mut fidelity = route.target.fidelity;
    let mut input = job.input.clone();
    for (i, step) in route.steps.iter().enumerate() {
        let out = if i + 1 == route.steps.len() {
            pending.partial.clone()
        } else {
            let dir = &chain.as_ref().expect("chain dir for multi-step routes").0;
            dir.join(format!("{stem}.{}", intermediate_ext(step)))
        };
        let f = run_step(job, tools, office, route, step, &input, &out, notes, used)?;
        fidelity = fidelity.max(f);
        input = out;
    }
    verify(&pending, route, &job.input, tools, &job.job_id)?;
    let final_path = pending.commit()?;
    Ok((final_path, fidelity))
}

fn intermediate_ext(step: &StepKind) -> &'static str {
    match step {
        StepKind::Word(WordOp::SaveDocx) | StepKind::Word(WordOp::PdfToDocx) => "docx",
        StepKind::Word(WordOp::SavePdf) => "pdf",
        _ => "tmp",
    }
}

#[allow(clippy::too_many_arguments)]
fn run_step(
    job: &Job,
    tools: &Tools,
    office: &mut OfficePool,
    route: &'static Route,
    step: &StepKind,
    input: &Path,
    out: &Path,
    notes: &mut Vec<String>,
    used: &mut Vec<String>,
) -> Result<Fidelity, ConvertError> {
    let mut tag = |t: &str| {
        if !used.iter().any(|u| u == t) {
            used.push(t.to_string());
        }
    };
    match step {
        StepKind::Word(op) => {
            let (app, t) = office.get("Word.Application", "WINWORD.EXE", "word")?;
            tag(t);
            word::convert(app, &job.job_id, *op, input, out, OFFICE_TIMEOUT)
        }
        StepKind::Excel(op) => {
            let (app, t) = office.get("Excel.Application", "EXCEL.EXE", "excel")?;
            tag(t);
            excel::convert(app, &job.job_id, *op, input, out, OFFICE_TIMEOUT)
        }
        StepKind::Ppt(op) => {
            let (app, t) = office.get("PowerPoint.Application", "POWERPNT.EXE", "powerpoint")?;
            tag(t);
            powerpoint::convert(app, &job.job_id, *op, input, out, OFFICE_TIMEOUT)
        }
        other => {
            let mut ctx = StepCtx { job_id: &job.job_id, tools, input, output: out, target: route.target, notes, engines: used };
            engines::run_step(other, &mut ctx)
        }
    }
}

/// Output exists and is non-empty (a folder holds at least one file); audio
/// and video outputs must probe and last as long as the source (±0.5 s).
fn verify(p: &Pending, route: &Route, source: &Path, tools: &Tools, job_id: &str) -> Result<(), ConvertError> {
    if p.is_folder() {
        let n = std::fs::read_dir(&p.partial)?.flatten().filter(|e| e.path().is_file()).count();
        if n == 0 {
            return Err(ConvertError::Verify("no files were produced".into()));
        }
        return Ok(());
    }
    let len = std::fs::metadata(&p.partial).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Err(ConvertError::Verify("the output is empty".into()));
    }
    if matches!(route.family, Family::Audio | Family::Video) {
        let out = ffprobe::probe(tools, job_id, &p.partial).map_err(|e| ConvertError::Verify(format!("output does not decode: {e}")))?;
        let src = ffprobe::probe(tools, job_id, source)?;
        let (a, b) = (src.duration, out.duration);
        // 0 = duration unknown (some containers don't record it)
        if a > 0.0 && b > 0.0 && (a - b).abs() > 0.5 {
            return Err(ConvertError::Verify(format!("output lasts {b:.2} s but the source lasts {a:.2} s")));
        }
    }
    Ok(())
}
