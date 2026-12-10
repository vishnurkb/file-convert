# File Convert — right-click converter for Windows (design)

Date: 2026-12-09 · Status: draft, awaiting approval

## 1. Intent

Converting documents, audio, and video between formats takes the user too long today.
Goal: right-click any supported file in Explorer → **File Convert → <target format>** →
converted file appears **in the same folder** as the source, as fast as the machine allows,
with **no quality loss wherever that is physically possible**, and the best achievable
quality (clearly labeled) where it isn't.

## 2. Goals / non-goals / anti-goals

**Goals**
- Classic Explorer context submenu (under "Show more options" / Shift+right-click on Win 11).
  User confirmed this is acceptable.
- Broad format coverage across video, audio, images, Word-type docs, PDF, markup
  (Markdown/LaTeX/HTML/EPUB), spreadsheets, slides — matrix in §5.
- Lossless by default: remux instead of re-encode, lossless codecs when target allows,
  native Office export for Office files.
- Fast: no console flash, ~instant start, GPU (NVENC) video encoding, parallel batch.
- Multi-select: select 50 files → one conversion run, one progress notification.
- Every (source → target) pair in the registry covered by an automated end-to-end test.

**Non-goals (v1)**
- Top-level Windows 11 menu (needs signed packaged COM extension; user declined).
- GUI app, settings screen, per-conversion quality sliders, trimming/resizing/compression.
- macOS/Linux. Cloud conversion. HEIC as an *output* format.

**Anti-goals (failure even if it "works")**
- Overwriting or modifying the source file, or silently overwriting an existing output.
- Labeling a lossy conversion as lossless, or silently re-encoding when a stream copy works.
- Leaving hidden WINWORD.EXE / EXCEL.EXE processes running after a job.
- Console windows flashing on every click.
- Half-written output files left behind after a failure.

## 3. Approaches considered

| Approach | Trade-off | Verdict |
|---|---|---|
| **A. Python core + registry menu** | Fastest to build; ~220 ms interpreter start (measured) + import time per click; depends on Store Python install staying intact | Rejected in favour of D |
| **B. C#/.NET single exe** | Fast start, good COM support; .NET SDK not installed, no gain over Rust | Rejected |
| **C. PowerShell scripts** | No installs; 0.5–1 s start, weak error handling, hard to test ~150 pairs | Rejected |
| **D. Rust single exe + registry menu** | ~5 ms start, single self-contained binary, strong typing for the format table; Office COM late-binding is more code than in Python | **Chosen** |
| Prior art: *File Converter* (Adrien Allard, OSS) | Exists today; to my knowledge lacks pandoc/LaTeX/EPUB, explicit remux, test suite (not verified) | Mentioned to user; user chose to build |

**Honest note on "Rust is faster":** conversion time is dominated by the engines
(ffmpeg, Word, pandoc, ImageMagick), which are identical in every approach. Rust saves
~0.2–0.5 s of startup per click and gives a dependency-free exe. It does **not** make a
video encode faster — NVENC and stream-copy do that. User said "your call"; Rust chosen
because it is doable, snappier per click, and removes the Python runtime as a failure point.

## 4. Architecture

```
Explorer right-click
  └─ registry verb (HKCU, per extension)  ──►  fileconvert.exe convert --to <target-id> "<file>"
                                                  │
                     ┌────────────────────────────┘
                     ▼
         single-instance coordinator (named mutex + named pipe)
           - first process = runner; later processes hand off their file and exit
           - runner batches files arriving within ~300 ms, then works the queue
                     │
                     ▼
         router: (source ext, target id) → recipe from FORMAT TABLE
                     │  (recipe may chain ≤2 engines via temp dir, e.g. DOC→DOCX→MD)
                     ▼
  ┌─────────┬───────────────┬──────────┬────────────┬──────────┬──────────┬─────────┐
  │ ffmpeg/ │ Office COM    │ pandoc   │ Tectonic   │ Image-   │ mutool   │ Edge    │
  │ ffprobe │ Word/Excel/PPT│          │ (LaTeX)    │ Magick   │ (MuPDF)  │ headless│
  └─────────┴───────────────┴──────────┴────────────┴──────────┴──────────┴─────────┘
                     │
                     ▼
         write to "<stem>.partial-<rand>.<ext>" in target dir → verify → atomic rename
                     │
                     ▼
         Windows toast: progress bar while running; "Done (2.1 s) · Open folder" / error + log path
```

**Single source of truth:** one `FORMAT TABLE` in code (source extensions, target id,
menu label, engine recipe, lossless flag). `fileconvert install` generates the registry
menu from it; the router executes from it; the test suite enumerates it. Menu, engine and
tests cannot drift apart.

