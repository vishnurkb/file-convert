//! Video conversion: remux first. Every stream the target container can hold
//! as-is is copied bit-for-bit; only the rest is re-encoded (NVENC when the
//! GPU has it) or dropped with a reason the user sees.

use super::ffprobe::{Probe, StreamInfo, StreamKind};
use super::{encode_timeout, media_timeout, StepCtx};
use crate::formats::Fidelity;
use crate::logging::{self, Level};
use crate::tools::Tools;
use crate::{proc, ConvertError};
use serde_json::json;
use std::ffi::OsString;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamAction {
    Copy,
    /// Encoder name first, then option/value pairs (applied to this stream only).
    Encode(Vec<String>),
    Drop(&'static str),
}

const TEXT_SUBS: &[&str] = &["subrip", "srt", "ass", "ssa", "mov_text", "webvtt", "text", "microdvd", "subviewer", "jacosub"];

fn enc(xs: &[&str]) -> StreamAction {
    StreamAction::Encode(xs.iter().map(|s| s.to_string()).collect())
}

fn h264(nvenc: bool) -> StreamAction {
    if nvenc {
        enc(&["h264_nvenc", "-preset", "p6", "-rc", "vbr", "-cq", "19", "-b:v", "0", "-spatial-aq", "1", "-pix_fmt", "yuv420p"])
    } else {
        enc(&["libx264", "-crf", "18", "-preset", "slow", "-pix_fmt", "yuv420p"])
    }
}

fn av1(nvenc: bool) -> StreamAction {
    if nvenc {
        enc(&["av1_nvenc", "-preset", "p6", "-rc", "vbr", "-cq", "28", "-b:v", "0"])
    } else {
        enc(&["libsvtav1", "-crf", "30", "-preset", "8"])
    }
}

fn plan_one(s: &StreamInfo, target: &str, nvenc: bool, force_encode: bool) -> StreamAction {
    use StreamAction::*;
    let c = s.codec.as_str();
    let mp4ish = matches!(target, "mp4" | "m4v" | "mov");
    match s.kind {
        _ if target == "mkv" && !force_encode => Copy,
        StreamKind::Video if s.attached_pic => {
            if mp4ish && matches!(c, "mjpeg" | "png") || target == "mkv" {
                Copy
            } else {
                Drop("cover image (container can't hold it)")
            }
        }
        StreamKind::Video => {
            let ok: &[&str] = match target {
                "mp4" | "m4v" => &["h264", "hevc", "av1", "vp9", "mpeg4", "mjpeg"],
                "mov" => &["h264", "hevc", "av1", "vp9", "mpeg4", "mjpeg", "prores"],
                "webm" => &["vp8", "vp9", "av1"],
                "avi" => &["h264", "mpeg4", "mjpeg"],
                "mkv" => &[],
                _ => &[],
            };
            match target {
                "wmv" => enc(&["wmv2", "-q:v", "2"]),
                _ if !force_encode && ok.contains(&c) => Copy,
                "webm" => av1(nvenc),
                _ => h264(nvenc),
            }
        }
        StreamKind::Audio => {
            let ok: &[&str] = match target {
                "mp4" | "m4v" => &["aac", "mp3", "alac", "ac3", "eac3", "opus", "flac"],
                "mov" => &["aac", "mp3", "alac", "ac3", "eac3", "opus", "flac"],
                "webm" => &["opus", "vorbis"],
                "avi" => &["mp3", "ac3", "pcm_s16le"],
                _ => &[],
            };
            let pcm_in_mov = target == "mov" && c.starts_with("pcm_");
            match target {
                "wmv" => enc(&["wmav2", "-b:a", "192k"]),
                _ if !force_encode && (ok.contains(&c) || pcm_in_mov) => Copy,
                "webm" => enc(&["libopus", "-b:a", "192k"]),
                "avi" => enc(&["libmp3lame", "-b:a", "320k"]),
                _ => enc(&["aac", "-b:a", "256k"]),
            }
        }
        StreamKind::Subtitle => {
            let text = TEXT_SUBS.contains(&c);
            match target {
                _ if mp4ish && c == "mov_text" => Copy,
                _ if mp4ish && text => enc(&["mov_text"]),
                "webm" if c == "webvtt" => Copy,
                "webm" if text => enc(&["webvtt"]),
                _ if mp4ish || target == "webm" => Drop("image-based subtitles (PGS/VobSub) can't go in this container; use MKV to keep them"),
                _ => Drop("subtitles aren't supported in this container"),
            }
        }
        StreamKind::Attachment => Drop("attachments (e.g. fonts) only fit in MKV"),
        StreamKind::Data => Drop("data streams (timecode etc.) dropped"),
    }
}

/// Decide per input stream what happens to it. Pure.
pub fn plan_streams(probe: &Probe, target_id: &str, nvenc: bool) -> Vec<(u32, StreamAction)> {
    plan(probe, target_id, nvenc, false)
}

fn plan(probe: &Probe, target_id: &str, nvenc: bool, force_encode: bool) -> Vec<(u32, StreamAction)> {
    probe.streams.iter().map(|s| (s.index, plan_one(s, target_id, nvenc, force_encode))).collect()
}

fn probe_encoder(tools: &Tools, codec: &'static str) -> bool {
    let args: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=256x256:d=0.1", "-c:v", codec, "-f", "null", "-"]
        .iter()
        .map(OsString::from)
        .collect();
    let ok = proc::run("-", "ffmpeg", &tools.ffmpeg, &args, None, Duration::from_secs(20)).is_ok();
    logging::event(Level::Info, "nvenc", json!({ "encoder": codec, "available": ok }));
    ok
}

/// `h264_nvenc` works on this machine (probed once per process).
pub fn nvenc_available(tools: &Tools) -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| probe_encoder(tools, "h264_nvenc"))
}

