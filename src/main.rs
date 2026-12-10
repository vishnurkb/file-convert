#![windows_subsystem = "windows"]

use fileconvert::formats;

/// `println!`/`eprintln!` that never panic: a GUI-subsystem exe's stdout can be
/// a pipe its parent already closed (PowerShell does not wait for it).
macro_rules! out {
    ($($t:tt)*) => {{ use std::io::Write; let _ = writeln!(std::io::stdout(), $($t)*); }};
}
macro_rules! err {
    ($($t:tt)*) => {{ use std::io::Write; let _ = writeln!(std::io::stderr(), $($t)*); }};
}

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

/// Right-click file converter for Windows Explorer.
#[derive(Parser, Debug)]
#[command(name = "fileconvert", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Convert files to a target format (what the Explorer menu calls).
    Convert(ConvertArgs),
    /// Add the "File Convert" submenu to Explorer (current user, no admin).
    Install,
    /// Remove the Explorer submenu.
    Uninstall,
    /// Check that every conversion engine is present and runnable.
    Doctor,
    /// Print every supported conversion.
    List,
    /// Show the conversion history.
    History(HistoryArgs),
    /// Open the logs folder.
    Logs,
    /// Test helper: write N log events (concurrency test).
    #[command(name = "__log-spam", hide = true)]
    LogSpam { n: u32 },
    /// Test helper: print received arguments as a JSON array.
    #[command(name = "__echo-args", hide = true)]
    EchoArgs {
        #[arg(allow_hyphen_values = true, trailing_var_arg = true)]
        args: Vec<String>,
    },
}

#[derive(Args, Debug)]
pub struct ConvertArgs {
    /// Target format id, e.g. mp4, flac, pdf.
    #[arg(long)]
    pub to: String,
    /// Files to convert.
    #[arg(required = true)]
    pub files: Vec<PathBuf>,
    /// Run in this process instead of handing off to the running converter.
    #[arg(long)]
    pub direct: bool,
    /// Do not show Windows notifications.
    #[arg(long)]
    pub no_toast: bool,
    /// Write job results as JSON to this file.
    #[arg(long)]
    pub report: Option<PathBuf>,
    /// Attach to the parent console and print results.
    #[arg(long)]
    pub console: bool,
    #[arg(long, hide = true)]
    pub debug_panic: bool,
    #[arg(long, hide = true)]
    pub debug_access_violation: bool,
}

#[derive(Args, Debug)]
pub struct HistoryArgs {
    /// Only failed conversions.
    #[arg(long)]
    pub failed: bool,
    /// Show only the newest N entries.
    #[arg(long)]
    pub last: Option<usize>,
    /// Print raw JSON lines.
    #[arg(long)]
    pub json: bool,
}

/// GUI-subsystem exe: attach to the launching terminal so CLI output is visible.
pub fn attach_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn cmd_list() -> i32 {
    for ext in formats::all_source_exts() {
        for r in formats::targets_for(ext) {
            out!("{ext:>8} -> {:<11} {}", r.target.id, r.target.label);
        }
    }
    0
}

fn cmd_doctor() -> i32 {
    let tools = match fileconvert::tools::Tools::from_current_exe() {
        Ok(t) => t,
        Err(e) => {
            err!("FAIL  {e}");
            return 1;
        }
    };
    out!("tools: {}", tools.dir.display());
    let mut failed = false;
    for (name, r) in fileconvert::tools::doctor(&tools) {
        match r {
            Ok(v) => out!("ok    {name:<11} {v}"),
            Err(e) => {
                failed = true;
                out!("FAIL  {name:<11} {e}");
            }
        }
    }
    i32::from(failed)
}

fn cmd_history(h: &HistoryArgs) -> i32 {
    let recs = match fileconvert::logging::history::query(h.failed, h.last) {
        Ok(r) => r,
        Err(e) => {
            err!("cannot read history: {e}");
            return 1;
        }
    };
    if recs.is_empty() {
        out!("no conversions yet");
    }
    for r in recs {
        if h.json {
            out!("{}", serde_json::to_string(&r).unwrap_or_default());
            continue;
        }
        let status = if r.error_kind.is_some() { "FAIL" } else { "ok  " };
        let out = r.output.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| r.error.clone().unwrap_or_default());
        out!("{}  {status}  {:<10} {:>7} ms  {} -> {out}", r.ts, r.target, r.millis, r.input.display());
    }
    0
}

