# Decisions

Append-only, newest first. Each entry is a choice with a real alternative or a workaround for an
outside constraint. The full per-task rulings ledger from the build lived in `.superpowers/`
(gitignored scratch); the ones a future reader needs are here.

## 2026-12-10 — `install.bat` replaces `start_project.bat`, still installs in place
**Context:** the repo is going public, so strangers need one entry point that fails with a
useful message. The earlier `start_project.bat` did the same five steps without prerequisite
help or a self-test.
**Decision:** one `install.bat` (and `uninstall.bat`). It checks Rust's MSVC host, the C++ build
tools (vswhere) and `tar.exe`, runs the five steps, then converts a PNG, a Markdown file and a
generated WAV under a temporary `FILECONVERT_HOME` so the user's history stays clean. It
installs **in place**: the menu points at the cloned folder.
**Trade-off:** deleting or moving the clone leaves a dead menu until `install.bat` is run again
(see the entry below). Copying `tools/` (1.2 GB) to `%LOCALAPPDATA%\Programs` was rejected as
a second copy of the engines. The missing-Rust, wrong-host and missing-MSVC messages are not
verified; only the all-present path ran.
**Revisit if:** a prebuilt release zip is published; then install to a fixed folder.

## 2026-12-10 — The menu stores the exe's absolute path; reinstall after moving or cleaning
**Context:** `install` writes `"<exe>" convert --to <id> "%1"` and `Icon=<exe dir>\icon.ico` for
each extension. `cargo clean`, a rebuild into another folder, or moving the repo leaves the menu
pointing at nothing.
**Decision:** no installer or fixed install folder in v1; run `fileconvert install` again.
**Trade-off:** a silent dead menu after `cargo clean` until reinstalled.
**Revisit if:** anyone else uses it: then copy the exe and `tools/` to `%LOCALAPPDATA%\Programs`.

