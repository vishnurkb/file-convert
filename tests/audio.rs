mod common;
use common::*;
use fileconvert::engines::{ffprobe::probe, run_step};
use fileconvert::formats::{Fidelity, StepKind};

fn convert(fixture_name: &str, target_id: &str) -> (Ctx, Fidelity) {
    let input = fixture(fixture_name);
    let ext = input.extension().unwrap().to_str().unwrap().to_string();
    let mut c = Ctx::new(input, target(&ext, target_id));
    let f = run_step(&StepKind::Audio, &mut c.step()).unwrap();
    (c, f)
}

#[test]
fn flac_from_wav24_is_bit_exact() {
    let (c, f) = convert("tone24.wav", "flac");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pcm_md5(&c.output), pcm_md5(&c.input));
}

#[test]
fn wav_from_flac24_stays_24bit() {
    let (c, _) = convert("tone24.flac", "wav");
    assert_eq!(probe_json(&c.output)["streams"][0]["codec_name"], "pcm_s24le");
    assert_eq!(pcm_md5(&c.output), pcm_md5(&c.input));
}

#[test]
fn alac_from_flac24_is_bit_exact() {
    let (c, f) = convert("tone24.flac", "m4a-alac");
    assert_eq!(f, Fidelity::Lossless);
    assert_eq!(pcm_md5(&c.output), pcm_md5(&c.input));
}

#[test]
fn aac_to_m4a_is_remux() {
    let (c, f) = convert("tone.aac", "m4a-aac");
    assert_eq!(f, Fidelity::Remux);
    assert_eq!(pcm_md5(&c.output), pcm_md5(&c.input), "stream copy decodes identically");
}

/// Ogg keeps Vorbis comments on the stream, not the container: they must still
/// reach containers that store tags globally.
#[test]
fn ogg_and_opus_title_survives_to_flac_and_mp3() {
    for (src, to) in [("tone.ogg", "flac"), ("tone.opus", "mp3")] {
        let d = tempfile::tempdir().unwrap();
        let ext = src.rsplit('.').next().unwrap();
        let tagged = d.path().join(format!("t.{ext}"));
        ffmpeg(&["-i", fixture(src).to_str().unwrap(), "-c", "copy", "-metadata", "title=FC Title", tagged.to_str().unwrap()]);
        let mut c = Ctx::new(tagged, target(ext, to));
        run_step(&StepKind::Audio, &mut c.step()).unwrap();
        let j = probe_json(&c.output);
        let t = &j["format"]["tags"];
        assert_eq!(t["TITLE"].as_str().or(t["title"].as_str()), Some("FC Title"), "{src} -> {to}: {j}");
    }
}

#[test]
fn mp3_tags_and_cover_survive_to_flac() {
    let (c, _) = convert("tagged.mp3", "flac");
    let j = probe_json(&c.output);
    assert_eq!(j["format"]["tags"]["TITLE"].as_str().or(j["format"]["tags"]["title"].as_str()), Some("FC Title"));
    let has_pic = j["streams"].as_array().unwrap().iter().any(|s| s["disposition"]["attached_pic"] == 1);
    assert!(has_pic, "cover art lost: {j}");
}

#[test]
fn mp3_to_flac_has_lossy_note() {
    let (c, _) = convert("tagged.mp3", "flac");
    assert!(c.notes.iter().any(|n| n.contains("source is lossy")), "{:?}", c.notes);
}

#[test]
fn opus_uses_192k_setting() {
    let (c, f) = convert("noise.wav", "opus");
    assert_eq!(f, Fidelity::Lossy);
    let br: f64 = probe_json(&c.output)["format"]["bit_rate"].as_str().unwrap().parse().unwrap();
    // libopus VBR lands ~0.74x nominal on 3 s noise (measured: 96k->66k, 192k->143k, 256k->205k);
    // this band tells 192k apart from the neighbouring settings.
    assert!((125_000.0..=180_000.0).contains(&br), "bit_rate {br}");
}

#[test]
fn every_audio_source_decodes_to_mp3_with_same_duration() {
    for f in ["tone16.wav", "tone24.flac", "tone.aiff", "tone.wv", "tone.m4a", "alac.m4a", "tone.aac", "tone.ogg", "tone.oga", "tone.opus", "tone.wma"] {
        let (c, _) = convert(f, "mp3");
        assert!((duration(&c.output) - 3.0).abs() < 0.1, "{f}: {}", duration(&c.output));
    }
}

#[test]
fn engine_version_recorded() {
    let (c, _) = convert("tone16.wav", "ogg");
    assert!(c.engines.iter().any(|e| e.starts_with("ffmpeg ")), "{:?}", c.engines);
}

#[test]
fn probe_reads_streams() {
    let p = probe(tools(), "t", &fixture("tagged.mp3")).unwrap();
    assert!((p.duration - 3.0).abs() < 0.1);
    assert!(p.streams.iter().any(|s| s.codec == "mp3"));
    assert!(p.streams.iter().any(|s| s.attached_pic));
}
