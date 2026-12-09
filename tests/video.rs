mod common;
use common::*;
use fileconvert::engines::ffprobe::{probe, Probe, StreamInfo, StreamKind};
use fileconvert::engines::run_step;
use fileconvert::engines::video::{plan_streams, StreamAction};
use fileconvert::formats::{Fidelity, StepKind};

fn s(index: u32, kind: StreamKind, codec: &str) -> StreamInfo {
    StreamInfo { index, kind, codec: codec.into(), sample_fmt: None, bits_per_raw_sample: None, attached_pic: false, fps: None }
}

fn p(streams: Vec<StreamInfo>) -> Probe {
    Probe { streams, duration: 2.0, format_name: "matroska,webm".into() }
}

fn enc_codec(a: &StreamAction) -> Option<&str> {
    match a {
        StreamAction::Encode(v) => v.first().map(String::as_str),
        _ => None,
    }
}

// ---- pure planning ----

#[test]
fn h264_aac_to_mp4_all_copy() {
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "h264"), s(1, StreamKind::Audio, "aac")]), "mp4", true);
    assert!(plan.iter().all(|(_, a)| matches!(a, StreamAction::Copy)), "{plan:?}");
}

#[test]
fn vp8_to_mp4_encodes_video_only() {
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "vp8"), s(1, StreamKind::Audio, "opus")]), "mp4", true);
    assert_eq!(enc_codec(&plan[0].1), Some("h264_nvenc"));
    assert!(matches!(plan[1].1, StreamAction::Copy));
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "vp8")]), "mp4", false);
    assert_eq!(enc_codec(&plan[0].1), Some("libx264"));
}

#[test]
fn ass_to_mp4_becomes_mov_text() {
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "h264"), s(1, StreamKind::Subtitle, "ass")]), "mp4", true);
    assert_eq!(enc_codec(&plan[1].1), Some("mov_text"));
}

