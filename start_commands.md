# start_commands.md

> Last verified: 2026-12-10 on Windows 11 Pro (build 26300), Rust 1.100.1 MSVC, by running every
> command below. Commands marked NOT VERIFIED were written from reading the code.
> Office-dependent tests were run from a normal PowerShell window (see Troubleshooting).

File Convert has no server, port or browser. "Running it" means: fetch the engines, build the exe,
register the Explorer menu, then right-click files.

## Run it

| # | Directory | Command | Expect |
|---|---|---|---|
| 1 | repo root | `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup_tools.ps1` | `[skip]` or `[get ]` per engine, no `SHA-256 mismatch` |
| 2 | repo root | `cargo build --release` | `Finished \`release\` profile` |
| 3 | repo root | `target\release\fileconvert.exe install` | `File Convert menu added for N file types (...)` |
| 4 | repo root | `target\release\fileconvert.exe doctor` | ten lines starting `ok` (6 engines, Edge, Word, Excel, PowerPoint) |
| 5 | Explorer | right-click a file -> **Show more options** -> **File Convert** -> a format | toast, new file beside the source |

Or just double-click `install.bat` (does steps 1-4, then runs doctor again and converts three
throw-away files as a self-test; window stays open). Undo with `uninstall.bat`.

## Prerequisites

| Thing | Tested on | Check |
|---|---|---|
| Windows | 11 Pro 10.0.26300 | `winver` |
| Rust, MSVC host | rustc 1.100.1, `stable-x86_64-pc-windows-msvc` (pinned by `rust-toolchain.toml`) | `rustup show active-toolchain` |
| Visual Studio Build Tools | 2022 (17.14) with the C++ workload (provides `link.exe`) | `cargo build` links without `link.exe not found` |
| Microsoft Office | Word, Excel, PowerPoint desktop (any recent version; doc/sheet/slide routes only) | `fileconvert doctor` lists them |
| Microsoft Edge | system install (HTML -> PDF only) | `fileconvert doctor` |
| Internet | first `setup_tools.ps1` run (~500 MB) and first use of each LaTeX package | - |
| Python | 3.13 (only for `check_docs.py`) | `python --version` |

Older versions are untested. The GNU Rust toolchain does not work (see `docs/decisions.md`).

## First-time setup

```powershell
git clone <this repo> "D:\File converter"
cd "D:\File converter"
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup_tools.ps1
cargo build --release
target\release\fileconvert.exe install
target\release\fileconvert.exe doctor
```

There is no `.env`: the app reads one optional environment variable, `FILECONVERT_HOME`
(log/history root, default `%LOCALAPPDATA%\FileConvert`). Tests set it themselves; leave it unset
for real use.

`tools\` (engines) and `target\` are gitignored. `setup_tools.ps1` checks each archive's SHA-256
against `scripts\tools.lock.json` and copies the lock into `tools\`, which is how the exe finds
its engines (it looks for `tools\tools.lock.json` up to three folders above itself).

## Everyday commands

All from the repo root; `fc` below means `target\release\fileconvert.exe`.

| Command | Does |
|---|---|
| `fc list` | every supported (source -> target) pair with its menu label |
| `fc convert --to pdf "C:\path\file.docx" --direct --console` | convert without Explorer, print the result |
| `fc history --last 20` | newest 20 conversions: time, ok/FAIL, target, ms, input -> output or error |
| `fc history --failed` | failed conversions only; add `--json` for raw lines |
| `fc logs` | opens `%LOCALAPPDATA%\FileConvert\logs` in Explorer |
| `fc doctor` | checks every engine and Office app |
| `fc uninstall` | removes the menu (keeps logs and history) |

Where things are written:

| What | Path |
|---|---|
| Converted file | beside the source, `name.ext`, or `name (1).ext` if taken; a folder for multi-file outputs (`name_pages\`, `name_slides\`, `name_csv\`) |
| Event log | `%LOCALAPPDATA%\FileConvert\logs\YYYY-MM-DD.jsonl` |
| History | `%LOCALAPPDATA%\FileConvert\history.jsonl` |
| Crash reports | `%LOCALAPPDATA%\FileConvert\crashes\` |

## Verify

```powershell
target\release\fileconvert.exe doctor
copy tests\fixtures\tone16.wav $env:TEMP\tone16.wav
target\release\fileconvert.exe convert --to flac $env:TEMP\tone16.wav --direct --console
target\release\fileconvert.exe history --last 1
```

Expect `doctor` exit 0, then `ok    ...\tone16.wav -> ...\tone16.flac`, then a history line like
`2026-12-10T18:59:22.283+05:30  ok    flac   425 ms  ...\tone16.wav -> ...\tone16.flac`
(`history --json` shows `"fidelity":"lossless"`). `tests\fixtures\` exists after the first
`cargo test` run (fixtures are generated, not committed). The manual Explorer checklist is
`docs\manual_test.md`.

## Tests

| Command | What | Time here |
|---|---|---|
| `cargo test` | everything except benchmarks | ~6 min debug |
| `cargo test --release --test matrix_media` | 270 video/audio pairs | 89 s |
| `cargo test --release --test matrix_images` | 115 image pairs | 26 s |
| `cargo test --release --test matrix_markup` | 50 markup pairs | 22 s |
| `cargo test --release --test matrix_office` | 111 Word/PDF/sheet/slide pairs | 55 s |
| `cargo test --release --test bench -- --ignored --nocapture --test-threads=1` | 1 GB remux, 1080p -> WebM, 100 JPG | ~1 min after a 1 GB fixture is generated |
| `python check_docs.py` | are these docs still true | 1 s |

Office tests (`word`, `office_other`, `matrix_office`, `edge_cases`) take a lock so they run one at a
time inside each test binary; `--test-threads=1` is not needed. They start their own hidden
Word/Excel/PowerPoint and never touch yours, but PowerPoint routes refuse while you have
PowerPoint open (it is single-instance).

## Stopping and resetting

- Nothing runs in the background between conversions: the runner exits 2 s after its last job.
- Remove the menu: `target\release\fileconvert.exe uninstall`.
- Wipe history and logs: delete `%LOCALAPPDATA%\FileConvert` (the next conversion recreates it).
- Re-fetch an engine: delete its folder under `tools\` and run `setup_tools.ps1` again.

## Troubleshooting (all hit while building this)

- **Menu entry does nothing after `cargo clean`, a rebuild into another folder, or moving the
  repo.** The registry stores the exe's absolute path. Run `fileconvert install` again.
- **PDF -> DOCX (and Office tests) hang about 300 s, then fail with a timeout**, when run from an
  app-sandboxed shell (for example an IDE or agent shell whose `HKCU` writes go to a private copy).
  Word's "convert this PDF" prompt is suppressed through `HKCU\...\Word\Options`, and the
  COM-launched Word only sees the real registry. Run Office tests from a normal PowerShell window.
  Explorer-launched conversions are not affected.
- **`link.exe not found` / `dlltool` errors on build.** The MSVC Build Tools C++ workload is
  missing, or the GNU toolchain is active. Install the Build Tools; `rust-toolchain.toml` pins the
  MSVC host.
- **"PowerPoint is already open; close it and try again".** Intended: PowerPoint is
  single-instance and we never automate the user's copy.
- **First `.tex` conversion fails offline.** Tectonic downloads LaTeX packages on first use.