**CLI surface** (exe built with `windows_subsystem = "windows"` → no console; CLI output
goes to a log, or to console when run with `--console`):
- `fileconvert convert --to <id> <files…>` — what the menu calls
- `fileconvert install` / `uninstall` — write/remove HKCU registry keys (no admin)
- `fileconvert doctor` — verify every engine is present, runnable, right version
- `fileconvert list` — print the format table

**Engines are vendored**, not taken from PATH: `tools/` next to the exe, fetched by
`scripts/setup_tools.ps1` with pinned versions + SHA-256 checks, gitignored. Reason:
Explorer-launched processes inherit Explorer's PATH from login; tools installed later via
winget would be invisible until sign-out — a real, confusing failure mode. Office and
Edge are system-installed and located via registry.

**Registry layout** (per extension, HKCU, no admin):
`HKCU\Software\Classes\SystemFileAssociations\.<ext>\shell\FileConvert`
with `MUIVerb="File Convert"`, `SubCommands=""`, `Icon=<exe>`, and nested
`shell\<nn_targetid>\command = "<exe>" convert --to <id> "%1"`. Separators group
lossless vs lossy targets. Labels state the truth: `FLAC (lossless)`, `MP3 (320k)`,
`DOCX (best-effort)`.

## 5. Format matrix

Legend: **L** = lossless / exact, **Q** = lossy, max-quality settings, **B** = best-effort
reconstruction (layout may break), **R** = remux (stream copy, lossless, seconds).

### Video — sources: mp4 mkv mov avi webm wmv m4v flv mpg mpeg ts m2ts 3gp
| Target | Rule |
|---|---|
| MP4, MKV, MOV, M4V | Per stream: **R** if target container supports the codec, else re-encode only that stream (**Q**). Subtitles converted (e.g. ASS→mov_text) or dropped with a note. |
| WebM | **R** if VP8/VP9/AV1 + Opus/Vorbis already, else AV1 via `av1_nvenc` (RTX 4050 supports it) + Opus 192k (**Q**) |
| AVI, WMV | **Q** (H.264/MPEG-4 + MP3 for AVI; WMV2 + WMA for WMV) |
| GIF | **Q**, two-pass palette, source fps capped at 15, width capped at 720 |
| Extract audio → MP3 / M4A (AAC) / FLAC / WAV / Opus | **R** when codec matches target (e.g. AAC→M4A), else audio rules below |

Re-encode defaults: `h264_nvenc`/`hevc_nvenc`/`av1_nvenc`, `-preset p7 -tune hq -rc vbr -cq 19`,
fallback to `libx264 -crf 18 -preset slow` if NVENC unavailable. Preserve resolution, fps,
HDR metadata, rotation, chapters, all audio tracks, global metadata.

### Audio — sources: mp3 wav flac m4a aac ogg oga opus wma aiff aif ape wv
| Target | Rule |
|---|---|
| FLAC, WAV, AIFF, M4A (ALAC) | **L** — bit-exact PCM. If source is lossy, toast notes "can't restore quality". |
| MP3 | **Q** LAME 320k CBR |
| M4A (AAC) | **Q** 256k |
| OGG (Vorbis) | **Q** q8 |
| Opus | **Q** 192k |
| WMA | **Q** wmav2 192k |
Same-codec targets (e.g. AAC .aac → .m4a) are **R**. Tags + cover art preserved.

### Images — sources: png jpg jpeg jfif webp heic heif avif tif tiff bmp gif ico svg
| Target | Rule |
|---|---|
| PNG, TIFF, BMP | **L** |
| WebP, AVIF | **L** (lossless mode) if source is lossless; **Q** (q95) if source is lossy |
| JPG | **Q** q95, 4:4:4 chroma |
| GIF | **Q** (palette) unless source ≤256 colours; animation preserved from GIF/WebP |
| ICO | multi-size 16/32/48/256 |
| PDF | **L** — JPEG bytes embedded as-is (no re-encode), others Flate-compressed |
EXIF, ICC profile, orientation preserved. Multi-page TIFF → multi-page PDF.

