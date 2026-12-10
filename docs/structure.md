# Structure

What every folder is for and what each file that matters does. The tree is generated from
`git ls-files` by `python check_docs.py --write`; do not edit it by hand. The tables below it are
hand-written. Not tracked, and so not in the tree: `tools/` engines (from `scripts/setup_tools.ps1`),
`target/` (cargo), `tests/fixtures/` (generated on first test run), `.superpowers/` (build-time
plan ledger).

<!-- GENERATED:tree -->
```
|-- assets/
|   |-- banner.svg
|   |-- icon.ico
|   |-- icon.png
|   `-- menu-preview.svg
|-- docs/
|   |-- superpowers/
|   |   |-- plans/
|   |   |   `-- 2026-12-09-file-converter.md
|   |   `-- specs/
|   |       `-- 2026-12-09-file-converter-design.md
|   |-- architecture.html
|   |-- architecture.md
|   |-- decisions.md
|   |-- manual_test.md
|   |-- stack_and_tooling.md
|   `-- structure.md
|-- scripts/
|   |-- architecture_html.ps1
|   |-- setup_tools.ps1
|   `-- tools.lock.json
|-- src/
|   |-- engines/
|   |   |-- audio.rs
|   |   |-- com.rs
|   |   |-- edge.rs
|   |   |-- excel.rs
|   |   |-- ffprobe.rs
|   |   |-- image.rs
|   |   |-- imgpdf.rs
|   |   |-- mod.rs
|   |   |-- mutool.rs
|   |   |-- pandoc.rs
|   |   |-- powerpoint.rs
|   |   |-- tectonic.rs
|   |   |-- video.rs
|   |   `-- word.rs
|   |-- logging/
|   |   |-- crash.rs
|   |   |-- history.rs
|   |   `-- mod.rs
|   |-- coordinator.rs
|   |-- formats.rs
|   |-- lib.rs
|   |-- main.rs
|   |-- notify.rs
|   |-- output.rs
|   |-- proc.rs
|   |-- registry.rs
|   |-- router.rs
|   `-- tools.rs
|-- tests/
|   |-- common/
|   |   |-- matrix.rs
|   |   `-- mod.rs
|   |-- audio.rs
|   |-- bench.rs
|   |-- coordinator.rs
|   |-- edge_cases.rs
|   |-- image.rs
|   |-- logging.rs
|   |-- markup.rs
|   |-- matrix_images.rs
|   |-- matrix_markup.rs
|   |-- matrix_media.rs
|   |-- matrix_office.rs
|   |-- notify.rs
|   |-- office_other.rs
|   |-- output.rs
|   |-- proc.rs
|   |-- registry.rs
|   |-- router.rs
|   |-- tools.rs
|   |-- video.rs
|   `-- word.rs
|-- tools/
|   `-- tools.lock.json
|-- .gitattributes
|-- .gitignore
|-- Cargo.lock
|-- Cargo.toml
|-- check_docs.bat
|-- check_docs.py
|-- install.bat
|-- LICENSE
|-- README.md
|-- rust-toolchain.toml
|-- start_commands.md
`-- uninstall.bat
```
<!-- /GENERATED:tree -->

## Root

| Path | What it is |
|---|---|
| `README.md` | the front page: what it is, install, usage, what converts, honest limits |
| `LICENSE` | MIT for this repository; the downloaded engines keep their own licenses |
| `start_commands.md` | every command, in order, with what to expect; troubleshooting from real failures |
| `install.bat` | the installer: checks Rust/MSVC/tar, fetches engines, builds, adds the menu, runs doctor, then converts three throw-away files as a self-test; `/y` and `/nopause` switches; stays open |
| `uninstall.bat` | removes the menu (`fileconvert uninstall`); keeps history, logs and `tools/` |
| `check_docs.py` | reports when these docs stop matching the repo; `--write` regenerates the tree above |
| `check_docs.bat` | double-click wrapper for `check_docs.py` |
| `Cargo.toml` | one package, lib + bin; release profile uses thin LTO |
| `Cargo.lock` | committed: this is an application, builds must be reproducible |
| `rust-toolchain.toml` | pins `stable` on the MSVC host; the GNU host does not build the `windows` crate |
| `.gitattributes` | LF everywhere except `.ps1`/`.bat` (CRLF: cmd.exe misparses LF batch files) |
| `assets/icon.ico` | menu icon. Compiled into the exe (`include_bytes!`) and written next to it by `install`, because the exe has no Windows icon resource for `Icon=` to point at |
| `assets/banner.svg` | README header image; static SVG, no data |
| `assets/menu-preview.svg` | README illustration of the `.png` submenu, using the real labels from `fileconvert list` |
| `assets/icon.png` | toast icon (`IconUri` of the app's AUMID); also compiled in and written next to the exe by `install` |

## `scripts/` and `tools/`

| Path | What it is |
|---|---|
| `scripts/setup_tools.ps1` | downloads each engine, checks SHA-256, unpacks into `tools/<name>/`, writes a `.version` marker, copies the lock into `tools/` |
| `scripts/architecture_html.ps1` | rebuilds `docs/architecture.html` from `docs/architecture.md` with the vendored pandoc; run after editing the markdown |
| `scripts/tools.lock.json` | pinned version, URL, SHA-256 and exe paths per engine; edit this to upgrade an engine |
| `tools/tools.lock.json` | the copy the exe reads to find its engines (`tools.rs` looks for `tools/tools.lock.json`). Tracked; `setup_tools.ps1` overwrites it with `scripts/tools.lock.json` |

## `src/`

| Path | What it does |
|---|---|
| `src/main.rs` | CLI (`convert`, `install`, `uninstall`, `doctor`, `list`, `history`, `logs`, two hidden test helpers). GUI-subsystem exe: no console flash; other subcommands attach to the parent console |
| `src/lib.rs` | module list; everything except argument parsing lives in the library so `tests/` can call it |
| `src/formats.rs` | **the FORMAT TABLE.** `route(src_ext, target_id)` is what the router, menu and tests all read; change a format here and all three follow |
| `src/router.rs` | `execute(&Job, &Tools, &mut OfficePool) -> JobResult`: one job end to end. Catches panics, so every job writes exactly one history line |
| `src/coordinator.rs` | single-instance runner: mutex, named pipe, per-engine queues, 2 s idle exit, in-process fallback |
| `src/output.rs` | `ConvertError`; `plan_output` reserves `stem.partial-<rand>.ext`; `Pending::commit` renames with no-replace; `extended` adds `\\?\` for long paths |
| `src/proc.rs` | `run`: every engine spawn. Hidden window, kill-on-close job object (kills child trees on timeout), NTSTATUS exit = crash report |
| `src/tools.rs` | finds `tools/` up to 3 folders above the exe; reads versions; finds Edge; `doctor` checks |
| `src/registry.rs` | menu keys under `HKCU\Software\Classes\SystemFileAssociations\.<ext>\shell\FileConvert`, toast AUMID, installed-ext list under `HKCU\Software\FileConvert`; uninstall removes only what it wrote |
| `src/notify.rs` | toast XML and throttled progress updates |
| `src/logging/mod.rs` | daily JSONL event log, whole-line appends under a file lock, retention |
| `src/logging/history.rs` | `history.jsonl`, rotation at 10 MB, `query` across rotated files |
| `src/logging/crash.rs` | panic hook, native exception filter with minidump, engine-crash reports |

### `src/engines/`

| Path | What it does |
|---|---|
| `src/engines/mod.rs` | `run_step` dispatches a non-Office route step; `StepCtx` carries notes and engine versions back to the router |
| `src/engines/ffprobe.rs` | stream inspection (codecs, durations, attached pictures) that video/audio planning depends on |
| `src/engines/video.rs` | remux first: copies every stream the target container can hold; re-encodes only what it cannot (NVENC when present); retries a failed copy as a full re-encode |
| `src/engines/audio.rs` | lossless targets keep bit depth; tags and cover art carried; Ogg sources map tags from the stream |
| `src/engines/image.rs` | ImageMagick for images, ffmpeg/libaom for exact AVIF, frame and ICO rules |
| `src/engines/imgpdf.rs` | JPEG -> PDF without re-encoding: the JPEG bytes become the page image |
| `src/engines/pandoc.rs` | markup <-> markup/docx/odt/epub; `--extract-media` for docx/epub sources; PDF via Tectonic |
| `src/engines/tectonic.rs` | LaTeX -> PDF; runs serialize on a named mutex (parallel first runs corrupted the package cache) |
| `src/engines/edge.rs` | HTML -> PDF with a throwaway Edge profile |
| `src/engines/mutool.rs` | PDF -> text and page images (always into a temp folder: mutool expands `%d` in any output path) |
| `src/engines/com.rs` | late-bound `IDispatch` helpers, `OfficeApp` start/quit/kill-by-PID, `WorkDir` temp folders |
| `src/engines/word.rs` | Word: open read-only on a temp copy, macros off, SaveAs/ExportAsFixedFormat, PDF reflow with the temporary HKCU key |
| `src/engines/excel.rs` | Excel: workbooks, CSV in (UTF-8 via OpenText) and out (one file per sheet) |
| `src/engines/powerpoint.rs` | PowerPoint: refuses if the user's PowerPoint is open; slides to images |

## `tests/`

| Path | What it covers |
|---|---|
| `tests/common/mod.rs` | fixture generation (ffmpeg, ImageMagick, Office), `home()` per-binary log root, `office_lock()` |
| `tests/common/matrix.rs` | matrix driver: stages one source per extension, runs every pair, collects all failures, checks history; media/image/document quality helpers |
| `tests/matrix_media.rs` | 162 video + 108 audio pairs: streamhash for remux, PCM MD5 for lossless, SSIM/duration for lossy, title tags |
| `tests/matrix_images.rs` | 115 image pairs: pixel AE = 0 for lossless, SSIM for lossy, PDF page counts |
| `tests/matrix_markup.rs` | 50 markup pairs: marker text survives |
| `tests/matrix_office.rs` | 111 Word/PDF/sheet/slide pairs, run in the user's real Office (private instances) |
| `tests/edge_cases.rs` | paths over 260 chars, `Ünï 'q' & 100% ^` names through the real exe, a document already open in the user's Word |
| `tests/bench.rs` | ignored by default: 1 GB remux, 60 s 1080p -> WebM, 100 JPG via the coordinator |
| `tests/coordinator.rs` | 30 processes -> one runner, queue isolation, idle exit |
| `tests/router.rs` | routing, two-step chaining, verification, history, panic containment |
| `tests/output.rs` | naming, collisions, partial cleanup, long-path commit |
| `tests/proc.rs` | timeouts, exit-code mapping, crash reports |
| `tests/logging.rs` | events, history, crash reports, retention, concurrent appends |
| `tests/registry.rs` | install/uninstall against a throwaway HKCU key; `%` and quotes in paths |
| `tests/notify.rs` | toast XML |
| `tests/tools.rs` | lock parsing, tool lookup |
| `tests/video.rs` | stream planning (pure) and ffmpeg integration |
| `tests/audio.rs` | audio engine |
| `tests/image.rs` | image engine |
| `tests/markup.rs` | pandoc, Tectonic, Edge, mutool engines |
| `tests/word.rs` | Word engine |
| `tests/office_other.rs` | Excel and PowerPoint engines |

## `docs/`

| Path | What it is |
|---|---|
| `docs/architecture.md` | components, flows (Mermaid), data, boundaries |
| `docs/architecture.html` | browsable snapshot generated from `architecture.md` by `scripts/architecture_html.ps1`; regenerate, do not edit |
| `docs/stack_and_tooling.md` | stack with reasons, agent tooling, rejected alternatives |
| `docs/decisions.md` | append-only decision log |
| `docs/manual_test.md` | Explorer checklist for what automation cannot click |
| `docs/superpowers/specs` | the design spec the build argued from |
| `docs/superpowers/plans` | the implementation plan (18 tasks) |
