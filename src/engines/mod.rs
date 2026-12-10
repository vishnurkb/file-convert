//! Conversion engines. `run_step` dispatches one route step to its engine and
//! returns the fidelity that step actually achieved (may be weaker than the
//! route's best case, e.g. a remux that had to fall back to re-encoding).
//!
//! Office steps (Word/Excel/Ppt) are dispatched by the router, which owns the
//! Office COM pool; they never reach `run_step`.

pub mod audio;
pub mod com;
pub mod edge;
pub mod excel;
pub mod ffprobe;
pub mod image;
pub mod imgpdf;
pub mod mutool;
pub mod pandoc;
pub mod powerpoint;
pub mod tectonic;
pub mod video;
pub mod word;

use crate::formats::{Fidelity, StepKind, Target};
use crate::tools::Tools;
use crate::ConvertError;
use std::path::Path;
use std::time::Duration;

/// Note for a lossless output made from a lossy-compressed source.
pub const LOSSY_SOURCE_NOTE: &str = "source is lossy; output can't exceed its quality";

pub struct StepCtx<'a> {
    pub job_id: &'a str,
    pub tools: &'a Tools,
    pub input: &'a Path,
    pub output: &'a Path,
    pub target: &'static Target,
    pub notes: &'a mut Vec<String>,
    pub engines: &'a mut Vec<String>,
}

impl StepCtx<'_> {
    /// Record `"<tool> <version>"` once (feeds `HistoryRecord.engines`).
    pub fn used(&mut self, lock_name: &str) {
        let v = self.tools.versions.get(lock_name).map(String::as_str).unwrap_or("unknown");
        let tag = format!("{lock_name} {v}");
        if !self.engines.contains(&tag) {
            self.engines.push(tag);
        }
    }

    pub fn note(&mut self, msg: &str) {
        if !self.notes.iter().any(|n| n == msg) {
            self.notes.push(msg.to_string());
        }
    }

    pub fn unsupported(&self) -> ConvertError {
        ConvertError::Unsupported {
            src: self.input.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
            target: self.target.id.to_string(),
        }
    }
}

/// Deadline for a media job: generous floor, scaled by media length.
pub fn media_timeout(duration_secs: f64) -> Duration {
    Duration::from_secs(300 + (duration_secs.max(0.0) * 4.0) as u64)
}

/// Deadline when frames are re-encoded (CPU AV1 can run slower than real time).
pub fn encode_timeout(duration_secs: f64) -> Duration {
    Duration::from_secs(600 + (duration_secs.max(0.0) * 20.0) as u64)
}

pub fn run_step(kind: &StepKind, ctx: &mut StepCtx) -> Result<Fidelity, ConvertError> {
    match kind {
        StepKind::Audio => {
            let p = ffprobe::probe(ctx.tools, ctx.job_id, ctx.input)?;
            audio::convert(ctx, &p)
        }
        StepKind::Video => {
            let p = ffprobe::probe(ctx.tools, ctx.job_id, ctx.input)?;
            video::convert(ctx, &p)
        }
        StepKind::VideoGif => {
            let p = ffprobe::probe(ctx.tools, ctx.job_id, ctx.input)?;
            video::gif(ctx, &p)
        }
        StepKind::ExtractAudio => {
            let p = ffprobe::probe(ctx.tools, ctx.job_id, ctx.input)?;
            video::extract_audio(ctx, &p)
        }
        StepKind::Image => image::convert(ctx),
        StepKind::ImagePdf => image::to_pdf(ctx),
        StepKind::Pandoc => pandoc::convert(ctx),
        StepKind::Tectonic => tectonic::compile(ctx),
        StepKind::EdgePdf => edge::print_pdf(ctx),
        StepKind::MutoolText => mutool::text(ctx),
        StepKind::MutoolPages => {
            let fmt = if ctx.target.ext == "jpg" { "jpg" } else { "png" };
            mutool::pages(ctx, fmt)
        }
        _ => Err(ctx.unsupported()),
    }
}
