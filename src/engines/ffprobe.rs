//! Stream inspection via ffprobe JSON output.

use crate::proc;
use crate::tools::Tools;
use crate::ConvertError;
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Attachment,
    Data,
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: String,
    pub sample_fmt: Option<String>,
    pub bits_per_raw_sample: Option<u32>,
    pub attached_pic: bool,
    /// avg_frame_rate for video streams.
    pub fps: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Probe {
    pub streams: Vec<StreamInfo>,
    pub duration: f64,
    pub format_name: String,
}

impl Probe {
    pub fn first(&self, kind: StreamKind) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == kind && !s.attached_pic)
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn rate(r: &str) -> Option<f64> {
    let (n, d) = r.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

pub fn probe(tools: &Tools, job_id: &str, path: &Path) -> Result<Probe, ConvertError> {
    let args: Vec<OsString> = ["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]
        .iter()
        .map(OsString::from)
        .chain([path.as_os_str().to_owned()])
        .collect();
    let out = proc::run(job_id, "ffprobe", &tools.ffprobe, &args, None, Duration::from_secs(60))?;
    let j: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| ConvertError::Engine { tool: "ffprobe", code: Some(0), stderr_tail: format!("bad json: {e}") })?;
    let streams = j["streams"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| StreamInfo {
                    index: s["index"].as_u64().unwrap_or(0) as u32,
                    kind: match s["codec_type"].as_str().unwrap_or("") {
                        "video" => StreamKind::Video,
                        "audio" => StreamKind::Audio,
                        "subtitle" => StreamKind::Subtitle,
                        "attachment" => StreamKind::Attachment,
                        _ => StreamKind::Data,
                    },
                    codec: s["codec_name"].as_str().unwrap_or("").to_string(),
                    sample_fmt: s["sample_fmt"].as_str().map(str::to_string),
                    bits_per_raw_sample: num(&s["bits_per_raw_sample"]).map(|n| n as u32),
                    attached_pic: s["disposition"]["attached_pic"].as_i64() == Some(1),
                    fps: s["avg_frame_rate"].as_str().and_then(rate),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Probe {
        streams,
        duration: num(&j["format"]["duration"]).unwrap_or(0.0),
        format_name: j["format"]["format_name"].as_str().unwrap_or("").to_string(),
    })
}