/// `av1_nvenc` needs a newer GPU than h264_nvenc (RTX 40 series+), so it is probed separately.
pub fn av1_nvenc_available(tools: &Tools) -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| probe_encoder(tools, "av1_nvenc"))
}

fn base_args(ctx: &StepCtx) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-i"].iter().map(OsString::from).collect();
    a.push(ctx.input.as_os_str().to_owned());
    a
}

fn build_args(ctx: &StepCtx, probe: &Probe, plan: &[(u32, StreamAction)]) -> Vec<OsString> {
    let mut a = base_args(ctx);
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(OsString::from));
    let mut o = 0usize;
    for (idx, act) in plan {
        let s = probe.streams.iter().find(|s| s.index == *idx).expect("planned stream exists");
        match act {
            StreamAction::Drop(_) => continue,
            StreamAction::Copy => {
                push(&["-map", &format!("0:{idx}"), &format!("-c:{o}"), "copy"]);
                if s.kind == StreamKind::Video && s.codec == "hevc" && matches!(ctx.target.id, "mp4" | "m4v" | "mov") {
                    push(&[&format!("-tag:{o}"), "hvc1"]);
                }
                if s.kind == StreamKind::Video && s.codec == "h264" && ctx.target.id == "avi" {
                    push(&[&format!("-bsf:{o}"), "h264_mp4toannexb"]);
                }
            }
            StreamAction::Encode(v) => {
                push(&["-map", &format!("0:{idx}"), &format!("-c:{o}"), &v[0]]);
                for pair in v[1..].chunks(2) {
                    push(&[&format!("{}:{o}", pair[0]), &pair[1]]);
                }
            }
        }
        o += 1;
    }
    push(&["-map_metadata", "0", "-map_chapters", "0"]);
    match ctx.target.id {
        "mp4" | "mov" => push(&["-movflags", "+faststart"]),
        "m4v" => push(&["-movflags", "+faststart", "-f", "mp4"]),
        _ => {}
    }
    a.push(ctx.output.as_os_str().to_owned());
    a
}

fn note_drops(ctx: &mut StepCtx, plan: &[(u32, StreamAction)]) {
    for (_, act) in plan {
        if let StreamAction::Drop(why) = act {
            ctx.note(&format!("stream dropped: {why}"));
        }
    }
}

