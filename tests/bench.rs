//! Benchmarks (ignored by default):
//!   cargo test --release --test bench -- --ignored --nocapture --test-threads=1
mod common;
use common::matrix::hooks;
use common::*;
use fileconvert::logging;
use fileconvert::router::{self, Job, OfficePool};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn exec(input: &Path, to: &str) -> router::JobResult {
    hooks();
    let job = Job { job_id: logging::new_job_id(), input: input.to_path_buf(), target_id: to.into(), debug_panic: false };
    router::execute(&job, tools(), &mut OfficePool::new())
}

/// >= 1 GB of incompressible 1080p H.264 (lossless noise), cached in fixtures/.
fn one_gb_mkv() -> PathBuf {
    let p = fixtures_dir().join("bench-1g.mkv");
    if std::fs::metadata(&p).map(|m| m.len() >= 1_000_000_000).unwrap_or(false) {
        return p;
    }
    let tmp = fixtures_dir().join("tmp-bench-1g.mkv");
    ffmpeg(&[
        "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=120", "-vf", "noise=alls=60:allf=t",
        "-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-pix_fmt", "yuv420p", "-fs", "1050000000", tmp.to_str().unwrap(),
    ]);
    std::fs::rename(&tmp, &p).unwrap();
    assert!(std::fs::metadata(&p).unwrap().len() >= 1_000_000_000, "bench source under 1 GB");
    p
}

#[test]
#[ignore]
fn bench_remux_1gb_mkv_to_mp4() {
    let src_fx = one_gb_mkv();
    let d = tempfile::tempdir_in(fixtures_dir()).unwrap(); // same volume: no cross-drive copy in the timing
    let src = d.path().join("big.mkv");
    std::fs::hard_link(&src_fx, &src).or_else(|_| std::fs::copy(&src_fx, &src).map(|_| ())).unwrap();
    let t0 = Instant::now();
    let r = exec(&src, "mp4");
    let secs = t0.elapsed().as_secs_f64();
    let gb = std::fs::metadata(&src).unwrap().len() as f64 / 1e9;
    println!("BENCH remux {gb:.2} GB mkv -> mp4: {secs:.2} s ({:?})", r.fidelity);
    assert!(r.error.is_none(), "{r:?}");
    assert!(secs < 10.0, "remux took {secs:.2} s (limit 10 s)");
}

#[test]
#[ignore]
fn bench_60s_1080p_h264_to_webm() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("big.mkv");
    std::fs::copy(fixture("big.mkv"), &src).unwrap();
    let t0 = Instant::now();
    let r = exec(&src, "webm");
    let secs = t0.elapsed().as_secs_f64();
    println!("BENCH 60 s 1080p h264 -> webm: {secs:.2} s ({:.2}x realtime, fidelity {:?})", 60.0 / secs, r.fidelity);
    assert!(r.error.is_none(), "{r:?}");
}

#[test]
#[ignore]
fn bench_100_jpg_to_png_via_coordinator() {
    let home = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..100)
        .map(|i| {
            let p = d.path().join(format!("img{i:03}.jpg"));
            std::fs::copy(fixture("plain.jpg"), &p).unwrap();
            p
        })
        .collect();
    let t0 = Instant::now();
    // Explorer starts one process per selected file
    let mut kids: Vec<_> = files
        .iter()
        .map(|f| Command::new(env!("CARGO_BIN_EXE_fileconvert")).env("FILECONVERT_HOME", home.path()).args(["convert", "--no-toast", "--to", "png"]).arg(f).spawn().unwrap())
        .collect();
    let spawned = t0.elapsed().as_secs_f64();
    let want: Vec<PathBuf> = files.iter().map(|f| f.with_extension("png")).collect();
    while !want.iter().all(|p| p.exists()) {
        assert!(t0.elapsed() < Duration::from_secs(120), "outputs missing after 120 s");
        std::thread::sleep(Duration::from_millis(20));
    }
    let done = t0.elapsed().as_secs_f64();
    for k in &mut kids {
        k.wait().unwrap();
    }
    println!("BENCH 100 jpg -> png via coordinator: spawn {spawned:.2} s, all outputs {done:.2} s ({:.0} files/s)", 100.0 / done);
}