#[test]
fn pgs_to_mp4_dropped_with_reason() {
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "h264"), s(1, StreamKind::Subtitle, "hdmv_pgs_subtitle")]), "mp4", true);
    match &plan[1].1 {
        StreamAction::Drop(why) => assert!(why.contains("image-based subtitles"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn h264_to_webm_encodes_av1_and_opus() {
    let streams = vec![s(0, StreamKind::Video, "h264"), s(1, StreamKind::Audio, "aac")];
    let plan = plan_streams(&p(streams.clone()), "webm", true);
    assert_eq!(enc_codec(&plan[0].1), Some("av1_nvenc"));
    assert_eq!(enc_codec(&plan[1].1), Some("libopus"));
    let plan = plan_streams(&p(streams), "webm", false);
    assert_eq!(enc_codec(&plan[0].1), Some("libsvtav1"));
}

#[test]
fn pcm_mov_to_mp4_encodes_audio_aac() {
    let plan = plan_streams(&p(vec![s(0, StreamKind::Video, "h264"), s(1, StreamKind::Audio, "pcm_s16le")]), "mp4", true);
    assert!(matches!(plan[0].1, StreamAction::Copy));
    assert_eq!(enc_codec(&plan[1].1), Some("aac"));
    let plan = plan_streams(&p(vec![s(1, StreamKind::Audio, "pcm_s16le")]), "mov", true);
    assert!(matches!(plan[0].1, StreamAction::Copy), "mov keeps PCM");
}

#[test]
fn mkv_copies_everything() {
    let plan = plan_streams(
        &p(vec![s(0, StreamKind::Video, "vp8"), s(1, StreamKind::Subtitle, "hdmv_pgs_subtitle"), s(2, StreamKind::Attachment, "ttf")]),
        "mkv",
        true,
    );
    assert!(plan.iter().all(|(_, a)| matches!(a, StreamAction::Copy)), "{plan:?}");
}

// ---- real conversions ----

fn convert(fixture_name: &str, target_id: &str, kind: StepKind) -> (Ctx, Fidelity) {
    let input = fixture(fixture_name);
    let ext = input.extension().unwrap().to_str().unwrap().to_string();
    let mut c = Ctx::new(input, target(&ext, target_id));
    let f = run_step(&kind, &mut c.step()).unwrap_or_else(|e| panic!("{fixture_name} -> {target_id}: {e}"));
    (c, f)
}

#[test]
fn mkv_to_mp4_remux_is_packet_identical() {
    let (c, f) = convert("multi.mkv", "mp4", StepKind::Video);
    assert_eq!(f, Fidelity::Remux);
    for spec in ["0:v:0", "0:a:0", "0:a:1"] {
        assert_eq!(stream_hash(&c.output, spec), stream_hash(&c.input, spec), "{spec}");
    }
    let j = probe_json(&c.output);
    let subs: Vec<_> = j["streams"].as_array().unwrap().iter().filter(|s| s["codec_type"] == "subtitle").collect();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0]["codec_name"], "mov_text");
    let chapters = std::process::Command::new(&tools().ffprobe)
        .args(["-v", "error", "-show_chapters", "-of", "json", c.output.to_str().unwrap()])
        .output()
        .unwrap();
    let ch: serde_json::Value = serde_json::from_slice(&chapters.stdout).unwrap();
    assert_eq!(ch["chapters"].as_array().unwrap().len(), 2);
}

#[test]
fn dropped_stream_gets_note() {
    let (c, _) = convert("multi.mkv", "mp4", StepKind::Video);
    assert!(c.notes.iter().any(|n| n.contains("attachment")), "{:?}", c.notes);
}

#[test]
fn rotated_mp4_to_mkv_keeps_rotation() {
    let (c, f) = convert("rotated.mp4", "mkv", StepKind::Video);
    assert_eq!(f, Fidelity::Remux);
    let j = probe_json(&c.output);
    let rot = j["streams"][0]["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| d["rotation"].as_i64()))
        .unwrap_or(0);
    assert_eq!(rot.abs(), 90, "{}", j["streams"][0]);
}

#[test]
fn mp4_to_webm_ssim_ge_098() {
    let (c, f) = convert("base.mp4", "webm", StepKind::Video);
    assert_eq!(f, Fidelity::Lossy);
    let o = probe(tools(), "t", &c.output).unwrap();
    assert_eq!(o.first(StreamKind::Video).unwrap().codec, "av1");
    assert!((duration(&c.output) - duration(&c.input)).abs() <= 0.05, "{} vs {}", duration(&c.output), duration(&c.input));
    let v = ssim(&c.input, &c.output);
    assert!(v >= 0.98, "ssim {v}");
}

#[test]
fn mp4_to_gif_caps() {
    let (c, _) = convert("wide.mp4", "gif", StepKind::VideoGif);
    let j = probe_json(&c.output);
    let st = &j["streams"][0];
    assert_eq!(st["codec_name"], "gif");
    assert!(st["width"].as_i64().unwrap() <= 720, "{st}");
    let (n, d) = st["avg_frame_rate"].as_str().unwrap().split_once('/').unwrap();
    let fps: f64 = n.parse::<f64>().unwrap() / d.parse::<f64>().unwrap();
    assert!(fps <= 15.01, "fps {fps}");
}

#[test]
fn mkv_extract_flac_bit_exact_vs_source_audio() {
    let (c, f) = convert("multi.mkv", "flac", StepKind::ExtractAudio);
    assert_eq!(f, Fidelity::Remux, "flac track is copied out");
    assert_eq!(pcm_md5(&c.output), pcm_md5(&c.input));
}

#[test]
fn every_video_source_converts_to_mp4() {
    for f in ["clip.mkv", "clip.mov", "clip.avi", "clip.webm", "clip.wmv", "clip.m4v", "clip.flv", "clip.mpg", "clip.mpeg", "clip.ts", "clip.m2ts", "clip.3gp", "vp8.webm", "pcm.mov"] {
        let (c, _) = convert(f, "mp4", StepKind::Video);
        assert!((duration(&c.output) - 2.0).abs() < 0.15, "{f}: {}", duration(&c.output));
    }
}

#[test]
fn mp4_to_every_video_target() {
    for t in ["mkv", "mov", "m4v", "webm", "avi", "wmv"] {
        let (c, _) = convert("clip.mp4", t, StepKind::Video);
        assert!((duration(&c.output) - 2.0).abs() < 0.15, "{t}: {}", duration(&c.output));
    }
}