## 2026-12-10 — Long paths (> 260 chars): our own Win32 calls use `\\?\`, engines get workarounds
**Context:** Rust std adds `\\?\` itself, raw `MoveFileExW` does not; mutool fails on long paths
in both forms; `CreateProcess` rejects a working folder of 248+ chars; ffmpeg, pandoc and
ImageMagick accept long paths.
**Decision:** `output::extended` for our rename; mutool reads a hard link (or copy) in its temp
folder; pandoc runs without a working folder and with absolute `--extract-media` when the output
folder is that long.
**Trade-off:** extracted-media links are absolute in that case only. tex -> pdf (Tectonic needs
its working folder) and html -> pdf (Edge) in such folders are untested and likely fail.
**Revisit if:** someone converts LaTeX or HTML in deep folders.

## 2026-12-10 — How the matrix tests judge "same quality"
**Context:** spec §7 asked for packet hashes for remux, SSIM >= 0.98 and duration within 50 ms
for lossy media.
**Decision:**
- Remux = per-stream `streamhash` equal, falling back to decoded MD5 where the muxer legitimately
  rewrites framing (ADTS, Annex B).
- Duration = decoded frames / fps and decoded samples / rate, not container duration (MP3/WMA
  priming and ASF preroll add ~86 ms to avi/wmv that is not content).
- Lossy-video SSIM may skip one leading frame on either side: ffmpeg duplicates frame 0 for A/V
  sync when video starts ~21 ms after audio (ts/avi/flv -> wmv gives 61 vs 60 frames).
- Lossy images: JPG >= 0.97 (and quality must read 95), GIF >= 0.89, others 0.98. The test
  image measures 0.979 / 0.899 at the spec's own fixed q95 / 256-colour settings.
**Trade-off:** a regression between 0.97 and 0.98 SSIM, or up to ~90 ms encoder padding in
avi/wmv, passes unflagged.
**Revisit if:** quality settings change; re-measure first.

## 2026-12-10 — Matrix runs through `router::execute` in-process, not the exe per pair
**Context:** 546 pairs; spawning the exe per pair adds process and coordinator overhead and makes
failures harder to attribute.
**Decision:** matrix tests call the function the CLI and runner both call; the real exe is
covered by the unicode/symbol filename test across every family.
**Trade-off:** a bug only in CLI argument handling for one specific pair would go unseen.

## 2026-12-10 — Office tests must run from a real shell
**Context:** app-sandboxed shells (agent/IDE terminals) redirect `HKCU` writes to a private copy.
PDF -> DOCX relies on an HKCU value Word reads; the COM-launched Word reads the real registry.
**Decision:** no code change; documented in `start_commands.md`. The Office matrix (111 pairs)
was verified from a normal PowerShell window.

## 2026-12-10 — `MultiSelectModel=Player` on every menu verb
**Context:** Explorer hides static verbs when more than 15 files are selected under the default
model; with `Player` it launches the exe once per file.
**Decision:** set `Player`; the single-instance runner turns N launches into one batch.
**Trade-off:** NOT verified with a real 30-file right-click at the time of writing (see
`docs/manual_test.md`). If Explorer still caps it, the fix is a `DropTarget` or
`IExplorerCommand` handler.

## 2026-12-10 — Runner names carry a hash of the log home
**Context:** tests set `FILECONVERT_HOME`; with bare names a test run would hand jobs to the
user's real runner (or another test's).
**Decision:** `Local\FileConvert.Runner.<hash>` and `\\.\pipe\FileConvert.<session>.<hash>`.
Clients get an `OK` after their job is queued; without it they retry 30 times, then convert
themselves.
**Trade-off:** two homes on one machine run two runners (only possible through the env var).

## 2026-12-10 — No 300 ms batching window
**Context:** spec §4 suggested batching arrivals for 300 ms.
**Decision:** each engine queue starts at once; the runner's lifetime (until 2 s idle) is the
batch, and the final toast covers everything it did.
**Trade-off:** none found; the window would only add latency to single-file clicks.

## 2026-12-09 — PowerPoint: refuse while the user has it open
**Context:** PowerPoint is single-instance: `CoCreateInstance` returns the user's own copy.
**Decision:** if no new POWERPNT process appears, refuse with "PowerPoint is already open; close
it and try again" and touch nothing. Word and Excel start private hidden instances. An instance
that picks up a user's document (Explorer can route a double-click into it) is handed over,
made visible and left running instead of quit.
**Trade-off:** slide conversions fail while PowerPoint is open.

## 2026-12-09 — Word's PDF prompt is suppressed by a temporary HKCU value
**Context:** `Documents.Open(pdf)` shows a "Word will now convert your PDF" dialog even with
`DisplayAlerts=0`; the hidden instance hangs until the watchdog.
**Decision:** set `HKCU\Software\Microsoft\Office\<ver>\Word\Options\DisableConvertPdfWarning=1`
only for the duration of a PDF -> DOCX job, then restore the previous value (or delete it).
**Trade-off:** a user opening a PDF in Word during those seconds skips the prompt once.
Office always works on a `%TEMP%` copy of the input (a stale `~$` owner file from a killed Word
caused an invisible "file in use" prompt).

## 2026-12-09 — AVIF "lossless if source is": ffmpeg for exact, ImageMagick otherwise
**Context:** the vendored ImageMagick's AVIF is not pixel-exact even at q100 4:4:4.
**Decision:** opaque 8-bit lossless sources -> ffmpeg libaom `lossless=1`, gbrp (exact, reported
lossless); alpha or 16-bit -> ImageMagick q100 4:4:4, reported lossy with a note; lossy
sources -> q95.
**Trade-off:** the exact path does not carry ICC/EXIF (orientation is baked in). JPEG -> PDF
also does not embed the JPEG's ICC profile.

## 2026-12-09 — Lossy defaults and GIF cap (spec §10.7-8)
**Decision:** MP3 320k, AAC 256k, Opus 192k, JPG/WebP/AVIF q95, h264_nvenc cq 19 (CPU fallback
libx264 crf 18), av1_nvenc cq 28 (CPU fallback SVT-AV1 crf 30). GIF output 100/7 ≈ 14.3 fps
(GIF delays are whole centiseconds; "15 fps" plays at 16.7) and 720 px wide.
**Revisit if:** files are too big or visibly soft.

## 2026-12-09 — Fidelity is reported per job, not per menu entry
**Context:** the menu label shows the best a route can do; the actual result depends on the
source (AAC -> M4A is a remux, MP3 -> M4A is a lossy re-encode).
**Decision:** reported fidelity = the weakest step's actual result; lossy -> lossless reports
lossless plus a "quality can't exceed the source" note.

## 2026-12-09 — Office, Edge and engines located, not taken from PATH (spec §10.2, 10.4-6)
**Decision:** engines vendored in `tools/`; Office via COM ProgIDs; Edge via App Paths. No
LibreOffice (Office opens ODF itself). HTML -> PDF via Edge (keeps CSS). PDF -> DOCX via Word's
PDF reflow (best available offline; labelled best-effort).

## 2026-12-09 — No fallback output folder (spec §10.9)
**Decision:** if the source folder is not writable, fail with a toast; never write somewhere
else. Multi-sheet -> one CSV per sheet in a folder, PDF/slides -> images in a folder (spec §10.10);
CSV output is always a folder, even for one sheet.

## 2026-12-09 — Rust + MSVC (spec §10.1, 10.3)
**Context:** spec §10.3 planned the GNU toolchain to avoid a ~2 GB Build Tools install.
**Decision:** the GNU attempt failed (bundled `dlltool` lacks the assembler); user installed
Visual Studio Build Tools 2022 and the MSVC host is pinned. Rust over Python because start-up
per click is ~5 ms vs ~220 ms; conversion speed is the engines' either way.
