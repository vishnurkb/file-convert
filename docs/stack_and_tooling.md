# Stack and tooling

## Stack

| Technology | Version | Used for | Why this one |
|---|---|---|---|
| Rust (MSVC host) | 1.100.1 stable, pinned channel in `rust-toolchain.toml` | the whole exe | ~5 ms process start per click and one dependency-free binary; Python measured ~220 ms interpreter start per click. Engines dominate conversion time, so this buys snappiness, not encode speed |
| Visual Studio Build Tools | 2022 17.14 | linker for the MSVC target | the GNU target was tried first to skip a ~2 GB install; its bundled `dlltool` failed on the `windows` crate |
| `windows` crate | 0.61 | Win32 (job objects, pipes, mutex, MoveFileEx, minidumps), COM `IDispatch` for Office, WinRT toasts | Microsoft's own bindings; covers Win32, COM and WinRT in one crate |
| `winreg` | 0.55 | Explorer menu keys under HKCU | small, typed registry API |
| `clap` (derive) | 4 | CLI | default choice, not evaluated against alternatives - cheap to revisit |
| `serde` / `serde_json` | 1 | history and event lines, pipe messages, `tools.lock.json` | default choice |
| `chrono` | 0.4 (clock, std) | local timestamps with offset | the `time` crate needs extra work for the local offset on Windows |
| `thiserror` | 2 | `ConvertError` | default choice |
| `tempfile` (dev) | 3 | test folders | default choice |
| ffmpeg / ffprobe | 8.1.4 (FFmpeg-Builds win64 GPL zip) | all video and audio; AVIF exact-lossless path | only tool with stream copy, NVENC, SVT-AV1, libopus and streamhash in one binary |
| ImageMagick | 7.1.2-37 Q16-HDRI | images, image -> PDF fallback | broadest format coverage including HEIC/AVIF/ICO/SVG |
| pandoc | 3.14 | Markdown / RST / HTML / EPUB / DOCX text conversions | the reference tool for markup conversion |
| Tectonic | 0.17.0 | LaTeX -> PDF (direct and via pandoc) | self-contained TeX engine, no MiKTeX/TeX Live install; fetches packages on demand |
| MuPDF `mutool` | 1.28.5 | PDF -> text, PDF -> page images | fast, accurate text extraction; licence AGPL (fine for personal use only) |
| Microsoft Office (COM) | installed copy | Word / Excel / PowerPoint formats, PDF -> DOCX | native export is the only high-fidelity path for Office formats; LibreOffice rejected (below) |
| Microsoft Edge headless | installed copy | HTML -> PDF | keeps the page's CSS; pandoc's PDF path would re-typeset it through LaTeX |

Engines are downloaded by `scripts/setup_tools.ps1` into `tools/` (gitignored), pinned and
SHA-256-checked by `scripts/tools.lock.json`. MuPDF publishes no hash, so its hash was recorded on
first download ("TOFU").

**Licensing:** the ffmpeg GPL build and MuPDF (AGPL) are fine for personal use. Revisit before
giving the built exe or `tools/` to anyone else.

## Agent tooling

No MCP server, skill or plugin is committed to this repo (no `.mcp.json`, no `.claude/`). Everything
below was per-machine on the machine that built it; a fresh clone gets none of it and needs none of it
to build or run.

| Name | Kind | Scope | What it did *here* | Setup |
|---|---|---|---|---|
| `superpowers` (brainstorming, writing-plans, executing-plans, test-driven-development) | plugin | per-machine | design doc and plan under `docs/superpowers/`, task-by-task execution with a ledger in `.superpowers/` (gitignored) | install from the Claude Code plugin marketplace (exact command NOT VERIFIED) |
| `project-docs` | skill | per-machine (`~/.claude/skills`) | these docs, `check_docs.py` | copy the skill folder |
| Terminal panel tools (Claude desktop app) | built-in | per-machine | ran Office tests and `install` in a real shell, outside the app's registry sandbox | none |
| `ecc` | plugin | per-machine | unused here | - |
| `caveman` | plugin | per-machine | chat style only; no effect on the repo | - |

## Rejected alternatives

| Option | Why not |
|---|---|
| Python core | ~220 ms start per click plus imports; depends on the Store Python install staying intact |
| C# / .NET | SDK not installed; no gain over Rust here |
| PowerShell scripts | 0.5-1 s start, weak error handling, hard to test ~550 pairs |
| Windows 11 top-level menu (IExplorerCommand + sparse package) | needs a signed packaged COM extension; user accepted "Show more options" instead |
| LibreOffice for ODT/ODS/ODP | Office opens and saves those itself; one less 300 MB dependency |
| Engines from PATH / winget | Explorer-launched processes inherit Explorer's PATH from sign-in, so tools installed later stay invisible until sign-out |
| GNU Rust toolchain | bundled `dlltool` lacks the assembler the `windows` crate needs |
| ImageMagick for lossless AVIF | not pixel-exact even at q100 4:4:4; ffmpeg libaom `lossless=1` is |
| Existing app *File Converter* (OSS) | user chose to build; to my knowledge it lacks pandoc/LaTeX/EPUB and explicit remux (not verified) |
