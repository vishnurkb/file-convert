//! Single-instance coordinator. The first `convert` process becomes the
//! runner (owns a named mutex, serves a named pipe); later ones hand their
//! jobs over and exit. The runner works per-engine queues in parallel and
//! exits once everything is done and it has been idle for 2 s.
//!
//! Hand-off protocol (one connection per client): one JSON line per job,
//! then `END`; the runner answers `OK` only after the jobs are queued. A
//! client that gets no `OK` (runner shutting down) retries and may become
//! the next runner, so no job is ever dropped.

use crate::formats::{self, StepKind};
use crate::logging::{self, Level};
use crate::router::{self, Job, JobResult, OfficePool};
use crate::tools::Tools;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};

const IDLE_EXIT: Duration = Duration::from_secs(2);

pub struct RunOpts {
    pub toast: bool,
    pub report: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct WireJob {
    job_id: String,
    input: PathBuf,
    target_id: String,
}

/// Mutex and pipe names. A hash of the log home keeps separate homes (test
/// runs) from ever meeting each other or the user's real runner.
fn names() -> (String, String) {
    let home = logging::home().to_string_lossy().to_lowercase();
    let mut h: u32 = 0x811c_9dc5;
    for b in home.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    let mut session = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(std::process::id(), &mut session);
    }
    (format!("Local\\FileConvert.Runner.{h:08x}"), format!(r"\\.\pipe\FileConvert.{session}.{h:08x}"))
}

/// Hand `jobs` to the running runner, or become the runner and run them.
/// Returns the process exit code (client: 0; runner: 0 if every job it ran succeeded, else 2).
pub fn submit_or_run(jobs: Vec<Job>, opts: RunOpts) -> i32 {
    let (mutex_name, pipe_name) = names();
    for _ in 0..30 {
        let mutex = unsafe { CreateMutexW(None, true, &HSTRING::from(mutex_name.as_str())) };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let Ok(mutex) = mutex else { break };
        if !exists {
            return run_runner(mutex, &pipe_name, jobs, &opts);
        }
        unsafe {
            let _ = CloseHandle(mutex);
        }
        if handoff(&pipe_name, &jobs) {
            logging::event(Level::Info, "client_handoff", json!({ "jobs": jobs.len(), "job_ids": jobs.iter().map(|j| &j.job_id).collect::<Vec<_>>() }));
            return 0;
        }
        // The runner is shutting down: try again (we may become the next one).
    }
    // Could not coordinate at all: convert here rather than lose the files.
    logging::event(Level::Warn, "coordinator_fallback", json!({ "jobs": jobs.len() }));
    run_direct(jobs, &opts)
}

fn run_direct(jobs: Vec<Job>, opts: &RunOpts) -> i32 {
    let tools = match Tools::from_current_exe() {
        Ok(t) => t,
        Err(e) => {
            logging::event(Level::Error, "tools_missing", json!({ "error": e.to_string() }));
            return 1;
        }
    };
    let mut office = OfficePool::new();
    let t0 = Instant::now();
    let results: Vec<JobResult> = jobs.iter().map(|j| router::execute(j, &tools, &mut office)).collect();
    if opts.toast {
        crate::notify::finished(&results, t0.elapsed());
    }
    finish(&results, opts)
}

fn finish(results: &[JobResult], opts: &RunOpts) -> i32 {
    if let Some(p) = &opts.report {
        let _ = std::fs::write(p, serde_json::to_string_pretty(results).unwrap_or_default());
    }
    if results.iter().all(|r| r.error.is_none()) {
        0
    } else {
        2
    }
}

fn handoff(pipe_name: &str, jobs: &[Job]) -> bool {
    for _ in 0..50 {
        match std::fs::OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(mut f) => {
                let mut msg = String::new();
                for j in jobs {
                    let w = WireJob { job_id: j.job_id.clone(), input: j.input.clone(), target_id: j.target_id.clone() };
                    msg.push_str(&serde_json::to_string(&w).unwrap_or_default());
                    msg.push('\n');
                }
                msg.push_str("END\n");
                if f.write_all(msg.as_bytes()).and_then(|_| f.flush()).is_err() {
                    return false;
                }
                let mut ack = String::new();
                return BufReader::new(f).read_line(&mut ack).is_ok() && ack.trim() == "OK";
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    false
}

/// Which queue a job waits in: that of its route's first step.
fn queue_of(job: &Job) -> &'static str {
    let ext = job.input.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match formats::route(&ext, &job.target_id).map(|r| &r.steps[0]) {
        Some(StepKind::Video | StepKind::VideoGif | StepKind::ExtractAudio) => "nvenc",
        Some(StepKind::Word(_)) => "word",
        Some(StepKind::Excel(_)) => "excel",
        Some(StepKind::Ppt(_)) => "ppt",
        Some(StepKind::Pandoc | StepKind::Tectonic | StepKind::EdgePdf) => "doc",
        _ => "cpu", // audio, images, mutool, and unsupported pairs (fail fast)
    }
}

struct State {
    pending: HashMap<&'static str, VecDeque<Job>>,
    running: usize,
    queued: usize,
    current: Option<String>,
    last_activity: Instant,
    shutdown: bool,
    results: Vec<JobResult>,
}

struct Queues {
    state: Mutex<State>,
    cv: Condvar,
}

impl Queues {
    fn push(&self, job: Job) {
        let q = queue_of(&job);
        logging::event(Level::Info, "job_queued", json!({ "job_id": job.job_id, "queue": q, "input": job.input }));
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.pending.entry(q).or_default().push_back(job);
        s.queued += 1;
        s.last_activity = Instant::now();
        self.cv.notify_all();
    }

    fn idle_for(&self) -> Option<Duration> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.running == 0 && s.pending.values().all(VecDeque::is_empty)).then(|| s.last_activity.elapsed())
    }
}