### Word-type documents — sources: docx docm doc dotx rtf odt txt
| Target | Engine | Rule |
|---|---|---|
| PDF | Word `ExportAsFixedFormat` | **L** (visual fidelity = Word's own) |
| DOCX, DOC, RTF, ODT, TXT | Word `SaveAs2` | DOCX/DOC/ODT **L**-ish (Word's own); RTF/TXT lose features → **B**/**Q** labeled |
| Markdown, LaTeX, HTML, EPUB | Word→DOCX (if needed) → pandoc | **B** |

### PDF — source: pdf
| Target | Engine | Rule |
|---|---|---|
| DOCX | Word PDF Reflow | **B** |
| TXT | mutool | text only |
| PNG / JPG (pages) | mutool, 300 dpi | output folder `<stem>_pages\` |

### Markup — sources: md markdown tex html htm epub rst
| Target | Engine | Rule |
|---|---|---|
| PDF from .tex | Tectonic (real LaTeX compile) | **L** |
| PDF from .html/.htm | Edge headless `--print-to-pdf` | faithful CSS rendering |
| PDF from md/rst/epub | pandoc → Tectonic | |
| DOCX, HTML, Markdown, LaTeX, EPUB, ODT, TXT | pandoc | **B** (semantic, not visual) |

### Spreadsheets — sources: xlsx xlsm xls csv ods
| Target | Rule |
|---|---|
| XLSX, XLS, ODS | Excel `SaveAs` |
| CSV | UTF-8 (`xlCSVUTF8`); multi-sheet workbook → one CSV per sheet `<stem> - <sheet>.csv` |
| PDF | Excel `ExportAsFixedFormat`, all sheets |

### Slides — sources: pptx pptm ppt odp
| Target | Rule |
|---|---|
| PDF, PPTX, PPT, ODP | PowerPoint `SaveAs` / `ExportAsFixedFormat` |
| PNG / JPG (slides) | PowerPoint export at 1920 px wide → `<stem>_slides\` |

## 6. Behaviour details

- **Output location:** same folder as source, same stem, new extension. If the name
  exists → `name (1).ext`, `name (2).ext` … Never overwrite, never touch the source.
- **Atomic writes:** engine writes to `<stem>.partial-<rand>.<ext>`; on success the
  output is verified (non-empty, opens/decodes) then renamed; on failure the partial is deleted.
- **Unwritable folder** (e.g. Program Files, read-only share): error toast, no fallback location.
- **Concurrency in the runner:** images/audio = CPU cores; NVENC video = 2 at a time;
  Office = 1 at a time per app (COM automation is not safely parallel); pandoc/Tectonic = cores/2.
- **Office automation safety:** fresh instance per batch, `Visible=false`,
  `DisplayAlerts=none`, macros force-disabled (`AutomationSecurity=3`), files opened
  read-only, per-file timeout (default 120 s), and on timeout/crash kill only the Office
  process *we* started (tracked by PID). Password-protected files → clear error, no prompt.
- **Feedback:** Windows toast with progress bar for jobs > 1 s; final toast with time and
  "Open folder". Errors → toast + `%LOCALAPPDATA%\FileConvert\logs\<date>.log`.
- **Lossy-source note:** converting MP3→FLAC, JPG→PNG etc. works but the toast says the
  quality can't exceed the source.

## 6a. Logging, conversion history, crash reports (added 2026-12-09 at user request)

User asked to "track every step, crash reports, and what conversions are happening".

- **Root:** `%LOCALAPPDATA%\FileConvert\` (overridable via `FILECONVERT_HOME`). Local only,
  never uploaded. Contains full file paths — that is the point, and why it stays local.
- **Event log** `logs\YYYY-MM-DD.jsonl`: one JSON object per line for every step —
  runner start/stop, multi-select hand-offs, job queued/started/done/failed, every engine
  process spawned (exact args, cwd, exit code, time), Office instance start/kill, toast
  failures, retention runs.
- **Conversion history** `history.jsonl`: exactly one line per finished job, success or
  failure — time, input + size, target, output + size, actual fidelity, notes (dropped
  streams, lossy source, first frame only), error kind + message, duration, engine
  versions, crash report path. `fileconvert history [--failed] [--last N] [--json]` reads it;
  `fileconvert logs` opens the folder.
- **Crash reports** `crashes\`: (a) our own panics → text report with message, backtrace,
  args, current job; (b) native crashes of our exe (access violation etc.) → report +
  minidump (`.dmp`); (c) engine crashes (ffmpeg NTSTATUS exit, Office RPC disconnect) →
  report with command line + stderr tail. A crash inside one job never kills the batch;
  the failure toast offers "Open crash report".
- **Concurrency:** many processes append at once → each line written whole under a file lock.
- **Retention:** logs 30 days, newest 50 crash reports, history rotated at 10 MB.

## 7. Testing (end-to-end)

- **Fixture generator** (run once, cached in `tests/fixtures/`, gitignored): ffmpeg
  `testsrc2`/`sine` for media in every source container (incl. multi-audio-track,
  subtitles, rotation, cover art); ImageMagick for images (incl. alpha, EXIF orientation,
  CMYK JPEG, animated GIF); Word/Excel/PowerPoint COM for Office files with tables,
  images, headers, multiple sheets, formulas, speaker notes; hand-written md/tex/html/epub.
- **Matrix test:** for every (source, target) row in the FORMAT TABLE, run the real CLI
  and assert:
  - output exists, non-empty, decodes/opens (ffprobe / `magick identify` / mutool page
    count / reopen in Office);
  - **R / L media:** per-stream packet hash equal (`ffmpeg -f streamhash`) for remux;
    decoded PCM MD5 equal for lossless audio; pixel diff = 0 (`magick compare -metric AE`)
    for lossless images;
  - **Q media:** SSIM ≥ 0.98, same resolution/fps, duration within 50 ms; audio same
    sample rate/channels;
  - **documents:** page count equal (Word's own count vs PDF), marker strings present in
    extracted text;
  - metadata preserved (title tag, EXIF orientation, cover art).
- **Edge cases:** unicode + spaces + `&`, `'`, `%` in filenames (registry quoting!), long
  paths (>260), output name collision, read-only folder, corrupt input, 0-byte file,
  password-protected DOCX, Office already open with the same file.
- **Registry:** `install` creates exactly the expected keys; `uninstall` leaves none.
- **Multi-select:** 30 mixed files launched as 30 processes → one runner, 30 outputs, no
  duplicates.
- **Speed benchmarks** recorded in test output: 1 GB MKV→MP4 remux (target < 10 s on
  SSD), 1 min 1080p H.264→WebM (NVENC), 100 JPG→PNG batch.
- **Manual Explorer checklist** (`docs/manual_test.md`): the bits automation can't press —
  real right-click, submenu appears per type, Shift+right-click on Win 11, toast clicks.

## 8. Constraints / environment (checked 2026-12-09)

- Windows 11 Pro, Ryzen 7 7735HS, RTX 4050 Laptop (NVENC incl. AV1), Microsoft Office
  (Word/Excel/PowerPoint) installed, Edge present.
- rustup installed but **no toolchain**, **no MSVC build tools**. Original plan was the GNU
  toolchain to avoid a ~2 GB Visual Studio Build Tools install. **Updated 2026-12-10:** the GNU
  toolchain failed (bundled `dlltool` lacks the assembler the `windows` crate needs); the user
  installed Visual Studio Build Tools 2022 and `rust-toolchain.toml` pins the MSVC host.
- Missing engines to vendor: ffmpeg (full build with NVENC, libmp3lame, libopus, libvorbis,
  libvpx), pandoc, ImageMagick (with HEIC/AVIF delegates), Tectonic, mutool. ≈ 500 MB.
- Tectonic downloads LaTeX packages on first use per package → first .tex conversion needs
  internet; cached after.
- Licensing: ffmpeg GPL build and MuPDF (AGPL) are fine for personal use; revisit before
  distributing to anyone else.
- Folder is not a git repo yet.

## 9. Project layout

```
README.md, start_project.md, .gitignore
Cargo.toml
src/            main.rs (CLI), formats.rs (FORMAT TABLE), router.rs, coordinator.rs,
                engines/{ffmpeg,office,pandoc,tectonic,imagemagick,mutool,edge}.rs,
                registry.rs, notify.rs, output.rs (naming + atomic write)
tests/          matrix.rs, edge_cases.rs, registry.rs, fixtures/ (generated, gitignored)
scripts/        setup_tools.ps1 (pinned + hashed downloads)
tools/          vendored engines (gitignored)
docs/           architecture.md, stack_and_tooling.md, decisions.md, manual_test.md
```

## 10. Calls made by Claude (check these)

1. Rust over Python (user: "your call, check Rust") — speed gain is startup only.
2. Engines vendored in `tools/`, not PATH.
3. GNU Rust toolchain instead of MSVC to skip a ~2 GB install. (Reversed: MSVC, see §8.)
4. No LibreOffice — Office covers ODT/ODS/ODP via its own import/export.
5. HTML→PDF via Edge headless (keeps CSS) instead of pandoc.
6. PDF→DOCX via Word's PDF Reflow (best available offline).
7. Lossy defaults: MP3 320k, AAC 256k, Opus 192k, JPG/WebP/AVIF q95, NVENC cq 19.
8. GIF output capped at 15 fps / 720 px wide (unbounded GIFs get enormous).
9. No fallback output folder when source folder is unwritable — error instead.
10. Multi-sheet → one CSV per sheet; PDF/slides → images go in a subfolder.

## 11. Left to the builder

Exact crate choices (COM via `windows` crate IDispatch, toast via WinRT), exact ffmpeg
codec-compatibility table per container, coordinator batching window tuning, how Explorer
actually invokes static verbs on multi-select (verify empirically: per-file launch vs
>15-item prompt), icon art.
