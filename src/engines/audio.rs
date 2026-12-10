//! Audio conversion with ffmpeg. Lossless targets keep the source bit depth;
//! same-codec conversions are stream copies (remux).

use super::ffprobe::{Probe, StreamKind};
use super::{media_timeout, StepCtx};
use crate::formats::Fidelity;
use crate::{proc, ConvertError};
use std::ffi::OsString;

pub const LOSSY_NOTE: &str = super::LOSSY_SOURCE_NOTE;

const LOSSY_CODECS: &[&str] = &["mp3", "mp2", "aac", "vorbis", "opus", "wmav1", "wmav2", "wmapro", "ac3", "eac3", "dts", "amr_nb", "amr_wb"];

pub fn is_lossy_codec(codec: &str) -> bool {
    LOSSY_CODECS.contains(&codec)
}

/// PCM codec for wav (le) / aiff (be) that keeps the source's depth.
fn pcm_codec(sample_fmt: Option<&str>, bits: Option<u32>, lossy_src: bool, big_endian: bool) -> String {
    let depth = if lossy_src {
        "s16"
    } else {
        match sample_fmt.unwrap_or("") {
            "s32" | "s32p" if bits == Some(24) => "s24",
            "s32" | "s32p" => "s32",
            _ => "s16",
        }
    };
    format!("pcm_{depth}{}", if big_endian { "be" } else { "le" })
}

pub fn convert(ctx: &mut StepCtx, probe: &Probe) -> Result<Fidelity, ConvertError> {
    let a = probe.first(StreamKind::Audio).ok_or_else(|| ConvertError::Verify("no audio stream in input".into()))?;
    let lossy_src = is_lossy_codec(&a.codec);
    // (encoder, codec name as ffprobe reports it, extra args, lossless target?, keeps cover?)
    let (enc, codec_name, extra, lossless, cover): (String, &str, &[&str], bool, bool) = match ctx.target.id {
        "mp3" => ("libmp3lame".into(), "mp3", &["-b:a", "320k", "-id3v2_version", "3"], false, true),
        "m4a-aac" => ("aac".into(), "aac", &["-b:a", "256k"], false, true),
        "m4a-alac" => ("alac".into(), "alac", &[], true, true),
        "flac" => ("flac".into(), "flac", &[], true, true),
        "wav" => (pcm_codec(a.sample_fmt.as_deref(), a.bits_per_raw_sample, lossy_src, false), "", &["-rf64", "auto"], true, false),
        "aiff" => (pcm_codec(a.sample_fmt.as_deref(), a.bits_per_raw_sample, lossy_src, true), "", &[], true, false),
        "ogg" => ("libvorbis".into(), "vorbis", &["-q:a", "8"], false, false),
        "opus" => ("libopus".into(), "opus", &["-b:a", "192k"], false, false),
        "wma" => ("wmav2".into(), "wmav2", &["-b:a", "192k"], false, false),
        _ => return Err(ctx.unsupported()),
    };
    let copy = !codec_name.is_empty() && a.codec == codec_name;

    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-i"].iter().map(OsString::from).collect();
    args.push(ctx.input.as_os_str().to_owned());
    let mut push = |xs: &[&str]| args.extend(xs.iter().map(OsString::from));
    // Ogg keeps Vorbis comments on the stream; other targets store tags globally.
    let meta = if probe.format_name == "ogg" && !matches!(ctx.target.id, "ogg" | "opus") { format!("0:s:{}", a.index) } else { "0".into() };
    push(&["-map", &format!("0:{}", a.index), "-map_metadata", &meta]);
    if copy {
        push(&["-c:a", "copy"]);
    } else {
        push(&["-c:a", &enc]);
        push(extra);
    }
    if cover && probe.streams.iter().any(|s| s.attached_pic) {
        push(&["-map", "0:v?", "-c:v", "copy", "-disposition:v", "attached_pic"]);
    } else {
        push(&["-vn"]);
    }
    args.push(ctx.output.as_os_str().to_owned());

    ctx.used("ffmpeg");
    proc::run(ctx.job_id, "ffmpeg", &ctx.tools.ffmpeg, &args, None, media_timeout(probe.duration))?;

    if copy {
        return Ok(Fidelity::Remux);
    }
    if lossless {
        if lossy_src {
            ctx.note(LOSSY_NOTE);
        }
        return Ok(Fidelity::Lossless);
    }
    Ok(Fidelity::Lossy)
}