fn cmd_convert(a: &ConvertArgs) -> i32 {
    use fileconvert::router::{self, Job, OfficePool};
    if a.debug_access_violation {
        // SAFETY: deliberately faults to exercise the native crash handler.
        unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u8>(), 1) };
    }
    let tools = match fileconvert::tools::Tools::from_current_exe() {
        Ok(t) => t,
        Err(e) => {
            fileconvert::logging::event(fileconvert::logging::Level::Error, "tools_missing", serde_json::json!({ "error": e.to_string() }));
            err!("{e}");
            return 1;
        }
    };
    let jobs: Vec<Job> = a
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| Job {
            job_id: fileconvert::logging::new_job_id(),
            input: std::path::absolute(f).unwrap_or_else(|_| f.clone()),
            target_id: a.to.clone(),
            debug_panic: a.debug_panic && i == 0,
        })
        .collect();
    if !a.direct {
        let opts = fileconvert::coordinator::RunOpts { toast: !a.no_toast, report: a.report.clone() };
        return fileconvert::coordinator::submit_or_run(jobs, opts);
    }
    // --direct: this process, one job after another (tests, scripting).
    let mut office = OfficePool::new();
    let started = std::time::Instant::now();
    let mut results = Vec::new();
    for job in &jobs {
        let r = router::execute(job, &tools, &mut office);
        if a.console {
            match (&r.output, &r.error) {
                (Some(o), _) => out!("ok    {} -> {}", r.input.display(), o.display()),
                (_, Some(e)) => out!("FAIL  {}: {e}", r.input.display()),
                _ => {}
            }
        }
        results.push(r);
    }
    drop(office);
    if !a.no_toast {
        fileconvert::notify::finished(&results, started.elapsed());
    }
    if let Some(path) = &a.report {
        if let Err(e) = std::fs::write(path, serde_json::to_string_pretty(&results).unwrap_or_default()) {
            err!("cannot write report {}: {e}", path.display());
        }
    }
    if results.iter().all(|r| r.error.is_none()) {
        0
    } else {
        2
    }
}

/// Real install/uninstall: HKCU\Software\Classes (menu, AUMID) and
/// HKCU\Software\FileConvert (what was installed).
fn cmd_registry(install: bool) -> i32 {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let keys = hkcu.create_subkey(r"Software\Classes").and_then(|(c, _)| hkcu.create_subkey(r"Software\FileConvert").map(|(s, _)| (c, s)));
    let (classes, state) = match keys {
        Ok(k) => k,
        Err(e) => {
            err!("cannot open the registry: {e}");
            return 1;
        }
    };
    let r = if install {
        fileconvert::registry::install(&classes, &state, &std::env::current_exe().unwrap_or_default())
    } else {
        fileconvert::registry::uninstall(&classes, &state).map(|_| 0)
    };
    // tell Explorer the associations changed so the menu updates without sign-out
    unsafe {
        windows::Win32::UI::Shell::SHChangeNotify(windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED, windows::Win32::UI::Shell::SHCNF_IDLIST, None, None);
    }
    let r = if install {
        r.map(|n| out!("File Convert menu added for {n} file types ({}).", std::env::current_exe().unwrap_or_default().display()))
    } else {
        r.map(|_| out!("File Convert menu removed."))
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            err!("{e}");
            1
        }
    }
}

fn main() {
    let cli = Cli::parse();
    let role = match cli.cmd {
        Cmd::Convert(_) => fileconvert::logging::Role::Client,
        _ => fileconvert::logging::Role::Cli,
    };
    let ctx = fileconvert::logging::init(role);
    fileconvert::logging::crash::install_hooks(&ctx);
    let code = match cli.cmd {
        Cmd::Convert(ref a) => {
            if a.console {
                attach_console();
            }
            cmd_convert(a)
        }
        Cmd::History(ref h) => {
            attach_console();
            cmd_history(h)
        }
        Cmd::Logs => {
            let _ = std::process::Command::new("explorer.exe").arg(&ctx.home).spawn();
            0
        }
        Cmd::EchoArgs { ref args } => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(serde_json::to_string(args).unwrap_or_default().as_bytes());
            0
        }
        Cmd::LogSpam { n } => {
            for i in 0..n {
                fileconvert::logging::event(fileconvert::logging::Level::Debug, "spam", serde_json::json!({ "i": i }));
            }
            0
        }
        Cmd::List => {
            attach_console();
            cmd_list()
        }
        Cmd::Doctor => {
            attach_console();
            cmd_doctor()
        }
        Cmd::Install => {
            attach_console();
            cmd_registry(true)
        }
        Cmd::Uninstall => {
            attach_console();
            cmd_registry(false)
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::path::PathBuf;

    #[test]
    fn cli_parses_convert() {
        let cli = Cli::try_parse_from(["fileconvert", "convert", "--to", "mp4", "--direct", "a b.mkv"]).unwrap();
        match cli.cmd {
            Cmd::Convert(a) => {
                assert_eq!(a.to, "mp4");
                assert!(a.direct);
                assert_eq!(a.files, vec![PathBuf::from("a b.mkv")]);
            }
            _ => panic!("expected convert"),
        }
    }

    #[test]
    fn cli_parses_history() {
        let cli = Cli::try_parse_from(["fileconvert", "history", "--failed", "--last", "20"]).unwrap();
        match cli.cmd {
            Cmd::History(h) => {
                assert!(h.failed);
                assert_eq!(h.last, Some(20));
            }
            _ => panic!("expected history"),
        }
    }
}
