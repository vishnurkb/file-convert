# Architecture

One Rust exe (`fileconvert.exe`) plus vendored engines in `tools/`. Explorer runs the exe once per
selected file; the first process becomes the **runner**, the rest hand their files to it and exit.
The runner routes each file through the **format table** to one or two engines, writes the result
beside the source under a temporary name, verifies it, renames it into place, records one history
line and shows a toast.

## Directory map

```
src/
  main.rs          CLI (clap): convert, install, uninstall, doctor, list, history, logs
  lib.rs           module list
  formats.rs       FORMAT TABLE: source extensions -> targets -> engine steps
  coordinator.rs   single-instance runner: mutex + named pipe + per-engine queues
  router.rs        one job end to end: route, reserve output, run steps, verify, commit, history
  output.rs        ConvertError (the error kinds history records), output naming ("x (1).pdf"),
                   partial files, atomic no-replace rename
  proc.rs          every engine process: no console window, timeout, kill-tree, crash detection
  tools.rs         finds tools/ next to the exe, reads tools.lock.json, locates Edge
  notify.rs        Windows toasts (progress + final)
  registry.rs      Explorer menu install/uninstall (HKCU)
  engines/         one file per engine family (see Components)
  logging/         event log, history.jsonl, crash reports
scripts/setup_tools.ps1   downloads pinned engines, checks SHA-256
tests/             integration tests; matrix_*.rs run every (source, target) pair
```

## Components

| Component | Owns | Entry point | Depends on |
|---|---|---|---|
| CLI | argument parsing, console attach (GUI-subsystem exe) | `src/main.rs` `main` | everything below |
| Format table | which targets each extension offers, label, fidelity, menu group, engine steps | `src/formats.rs` `route`, `targets_for`, `all_pairs` | nothing |
| Coordinator | one runner per user session; queues `cpu` (cores), `nvenc` (2), `word`/`excel`/`ppt` (1 each), `doc` (cores/2); exits 2 s after the last job | `src/coordinator.rs` `submit_or_run` | router, notify |
| Router | a job's whole life; catches panics; always writes exactly one history line | `src/router.rs` `execute` | formats, output, engines, logging |
| Output | `<stem>.partial-<rand>.<ext>` reservation, never overwrites, `\\?\` for long paths | `src/output.rs` `plan_output`, `Pending::commit` | nothing |
| Process runner | spawns engines hidden, kill-on-close job object, timeout, NTSTATUS crash -> crash report | `src/proc.rs` `run` | logging |
| Engines | argument building per tool: `video.rs`/`audio.rs` (ffmpeg), `image.rs`/`imgpdf.rs` (ImageMagick, raw JPEG-in-PDF), `word.rs`/`excel.rs`/`powerpoint.rs` over `com.rs` (Office COM), `pandoc.rs`, `tectonic.rs`, `edge.rs` (HTML->PDF), `mutool.rs` (PDF->text/pages), `ffprobe.rs` | `src/engines/mod.rs` `run_step` (non-Office); router calls Office engines with its `OfficePool` | tools, proc |
| Registry | `HKCU\Software\Classes\SystemFileAssociations\.<ext>\shell\FileConvert` + toast AUMID | `src/registry.rs` `install`, `uninstall` | formats |
| Notify | toast XML, progress updates (after 1 s, >= 250 ms apart) | `src/notify.rs` `progress`, `finished` | WinRT |
| Logging | events, history, crash reports under `%LOCALAPPDATA%\FileConvert` | `src/logging/mod.rs` `event`, `history::append` | nothing |

## Flow: one right-click to one converted file

```mermaid
sequenceDiagram
    participant E as Explorer
    participant C as fileconvert.exe (client)
    participant R as runner (first exe)
    participant Q as engine queue
    participant X as engine (ffmpeg / Office / pandoc ...)
    E->>C: "fileconvert.exe" convert --to mp4 "%1" (one process per file)
    C->>C: try mutex Local\FileConvert.Runner.<hash>
    alt mutex taken
        C->>R: job JSON over \\.\pipe\FileConvert.<session>.<hash>, END
        R-->>C: OK (queued) -> client exits
    else first process
        C->>R: becomes the runner
    end
    R->>Q: queue by engine (cpu / nvenc / word / excel / ppt / doc)
    Q->>X: router::execute -> engine step(s) write <stem>.partial-xxxx.mp4
    X-->>Q: exit code (NTSTATUS => crash report)
    Q->>Q: verify (non-empty, decodes, duration +-0.5 s), rename into place
    Q->>R: JobResult, history.jsonl line
    R->>E: toast "Converted N files - Open folder" (2 s idle -> runner exits)
```

The step that surprises people: **the client returns before the conversion runs.** Its exit code
only says "handed off". Results are in the toast, `fileconvert history`, and the logs. A client
that gets no `OK` retries 30 times, then converts by itself (`coordinator_fallback` event), so a
runner shutting down at the wrong moment cannot lose a file.

Two-step routes (for example DOC -> Markdown is Word to DOCX, then pandoc) pass through
`%TEMP%\FileConvert\<rand>\`, which is removed on every exit path.

## Flow: how a change ships

```mermaid
flowchart LR
    A[edit src/] --> B[cargo test]
    B -->|Office tests| T[run in a normal terminal, not an app sandbox]
    B --> M[matrix: cargo test --release --test matrix_media etc.]
    M --> D[python check_docs.py]
    D --> G[git commit - local only]
    G --> I[cargo build --release + fileconvert install]
```

Fails here, in order of likelihood:

- **Office tests hang ~300 s then time out** when run from a shell whose HKCU is virtualised
  (an app sandbox): Word's PDF prompt is suppressed through an HKCU value Word never sees.
- **The menu does nothing after `cargo clean` or moving the repo**: the registry points at the
  exe's absolute path. Run `install` again.
- **`check_docs.py` reports drift**: a file was added without a row in `docs/structure.md`.

## Data

| What | Where | Lifetime |
|---|---|---|
| Event log, one JSON object per line | `%LOCALAPPDATA%\FileConvert\logs\YYYY-MM-DD.jsonl` | 30 days |
| Conversion history, one line per finished job | `%LOCALAPPDATA%\FileConvert\history.jsonl` | rotated at 10 MB to `history-<stamp>.jsonl` |
| Crash reports (`.txt`, `.dmp` for native crashes) | `%LOCALAPPDATA%\FileConvert\crashes\` | newest 50 |
| Menu state (`InstalledExts`) | `HKCU\Software\FileConvert` | until `uninstall` |
| Runner queues | runner process memory | lost if the runner process is killed; a killed job can leave a `*.partial-*` file beside its source |

`FILECONVERT_HOME` overrides the log root (tests use it; it also changes the runner's mutex
name, so two homes never share a runner).

## Boundaries

| External | Used for | When it is missing or down |
|---|---|---|
| `tools/` engines (ffmpeg, pandoc, ImageMagick, Tectonic, MuPDF) | all non-Office conversions | `doctor` reports it; affected jobs fail with `missing_tool` |
| Microsoft Office (Word, Excel, PowerPoint) via COM | doc/sheet/slide conversions, PDF -> DOCX | those jobs fail; PowerPoint refuses while the user has PowerPoint open (single-instance app) |
| Microsoft Edge (headless) | HTML -> PDF | that route fails |
| Internet | Tectonic's first use of each LaTeX package | first `.tex` conversion fails offline; cached afterwards |
| NVIDIA NVENC | fast H.264 / AV1 encode | CPU encoders instead (libx264 crf 18 / SVT-AV1 crf 30) |
