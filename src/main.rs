#![windows_subsystem = "windows"]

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

fn main() {
    let cli = Cli::parse();
    match cli.cmd {
        _ => std::process::exit(1),
    }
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