fn all_av_copied(probe: &Probe, plan: &[(u32, StreamAction)]) -> bool {
    plan.iter().all(|(idx, act)| {
        let kind = probe.streams.iter().find(|s| s.index == *idx).map(|s| s.kind);
        !matches!(kind, Some(StreamKind::Video | StreamKind::Audio)) || !matches!(act, StreamAction::Encode(_))
    })
}

pub fn convert(ctx: &mut StepCtx, probe: &Probe) -> Result<Fidelity, ConvertError> {
    if probe.first(StreamKind::Video).is_none() {
        return Err(ConvertError::Verify("no video stream in input".into()));
    }
    let nvenc = if ctx.target.id == "webm" { av1_nvenc_available(ctx.tools) } else { nvenc_available(ctx.tools) };
    let first = plan(probe, ctx.target.id, nvenc, false);
    ctx.used("ffmpeg");
    let remux = all_av_copied(probe, &first);
    let timeout = if remux { media_timeout(probe.duration) } else { encode_timeout(probe.duration) };
    let args = build_args(ctx, probe, &first);
    match proc::run(ctx.job_id, "ffmpeg", &ctx.tools.ffmpeg, &args, None, timeout) {
        Ok(_) => {
            note_drops(ctx, &first);
            if first.iter().any(|(i, a)| matches!(a, StreamAction::Encode(v) if v[0] == "mov_text") && probe.streams.iter().any(|s| s.index == *i && s.codec == "ass")) {
                ctx.note("ASS subtitle styling dropped (MP4 text subtitles are plain)");
            }
            Ok(if remux { Fidelity::Remux } else { Fidelity::Lossy })
        }
        // A copy the muxer rejected (odd timestamps, codec tag): re-encode everything once.
        Err(ConvertError::Engine { stderr_tail, .. }) if first.iter().any(|(_, a)| *a == StreamAction::Copy) => {
            logging::event(Level::Warn, "copy_fallback", json!({ "job_id": ctx.job_id, "stderr": stderr_tail }));
            let second = plan(probe, ctx.target.id, nvenc, true);
            let args = build_args(ctx, probe, &second);
            proc::run(ctx.job_id, "ffmpeg", &ctx.tools.ffmpeg, &args, None, encode_timeout(probe.duration))?;
            note_drops(ctx, &second);
            ctx.note("stream copy failed; re-encoded instead");
            Ok(Fidelity::Lossy)
        }
        Err(e) => Err(e),
    }
}

pub fn gif(ctx: &mut StepCtx, probe: &Probe) -> Result<Fidelity, ConvertError> {
    let v = probe.first(StreamKind::Video).ok_or_else(|| ConvertError::Verify("no video stream in input".into()))?;
    // GIF delays are whole centiseconds: 15 fps would be stored as 6 cs (16.7 fps).
    // 100/7 = 14.29 fps (7 cs) is the fastest rate that stays within the 15 fps cap.
    const GIF_MAX_FPS: f64 = 100.0 / 7.0;
    let fps = v.fps.unwrap_or(GIF_MAX_FPS).min(GIF_MAX_FPS);
    let filter = format!(
        "fps={fps:.3},scale='min(720,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a"
    );
    let mut a = base_args(ctx);
    let tail = ["-map", &format!("0:{}", v.index), "-an", "-vf", &filter, "-loop", "0"];
    a.extend(tail.iter().map(OsString::from));
    a.push(ctx.output.as_os_str().to_owned());
    ctx.used("ffmpeg");
    proc::run(ctx.job_id, "ffmpeg", &ctx.tools.ffmpeg, &a, None, encode_timeout(probe.duration))?;
    Ok(Fidelity::Lossy)
}

/// First audio track out of a video, via the audio engine's rules.
pub fn extract_audio(ctx: &mut StepCtx, probe: &Probe) -> Result<Fidelity, ConvertError> {
    let n = probe.streams.iter().filter(|s| s.kind == StreamKind::Audio).count();
    if n > 1 {
        ctx.note(&format!("extracted the first of {n} audio tracks"));
    }
    super::audio::convert(ctx, probe)
}
