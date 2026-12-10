//! Full matrix: every video and audio source extension to every target it offers.
//! Run: cargo test --release --test matrix_media
mod common;
use common::matrix::*;
use common::*;
use fileconvert::formats::{Family, Fidelity, StepKind};
use serde_json::Value;

const LOSSLESS_CODECS: &[&str] = &["flac", "alac", "wavpack", "ape"];

fn lossless_codec(s: &Value) -> bool {
    let c = s["codec_name"].as_str().unwrap_or("");
    c.starts_with("pcm_") || LOSSLESS_CODECS.contains(&c)
}

fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(-1.0)
}

/// Audio of `out` against the first audio stream of `src`.
fn audio_ok(c: &Case, sp: &Value, op: &Value, fid: Fidelity) -> Result<(), String> {
    let sa = stream(sp, "audio").ok_or("source has no audio")?;
    let oa = stream(op, "audio").ok_or("output has no audio stream")?;
    if fid == Fidelity::Remux {
        if !same_stream(&c.src, c.out(), "audio") {
            return Err(format!("Remux but audio packets and decode differ ({} -> {})", sa["codec_name"], oa["codec_name"]));
        }
    } else if fid == Fidelity::Lossless && lossless_codec(&sa) {
        if pcm_md5(&c.src) != pcm_md5(c.out()) {
            return Err(format!("Lossless but decoded audio differs ({} -> {})", sa["codec_name"], oa["codec_name"]));
        }
    } else {
        let want_rate = if c.route.target.ext == "opus" { 48000.0 } else { num(&sa["sample_rate"]) };
        if num(&oa["sample_rate"]) != want_rate {
            return Err(format!("sample rate {} (want {want_rate})", oa["sample_rate"]));
        }
        if num(&oa["channels"]) != num(&sa["channels"]) {
            return Err(format!("channels {} (source {})", oa["channels"], sa["channels"]));
        }
    }
    near(audio_decoded_duration(c.out()), audio_decoded_duration(&c.src), 0.05, "decoded audio duration")
}

fn title_ok(c: &Case, op: &Value) -> Result<(), String> {
    if TAGGED.contains(&c.ext) && TAGGED.contains(&c.route.target.ext) && title(op).as_deref() != Some(TITLE) {
        return Err(format!("title tag lost (got {:?})", title(op)));
    }
    Ok(())
}

fn video_check(c: &Case) -> Result<(), String> {
    let (sp, op) = (probe_json(&c.src), probe_json(c.out()));
    let fid = c.result.fidelity.ok_or("no fidelity")?;
    if c.route.steps[0] == StepKind::ExtractAudio {
        audio_ok(c, &sp, &op, fid)?;
        return title_ok(c, &op);
    }
    let sv = stream(&sp, "video").ok_or("source has no video")?;
    let ov = stream(&op, "video").ok_or("output has no video stream")?;
    let (sw, sh, ow, oh) = (num(&sv["width"]), num(&sv["height"]), num(&ov["width"]), num(&ov["height"]));
    match fid {
        Fidelity::Remux => {
            if !same_stream(&c.src, c.out(), "video") {
                return Err("Remux but video packets and decode differ".into());
            }
            if stream(&sp, "audio").is_some() && !same_stream(&c.src, c.out(), "audio") {
                return Err("Remux but audio packets and decode differ".into());
            }
        }
        Fidelity::Lossy if c.id() == "gif" => {
            if ow > 720.0 {
                return Err(format!("gif width {ow} > 720"));
            }
            let v = gif_ssim(&c.src, c.out(), ow as u64, oh as u64);
            if v < 0.90 {
                return Err(format!("gif SSIM {v:.4} < 0.90"));
            }
        }
        Fidelity::Lossy => {
            if (ow, oh) != (sw, sh) {
                return Err(format!("resolution {ow}x{oh} (source {sw}x{sh})"));
            }
            let v = ssim_shifted(&c.src, c.out(), "");
            if v < 0.98 {
                return Err(format!("SSIM {v:.4} < 0.98"));
            }
            if stream(&sp, "audio").is_some() && stream(&op, "audio").is_none() {
                return Err("audio stream dropped".into());
            }
        }
        other => return Err(format!("unexpected fidelity {other:?} for a video target")),
    }
    near(video_frames_duration(c.out()), video_frames_duration(&c.src), 0.05, "video duration")?;
    title_ok(c, &op)
}

fn audio_check(c: &Case) -> Result<(), String> {
    let (sp, op) = (probe_json(&c.src), probe_json(c.out()));
    let fid = c.result.fidelity.ok_or("no fidelity")?;
    audio_ok(c, &sp, &op, fid)?;
    title_ok(c, &op)
}

#[test]
fn video_matrix() {
    run_matrix(&[Family::Video], true, video_check);
}

#[test]
fn audio_matrix() {
    run_matrix(&[Family::Audio], true, audio_check);
}
