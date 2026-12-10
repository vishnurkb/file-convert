//! Shared test helpers: lazily generated fixtures, engine context, media checks.
#![allow(dead_code)]
use fileconvert::engines::StepCtx;
use fileconvert::formats::{route, Target};
use fileconvert::tools::Tools;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

pub mod matrix;

pub fn tools() -> &'static Tools {
    static T: OnceLock<Tools> = OnceLock::new();
    T.get_or_init(|| Tools::locate(&Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug")).expect("run scripts/setup_tools.ps1"))
}

/// One temp FILECONVERT_HOME per test binary (env vars are process-global).
pub fn home() -> &'static Path {
    static H: OnceLock<PathBuf> = OnceLock::new();
    H.get_or_init(|| {
        let d = tempfile::tempdir().unwrap().keep();
        std::env::set_var("FILECONVERT_HOME", &d);
        d
    })
}

pub fn fixtures_dir() -> PathBuf {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn ffmpeg(args: &[&str]) {
    let out = Command::new(&tools().ffmpeg).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().unwrap();
    assert!(out.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn ff_out(args: &[&str]) -> String {
    let out = Command::new(&tools().ffmpeg).args(["-hide_banner", "-nostdin", "-v", "error"]).args(args).output().unwrap();
    assert!(out.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Generate `name` into fixtures/ once (atomic rename), return its path.
pub fn fixture(name: &str) -> PathBuf {
    static GEN: Mutex<()> = Mutex::new(());
    // Build inputs first: the lock below is not reentrant.
    for dep in deps(name) {
        fixture(dep);
    }
    let path = fixtures_dir().join(name);
    let _g = GEN.lock().unwrap_or_else(|e| e.into_inner());
    if path.exists() {
        return path;
    }
    let ext = Path::new(name).extension().unwrap().to_str().unwrap();
    let tmp = fixtures_dir().join(format!("tmp-{name}"));
    let t = tmp.to_str().unwrap();
    let sine = "sine=frequency=440:duration=3:sample_rate=48000";
    match name {
        "cover.jpg" => ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", t]),
        "tone16.wav" => ffmpeg(&["-f", "lavfi", "-i", sine, "-ac", "2", "-c:a", "pcm_s16le", t]),
        "tone24.wav" => ffmpeg(&["-f", "lavfi", "-i", sine, "-ac", "2", "-c:a", "pcm_s24le", t]),
        "noise.wav" => ffmpeg(&["-f", "lavfi", "-i", "anoisesrc=d=3:c=white:r=48000", "-ac", "2", "-c:a", "pcm_s16le", t]),
        "tone24.flac" => ffmpeg(&["-i", fixtures_dir().join("tone24.wav").to_str().unwrap(), "-c:a", "flac", t]),
        "tone.aiff" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "pcm_s16be", t]),
        "tone.wv" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "wavpack", t]),
        "tagged.mp3" => ffmpeg(&[
            "-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-i", fixtures_dir().join("cover.jpg").to_str().unwrap(),
            "-map", "0:a", "-map", "1:v", "-c:a", "libmp3lame", "-b:a", "192k", "-c:v", "copy",
            "-disposition:v", "attached_pic", "-id3v2_version", "3", "-metadata", "title=FC Title", t,
        ]),
        "tone.m4a" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "aac", "-b:a", "192k", "-metadata", "title=FC Title", t]),
        "alac.m4a" => ffmpeg(&["-i", fixtures_dir().join("tone24.wav").to_str().unwrap(), "-c:a", "alac", t]),
        "tone.aac" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "aac", "-b:a", "192k", "-f", "adts", t]),
        "tone.ogg" | "tone.oga" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "libvorbis", "-q:a", "5", "-f", "ogg", t]),
        "tone.opus" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "libopus", "-b:a", "128k", t]),
        "tone.wma" => ffmpeg(&["-i", fixtures_dir().join("tone16.wav").to_str().unwrap(), "-c:a", "wmav2", "-b:a", "128k", t]),
        "base.mp4" => ffmpeg(&[
            "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-f", "lavfi", "-i", "sine=frequency=440:duration=2:sample_rate=48000",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-shortest", t,
        ]),
        "wide.mp4" => ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p", t]),
        "rotated.mp4" => ffmpeg(&["-display_rotation", "90", "-i", fixtures_dir().join("base.mp4").to_str().unwrap(), "-c", "copy", t]),
        "pcm.mov" => av(t, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le"]),
        "vp8.webm" => av(t, &["-c:v", "libvpx", "-b:v", "1M", "-c:a", "libvorbis"]),
        // 60 s of 1080p: long enough to still be encoding while small jobs finish
        "big.mkv" => ffmpeg(&[
            "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=60", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", t,
        ]),
        "multi.mkv" => {
            let d = fixtures_dir();
            let srt = d.join("tmp-sub.srt");
            std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,500\nHello {\\i1}there{\\i0}\n\n").unwrap();
            let meta = d.join("tmp-chap.txt");
            std::fs::write(&meta, ";FFMETADATA1\ntitle=Multi\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n").unwrap();
            let att = d.join("tmp-readme.txt");
            std::fs::write(&att, "attachment").unwrap();
            ffmpeg(&[
                "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=2:sample_rate=48000",
                "-f", "lavfi", "-i", "sine=frequency=660:duration=2:sample_rate=48000",
                "-i", srt.to_str().unwrap(), "-i", meta.to_str().unwrap(),
                "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:s", "-map_metadata", "4", "-map_chapters", "4",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a:0", "flac", "-c:a:1", "aac", "-c:s", "ass",
                "-attach", att.to_str().unwrap(), "-metadata:s:t", "mimetype=text/plain", t,
            ]);
        }
        "clip.mp4" | "clip.m4v" | "clip.mov" | "clip.3gp" | "clip.flv" => av(t, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"]),
        "clip.mkv" => av(t, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"]),
        "clip.avi" => av(t, &["-c:v", "mpeg4", "-q:v", "3", "-c:a", "libmp3lame"]),
        "clip.webm" => av(t, &["-c:v", "libvpx-vp9", "-b:v", "1M", "-c:a", "libopus"]),
        "clip.wmv" => av(t, &["-c:v", "wmv2", "-q:v", "3", "-c:a", "wmav2"]),
        "clip.mpg" | "clip.mpeg" => av(t, &["-c:v", "mpeg2video", "-q:v", "3", "-c:a", "mp2", "-f", "mpeg"]),
        "clip.ts" => av(t, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-f", "mpegts"]),
        "clip.m2ts" => av(t, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-f", "mpegts", "-mpegts_m2ts_mode", "1"]),
        "plasma.png" => magick(&["-size", "200x150", "plasma:fractal", "-seed", "3", "-depth", "8", t]),
        "alpha.png" => magick(&["-size", "64x48", "xc:none", "-fill", "red", "-draw", "circle 32,24 32,6", "-depth", "8", t]),
        "plain.jpg" => magick(&[&dep("plasma.png"), "-quality", "92", t]),
        "photo.jpg" => {
            let icc = r"C:\Windows\System32\spool\drivers\color\sRGB Color Space Profile.icm";
            let mut a = vec![dep("plasma.png")];
            if Path::new(icc).exists() {
                a.extend(["-profile".to_string(), icc.to_string()]);
            }
            a.extend(["-quality".into(), "92".into(), tmp.to_str().unwrap().to_string()]);
            magick(&a.iter().map(String::as_str).collect::<Vec<_>>());
            let with_exif = add_exif_orientation(&std::fs::read(&tmp).unwrap(), 6);
            std::fs::write(&tmp, with_exif).unwrap();
        }
        "cmyk.jpg" => magick(&[&dep("plasma.png"), "-colorspace", "CMYK", "-quality", "92", t]),
        "photo.heic" => magick(&[&dep("plasma.png"), "-quality", "80", t]),
        "photo.avif" => magick(&[&dep("plasma.png"), "-quality", "80", t]),
        "lossless.webp" => magick(&[&dep("plasma.png"), "-define", "webp:lossless=true", t]),
        "icon.ico" => magick(&[&dep("plasma.png"), "-define", "icon:auto-resize=48,16", t]),
        "scan.bmp" => magick(&[&dep("plasma.png"), t]),
        "résumé [1].png" => std::fs::copy(fixtures_dir().join("plasma.png"), &tmp).map(|_| ()).unwrap(),
        "anim.gif" => magick(&["-delay", "20", "-size", "32x32", "xc:red", "xc:green", "xc:blue", "xc:yellow", "xc:white", "-loop", "0", t]),
        "multi.tiff" => magick(&["-size", "32x32", "xc:red", "xc:green", "xc:blue", t]),
        "logo.svg" => std::fs::write(&tmp, r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"><circle cx="20" cy="15" r="10" fill="#0a0"/></svg>"##).unwrap(),
        "report.docx" => {
            let md = fixtures_dir().join("tmp-report.md");
            let img = fixtures_dir().join("plasma.png");
            let brk = "\n```{=openxml}\n<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>\n```\n";
            std::fs::write(
                &md,
                format!(
                    "# Quarterly Report\n\nFC-MARKER-ALPHA café naïve.\n{brk}\n## Table\n\n| Item | Qty |\n|------|-----|\n| Apples | 3 |\n| Pears | 5 |\n{brk}\n## Picture\n\n![plasma]({})\n",
                    img.to_str().unwrap().replace('\\', "/")
                ),
            )
            .unwrap();
            let st = Command::new(&tools().pandoc).args([md.to_str().unwrap(), "-o", t]).status().unwrap();
            assert!(st.success(), "pandoc fixture");
        }
        "report.doc" | "report.docm" | "report.dotx" | "report.rtf" | "report.odt" | "locked.docx" | "sample.pdf" => {
            let (fmt, pw) = match name {
                "report.doc" => (0, ""),
                "report.docm" => (13, ""),
                "report.dotx" => (14, ""),
                "report.rtf" => (6, ""),
                "report.odt" => (23, ""),
                "locked.docx" => (16, "x"),
                _ => (17, ""),
            };
            word_fixture(&dep("report.docx"), t, fmt, pw);
        }
        "book.xlsx" => office_fixture(
            "EXCEL.EXE",
            &format!(
                "$x = New-Object -ComObject Excel.Application; $x.DisplayAlerts = $false;                  try {{ $wb = $x.Workbooks.Add(); while ($wb.Worksheets.Count -gt 1) {{ $wb.Worksheets.Item(2).Delete() }};                  $d = $wb.Worksheets.Item(1); $d.Name = 'Data'; for ($i = 1; $i -le 10; $i++) {{ $d.Range('A' + $i).Value2 = $i }};                  $q = [char]34; $d.Range('B1').Value2 = [string]('na' + [char]0x00EF + 've, ' + $q + 'quoted' + $q);                  $s = $wb.Worksheets.Add([Type]::Missing, $d); $s.Name = 'Summary'; $s.Range('A1').Formula = '=SUM(Data!A1:A10)';                  $wb.SaveAs('{t}', 51); $wb.Close($false) }} finally {{ $x.Quit() }}"
            ),
        ),
        "book.xls" | "book.xlsm" | "book.ods" => {
            let fmt = match ext {
                "xls" => 56,
                "xlsm" => 52,
                _ => 60,
            };
            let src = dep("book.xlsx");
            office_fixture(
                "EXCEL.EXE",
                &format!(
                    "$x = New-Object -ComObject Excel.Application; $x.DisplayAlerts = $false;                      try {{ $wb = $x.Workbooks.Open('{src}', 0, $true); $wb.SaveAs('{t}', {fmt}); $wb.Close($false) }} finally {{ $x.Quit() }}"
                ),
            );
        }
        "book.csv" => std::fs::write(&tmp, "n,label
1,\"naïve, \"\"quoted\"\"\"
2,café
").unwrap(),
        "deck.pptx" => {
            let img = dep("plasma.png");
            office_fixture(
                "POWERPNT.EXE",
                &format!(
                    "$p = New-Object -ComObject PowerPoint.Application;                      try {{ $d = $p.Presentations.Add(0);                      for ($i = 1; $i -le 4; $i++) {{ $s = $d.Slides.Add($i, 2); $s.Shapes.Item(1).TextFrame.TextRange.Text = 'Slide ' + $i + ' FC-MARKER-ALPHA';                      $s.Shapes.Item(2).TextFrame.TextRange.Text = 'café naïve'; $s.NotesPage.Shapes.Placeholders.Item(2).TextFrame.TextRange.Text = 'note ' + $i }};                      [void]$d.Slides.Item(2).Shapes.AddPicture('{img}', 0, -1, 400, 150, 240, 240);                      $d.SaveAs('{t}', 24); $d.Close() }} finally {{ $p.Quit() }}"
                ),
            );
        }
        "deck.ppt" | "deck.pptm" | "deck.odp" => {
            let fmt = match ext {
                "ppt" => 1,
                "pptm" => 25,
                _ => 35,
            };
            let src = dep("deck.pptx");
            office_fixture(
                "POWERPNT.EXE",
                &format!(
                    "$p = New-Object -ComObject PowerPoint.Application;                      try {{ $d = $p.Presentations.Open('{src}', -1, 0, 0); $d.SaveAs('{t}', {fmt}); $d.Close() }} finally {{ $p.Quit() }}"
                ),
            );
        }
        "doc.md" => {
            fig();
            std::fs::write(
                &tmp,
                "# Markup Doc

FC-MARKER-ALPHA café naïve.

| Item | Qty |
|------|-----|
| Apples | 3 |
| Pears | 5 |

![fig](img/fig.png)
",
            )
            .unwrap()
        }
        "doc.tex" => {
            fig();
            std::fs::write(
                &tmp,
                concat!(
                    r"\documentclass{article}\usepackage{amsmath}\usepackage{graphicx}\begin{document}",
                    "
FC-MARKER-ALPHA café
",
                    r"\[ \int_0^1 x^2\,dx = \tfrac{1}{3} \] \includegraphics[width=3cm]{img/fig.png}\end{document}",
                ),
            )
            .unwrap()
        }
        "page.html" => std::fs::write(
            &tmp,
            "<!doctype html><html><head><meta charset=\"utf-8\"><style>.box{background:#1e90ff;width:400px;height:300px}</style></head>             <body><div class=\"box\"></div><p>FC-MARKER-ALPHA café</p></body></html>",
        )
        .unwrap(),
        "doc.rst" => std::fs::write(&tmp, "Rst Doc
=======

FC-MARKER-ALPHA café.

* one
* two
").unwrap(),
        "book.epub" => {
            let st = Command::new(&tools().pandoc).args([&dep("doc.md"), "-o", t, "--resource-path", fixtures_dir().to_str().unwrap()]).status().unwrap();
            assert!(st.success(), "pandoc epub fixture");
        }
        "notes.txt" => std::fs::write(&tmp, "Notes FC-MARKER-ALPHA café\r\nsecond line\r\n").unwrap(),
        other => panic!("no recipe for fixture {other} (.{ext})"),
    }
    std::fs::rename(&tmp, &path).unwrap();
    path
}

/// fixtures/img/fig.png, the relative image doc.md and doc.tex include.
fn fig() {
    let d = fixtures_dir().join("img");
    std::fs::create_dir_all(&d).unwrap();
    if !d.join("fig.png").exists() {
        std::fs::copy(fixtures_dir().join("plasma.png"), d.join("fig.png")).unwrap();
    }
}

/// Events of `kind` logged so far in this test binary's home.
pub fn events(kind: &str) -> Vec<serde_json::Value> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(home().join("logs")).unwrap() {
        for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
            let j: serde_json::Value = serde_json::from_str(l).unwrap();
            if j["kind"] == kind {
                v.push(j);
            }
        }
    }
    v
}

fn deps(name: &str) -> &'static [&'static str] {
    match name {
        "tone24.flac" | "alac.m4a" => &["tone24.wav"],
        "tagged.mp3" => &["tone16.wav", "cover.jpg"],
        "tone.aiff" | "tone.wv" | "tone.m4a" | "tone.aac" | "tone.ogg" | "tone.oga" | "tone.opus" | "tone.wma" => &["tone16.wav"],
        "rotated.mp4" => &["base.mp4"],
        "report.docx" | "deck.pptx" => &["plasma.png"],
        "book.xls" | "book.xlsm" | "book.ods" => &["book.xlsx"],
        "doc.md" | "doc.tex" => &["plasma.png"],
        "book.epub" => &["doc.md"],
        "deck.ppt" | "deck.pptm" | "deck.odp" => &["deck.pptx"],
        "report.doc" | "report.docm" | "report.dotx" | "report.rtf" | "report.odt" | "locked.docx" | "sample.pdf" => &["report.docx"],
        "photo.jpg" | "plain.jpg" | "cmyk.jpg" | "photo.heic" | "photo.avif" | "lossless.webp" | "icon.ico" | "scan.bmp" | "résumé [1].png" => &["plasma.png"],
        _ => &[],
    }
}

fn dep(name: &str) -> String {
    fixtures_dir().join(name).to_str().unwrap().to_string()
}

pub fn magick(args: &[&str]) {
    let out = Command::new(&tools().magick).args(args).output().unwrap();
    assert!(out.status.success(), "magick {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

pub fn magick_out(args: &[&str]) -> String {
    let out = Command::new(&tools().magick).args(args).output().unwrap();
    assert!(out.status.success(), "magick {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Insert a minimal EXIF APP1 (IFD0 with only Orientation) right after SOI.
fn add_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut payload = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    payload.extend_from_slice(&[orientation as u8, 0, 0, 0, 0, 0, 0, 0]);
    let len = (payload.len() + 2) as u16;
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Number of pixels that differ (0 = pixel-exact).
pub fn pixel_diff(a: &Path, b: &Path) -> f64 {
    let out = Command::new(&tools().magick).args(["compare", "-metric", "AE", a.to_str().unwrap(), b.to_str().unwrap(), "null:"]).output().unwrap();
    let s = String::from_utf8_lossy(&out.stderr);
    s.split_whitespace().next().unwrap_or("inf").parse().unwrap_or(f64::INFINITY)
}

/// Normalised RMSE after scaling both to 64x64 (colour sanity check, 0 = same).
pub fn rmse_small(a: &str, b: &str) -> f64 {
    magick_out(&[a, "-resize", "64x64!", "(", b, "-resize", "64x64!", ")", "-metric", "RMSE", "-compare", "-format", "%[distortion]", "info:"])
        .parse()
        .unwrap()
}

/// Save `src` as `out` in Word format `fmt` (with optional password) using a
/// standalone PowerShell COM script, independent of the code under test.
fn word_fixture(src: &str, out: &str, fmt: i32, password: &str) {
    let script = format!(
        "$ErrorActionPreference='Stop'; $w = New-Object -ComObject Word.Application; $w.DisplayAlerts = 0; \
         try {{ $d = $w.Documents.Open('{src}', $false, $true, $false); \
         if ({fmt} -eq 17) {{ $d.ExportAsFixedFormat('{out}', 17) }} elseif ('{password}' -ne '') {{ $d.SaveAs2('{out}', {fmt}, $false, '{password}') }} else {{ $d.SaveAs2('{out}', {fmt}) }}; \
         $d.Close(0) }} finally {{ $w.Quit() }}"
    );
    let st = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap();
    assert!(st.success(), "word fixture {out}");
}

/// Run an Office automation script in a separate PowerShell, then wait for
/// the Office process it started to exit (PowerPoint is single-instance: a
/// lingering one would be "the user's" to the next OfficeApp::start).
fn office_fixture(exe: &str, body: &str) {
    let before = pids(exe);
    let script = format!("$ErrorActionPreference='Stop'; {body}");
    let st = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap();
    assert!(st.success(), "{exe} fixture failed");
    wait_gone(exe, &before);
}

/// Wait up to 30 s until no `exe` PIDs other than `keep` remain.
pub fn wait_gone(exe: &str, keep: &[u32]) {
    let t0 = std::time::Instant::now();
    while pids(exe).iter().any(|p| !keep.contains(p)) {
        assert!(t0.elapsed() < std::time::Duration::from_secs(30), "{exe} did not exit");
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// One entry of a zip (ods/odp/xlsx...) via Windows' bsdtar.
pub fn zip_entry(zip: &Path, entry: &str) -> String {
    let out = Command::new("tar").args(["-xOf", zip.to_str().unwrap(), entry]).output().unwrap();
    assert!(out.status.success(), "tar {zip:?} {entry}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Plain text of a document via pandoc (docx/odt/rtf...).
pub fn doc_text(path: &Path) -> String {
    let out = Command::new(&tools().pandoc).args([path.to_str().unwrap(), "-t", "plain"]).output().unwrap();
    assert!(out.status.success(), "pandoc read {path:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn pdf_pages(path: &Path) -> u32 {
    let out = Command::new(&tools().mutool).args(["info", path.to_str().unwrap()]).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines().find_map(|l| l.trim().strip_prefix("Pages:").map(|n| n.trim().parse().unwrap())).unwrap_or(0)
}

pub fn pids(exe: &str) -> Vec<u32> {
    let out = Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {exe}"), "/FO", "CSV", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split(',').nth(1).map(|p| p.trim_matches('"').parse().ok()).flatten())
        .collect()
}

/// 2 s 640x360 30 fps test pattern + 440 Hz tone, encoded with `codec_args`.
fn av(out: &str, codec_args: &[&str]) {
    let mut a = vec![
        "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-f", "lavfi", "-i", "sine=frequency=440:duration=2:sample_rate=48000", "-shortest",
    ];
    a.extend_from_slice(codec_args);
    a.push(out);
    ffmpeg(&a);
}

/// Packet hash of one output stream after a stream copy (equal => identical packets).
pub fn stream_hash(path: &Path, spec: &str) -> String {
    ff_out(&["-i", path.to_str().unwrap(), "-map", spec, "-c", "copy", "-f", "streamhash", "-hash", "md5", "-"])
        .lines()
        .map(|l| l.rsplit(',').next().unwrap_or("").to_string())
        .collect::<Vec<_>>()
        .join(";")
}

/// Luma-only SSIM (formats like lossy WebP always halve chroma resolution).
pub fn ssim_y(a: &Path, b: &Path) -> f64 {
    ssim_field(a, b, "Y:")
}

/// SSIM "All" of the first video streams of a and b, paired by frame index
/// (Matroska rounds timestamps to 1 ms, which mis-pairs frames by time).
pub fn ssim(a: &Path, b: &Path) -> f64 {
    ssim_field(a, b, "All:")
}

fn ssim_field(a: &Path, b: &Path, field: &str) -> f64 {
    let out = Command::new(&tools().ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i", a.to_str().unwrap(), "-i", b.to_str().unwrap(), "-lavfi", "[0:v]settb=1/1000,setpts=N[a];[1:v]settb=1/1000,setpts=N[b];[a][b]ssim", "-f", "null", "-"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let all = err.rsplit(field).next().unwrap_or("0");
    all.split_whitespace().next().unwrap_or("0").parse().unwrap_or(0.0)
}

/// One Office automation test at a time per test binary.
pub fn office_lock() -> std::sync::MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn target(src_ext: &str, id: &str) -> &'static Target {
    route(src_ext, id).unwrap_or_else(|| panic!("no route {src_ext} -> {id}")).target
}

/// Owned pieces a StepCtx borrows.
pub struct Ctx {
    pub input: PathBuf,
    pub output: PathBuf,
    pub target: &'static Target,
    pub notes: Vec<String>,
    pub engines: Vec<String>,
    _dir: tempfile::TempDir,
}

impl Ctx {
    pub fn new(input: PathBuf, target: &'static Target) -> Ctx {
        home();
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join(format!("out.{}", target.ext));
        Ctx { input, output, target, notes: vec![], engines: vec![], _dir: dir }
    }
    pub fn step(&mut self) -> StepCtx<'_> {
        StepCtx {
            job_id: "test",
            tools: tools(),
            input: &self.input,
            output: &self.output,
            target: self.target,
            notes: &mut self.notes,
            engines: &mut self.engines,
        }
    }
}

/// MD5 of the first audio stream decoded to s32 (identical for bit-exact audio).
pub fn pcm_md5(path: &Path) -> String {
    ff_out(&["-i", path.to_str().unwrap(), "-map", "0:a:0", "-c:a", "pcm_s32le", "-f", "md5", "-"]).trim().to_string()
}

pub fn probe_json(path: &Path) -> serde_json::Value {
    let out = Command::new(&tools().ffprobe)
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", path.to_str().unwrap()])
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

pub fn duration(path: &Path) -> f64 {
    probe_json(path)["format"]["duration"].as_str().unwrap().parse().unwrap()
}