fn worker(q: &'static str, queues: Arc<Queues>, tools: Arc<Tools>) {
    // Office queues keep their instance for the whole batch (quit at the end).
    let mut office = OfficePool::new();
    loop {
        let job = {
            let mut s = queues.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = s.pending.get_mut(q).and_then(VecDeque::pop_front) {
                    s.running += 1;
                    s.current = j.input.file_name().map(|n| n.to_string_lossy().into_owned());
                    break Some(j);
                }
                if s.shutdown {
                    break None;
                }
                s = queues.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(job) = job else { return };
        let r = router::execute(&job, &tools, &mut office);
        let mut s = queues.state.lock().unwrap_or_else(|e| e.into_inner());
        s.running -= 1;
        s.last_activity = Instant::now();
        s.results.push(r);
        queues.cv.notify_all();
    }
}

fn run_runner(mutex: HANDLE, pipe_name: &str, jobs: Vec<Job>, opts: &RunOpts) -> i32 {
    let t0 = Instant::now();
    logging::init(logging::Role::Runner);
    logging::event(Level::Info, "runner_start", json!({ "pipe": pipe_name }));
    let release = || unsafe {
        let _ = ReleaseMutex(mutex);
        let _ = CloseHandle(mutex);
    };
    let tools = match Tools::from_current_exe() {
        Ok(t) => Arc::new(t),
        Err(e) => {
            logging::event(Level::Error, "tools_missing", json!({ "error": e.to_string() }));
            release();
            return 1;
        }
    };
    let queues = Arc::new(Queues {
        state: Mutex::new(State { pending: HashMap::new(), running: 0, queued: 0, current: None, last_activity: Instant::now(), shutdown: false, results: Vec::new() }),
        cv: Condvar::new(),
    });
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let mut workers = Vec::new();
    for (q, n) in [("cpu", cores), ("nvenc", 2), ("word", 1), ("excel", 1), ("ppt", 1), ("doc", (cores / 2).max(1))] {
        for _ in 0..n {
            let (qs, ts) = (queues.clone(), tools.clone());
            workers.push(std::thread::spawn(move || worker(q, qs, ts)));
        }
    }
    for j in jobs {
        queues.push(j);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let server = {
        let (qs, st, name) = (queues.clone(), stop.clone(), pipe_name.to_string());
        std::thread::spawn(move || serve(&name, &qs, &st))
    };
    // Work until everything is done and nothing new arrived for IDLE_EXIT.
    let batch_id = format!("batch-{}", std::process::id());
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if opts.toast {
            let (done, total, current) = {
                let s = queues.state.lock().unwrap_or_else(|e| e.into_inner());
                (s.results.len(), s.queued, s.current.clone().unwrap_or_default())
            };
            if done < total {
                crate::notify::progress(&batch_id, done, total, &current);
            }
        }
        if queues.idle_for().is_some_and(|d| d >= IDLE_EXIT) {
            break;
        }
    }
    // Stop accepting (wake the blocked accept with a connection of our own),
    // then drain anything accepted in the meantime.
    stop.store(true, Ordering::SeqCst);
    let _ = std::fs::OpenOptions::new().read(true).write(true).open(pipe_name);
    let _ = server.join();
    while queues.idle_for().is_none() {
        std::thread::sleep(Duration::from_millis(50));
    }
    {
        let mut s = queues.state.lock().unwrap_or_else(|e| e.into_inner());
        s.shutdown = true;
        queues.cv.notify_all();
    }
    for w in workers {
        let _ = w.join(); // Office pools quit here
    }
    let results = std::mem::take(&mut queues.state.lock().unwrap_or_else(|e| e.into_inner()).results);
    logging::event(Level::Info, "runner_stop", json!({ "jobs": results.len(), "millis": t0.elapsed().as_millis() as u64 }));
    if opts.toast {
        // elapsed minus the idle wait, so the toast shows working time
        crate::notify::finished(&results, t0.elapsed().saturating_sub(IDLE_EXIT));
    }
    release();
    finish(&results, opts)
}

fn serve(pipe_name: &str, queues: &Queues, stop: &AtomicBool) {
    let name = HSTRING::from(pipe_name);
    let mut first = true;
    loop {
        let mode = if first { PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE } else { PIPE_ACCESS_DUPLEX };
        first = false;
        let h = unsafe {
            CreateNamedPipeW(&name, mode, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 64 * 1024, 64 * 1024, 0, None)
        };
        if h.is_invalid() {
            logging::event(Level::Error, "pipe_create_failed", json!({ "pipe": pipe_name, "error": unsafe { GetLastError() }.0 }));
            return;
        }
        let connected = unsafe { ConnectNamedPipe(h, None) }.is_ok() || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if stop.load(Ordering::SeqCst) || !connected {
            unsafe {
                let _ = CloseHandle(h);
            }
            if stop.load(Ordering::SeqCst) {
                return;
            }
            continue;
        }
        // SAFETY: we own `h`; File closes it.
        let mut f = unsafe { std::fs::File::from_raw_handle(h.0) };
        let mut jobs = Vec::new();
        let mut complete = false;
        let mut reader = BufReader::new(&f);
        let mut line = String::new();
        while reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            if line.trim() == "END" {
                complete = true;
                break;
            }
            if let Ok(w) = serde_json::from_str::<WireJob>(line.trim()) {
                jobs.push(Job { job_id: w.job_id, input: w.input, target_id: w.target_id, debug_panic: false });
            }
            line.clear();
        }
        if complete {
            for j in jobs {
                queues.push(j);
            }
            let _ = f.write_all(b"OK\n");
            unsafe {
                let _ = FlushFileBuffers(h); // wait until the client has read the ack
            }
        }
    }
}
