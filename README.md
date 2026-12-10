<div align="center">

<img src="assets/banner.svg" alt="File Convert: right-click. Convert. Done." width="100%">

<br>

![Windows](https://img.shields.io/badge/Windows-11-0078D4?style=for-the-badge&logo=windows11&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-MSVC-DEA584?style=for-the-badge&logo=rust&logoColor=black)
![Conversions](https://img.shields.io/badge/conversions-546-8b5cf6?style=for-the-badge)
![Tests](https://img.shields.io/badge/tests-144%20passing-22c55e?style=for-the-badge)
![License](https://img.shields.io/badge/license-MIT-f472b6?style=for-the-badge)

**One right-click. 64 file types. 546 conversions. Nothing leaves your machine.**

[Install](#-install-in-one-double-click) ·
[Use it](#-use-it) ·
[What converts](#-what-converts-to-what) ·
[How it works](#-how-it-works) ·
[Tests](#-tested-end-to-end) ·
[Docs](#-docs)

</div>

---

## Why this exists

Every "convert my file" site wants an upload, a signup, or a watermark. File Convert puts the
converter where the file already is: the Explorer right-click menu. Pick a file, pick a format,
get the result **next to the original**. No window to open, no upload, no re-encode you did not ask for.

<div align="center">
<img src="assets/menu-preview.svg" alt="The File Convert submenu on a PNG file, every entry labelled lossless, best-effort or lossy" width="760">
</div>

## ✨ What makes it different

| | |
|---|---|
| 🎯 **Honest labels** | Every menu entry says what you get: `(lossless)`, `(copy when possible)`, `(best-effort)` or `(quality 95)`. No guessing. |
| 📼 **Copy before re-encode** | Video and audio are *remuxed* (streams copied bit for bit) whenever the target container allows it. Re-encoding only happens when it has to. |
| 🗂️ **Many files, one toast** | Select 30 files, convert once. Jobs run in per-engine queues; you get a single "Converted 30 files" toast with **Open folder**. |
| 🛡️ **Never overwrites, never half-writes** | Output goes to a temporary name, is verified (non-empty, decodes, duration within 0.5 s), then renamed into place. Existing files become `name (1).pdf`. |
| 🧰 **Leaves your Office alone** | Word, Excel and PowerPoint conversions run in their own hidden instances. Your open documents are never touched. |
| 🔍 **Logs everything** | Event log, one history line per job (with fidelity), and crash reports with a dump. A failed toast has **Open log** and **Open crash report** buttons. |
| 🔒 **Local only** | No telemetry, no uploads. The only network use is the one-time engine download at install. |

## 🚀 Install in one double-click

> **You need:** Windows 11 (tested; Windows 10 should work but is untested) · [Rust](https://rustup.rs) (MSVC toolchain) · Visual Studio 2022 Build Tools with the **C++ workload** · about **1.5 GB** of disk for the engines and the build.
> Microsoft Office is optional: only the Word, Excel and PowerPoint formats need it.

```powershell
git clone https://github.com/vishnurkb/file-convert.git
cd file-convert
.\install.bat
```

`install.bat` does everything and stops with a plain-English message if a prerequisite is missing:

| Step | What happens |
|---|---|
| 1 | Checks Rust (MSVC host), the C++ build tools and `tar.exe` |
| 2 | Downloads the pinned engines into `tools/` (FFmpeg, ImageMagick, Pandoc, Tectonic, MuPDF) and **verifies their SHA-256** |
| 3 | Builds `fileconvert.exe` in release mode |
| 4 | Adds the **File Convert** submenu to the right-click menu for 64 file types (current user, **no admin**) |
| 5 | Runs `doctor` on every engine |
| 6 | **Self-test:** converts a PNG, a Markdown file and a generated WAV, and fails loudly if any output is missing |

Safe to re-run. `install.bat /y` skips the confirmation. Undo it any time with `uninstall.bat`.

> [!IMPORTANT]
> The menu points at the folder you installed from. Keep the folder where it is, or run `install.bat` again after moving it.

## 🖱️ Use it

1. Right-click a file (or select many).
2. **Windows 11:** choose **Show more options** (or hold **Shift** while right-clicking).
3. **File Convert → pick a format.**
4. The result appears beside the original and a toast tells you when it is done.

```powershell
$fc = ".\target\release\fileconvert.exe"
& $fc list                       # every supported conversion
& $fc history --last 10          # what you converted, how long it took, how lossless
& $fc doctor                     # check every engine
& $fc convert --to flac --direct --console song.wav   # the same thing the menu runs
```

## 🔄 What converts to what

| Family | From | To (examples) |
|---|---|---|
| 🎬 **Video** | mp4 mkv mov avi webm wmv ts flv 3gp … | mp4 mkv mov m4v webm avi wmv gif · extract audio as flac wav mp3 opus m4a |
| 🎵 **Audio** | flac wav aiff ape aac mp3 ogg opus m4a wma … | flac wav aiff m4a (ALAC or AAC) mp3 ogg opus wma |
| 🖼️ **Images** | png jpg webp avif tiff bmp gif ico heic … | tiff bmp webp avif jpg gif ico **and PDF** |
| 📄 **Documents** | docx doc rtf odt txt md tex html epub | pdf docx doc rtf odt txt md tex html epub |
| 📕 **PDF** | pdf | docx txt, or every page as png / jpg |
| 📊 **Spreadsheets** | xlsx xls ods | pdf xls ods csv |
| 📽️ **Slides** | pptx ppt odp | pdf ppt odp, or every slide as png / jpg |

`fileconvert.exe list` prints all 546 pairs with their labels. The format table lives in
[`src/formats.rs`](src/formats.rs) and every pair is exercised by the test matrix.

## ⚙️ How it works

```mermaid
flowchart LR
    A([Right-click]) --> B[Explorer runs<br/>fileconvert.exe]
    B --> C{First process?}
    C -- yes --> D[Becomes the runner]
    C -- no --> E[Hands its file<br/>to the runner]
    E --> D
    D --> F[Format table picks<br/>the engine steps]
    F --> G[ffmpeg · ImageMagick ·<br/>pandoc · Tectonic · MuPDF ·<br/>Office · Edge]
    G --> H[Verify, then rename<br/>into place]
    H --> I([Toast + history line])
```

One small Rust program, vendored engines, no installer service. The first process Explorer starts
becomes the *runner*; the rest hand their files over and exit, so selecting 30 files does not spawn
30 encoders. Full walkthrough with the failure modes: [`docs/architecture.md`](docs/architecture.md)
(or open the rendered [`docs/architecture.html`](docs/architecture.html)).

## ✅ Tested end to end

Every claim above is backed by a test that runs the real engines on real files:

- **144 tests** in the debug suite, all passing. The release suite passes too.
- A **conversion matrix** runs *every* (source, target) pair and checks the result: stream hashes for
  remuxes, SSIM for lossy image and video, decoded length within 50 ms for audio, a marker string for documents.
- **Edge cases:** empty files, long paths (over 260 characters), Unicode names, files that are open
  elsewhere, engine timeouts and crashes, and Word instances that must never be touched.
- **Benchmarks** are recorded with the commands to repeat them.

```powershell
cargo test                      # about 6 minutes (debug)
cargo test --release            # faster, same tests
python check_docs.py            # fails if the docs no longer match the repo
```

Run [`docs/manual_test.md`](docs/manual_test.md) for the click-through checklist (menu, multi-select, toasts).

## 🧭 Honest limits

- **Windows only**, and on Windows 11 the entry lives under **Show more options**, not the new compact menu.
- **Office formats need Office.** Word, Excel and PowerPoint do the real work for those; there is no LibreOffice fallback by design.
  PowerPoint refuses to convert while *you* have it open (it is a single-instance app), and says so.
- HTML → PDF uses Microsoft Edge, first-time LaTeX → PDF needs internet once to fetch Tectonic's packages.
- "Lossless" means what the label says for that pair. Converting a JPG to PNG cannot un-lose what JPG threw away.
- It builds from source today. A prebuilt installer is the obvious next step.

## 📚 Docs

| | |
|---|---|
| [`start_commands.md`](start_commands.md) | every command, with the directory it runs in and what to expect |
| [`docs/architecture.md`](docs/architecture.md) | components, the right-click flow, data, what breaks when |
| [`docs/decisions.md`](docs/decisions.md) | why it is built this way, newest first |
| [`docs/stack_and_tooling.md`](docs/stack_and_tooling.md) | the stack, the engines and their licenses, rejected alternatives |
| [`docs/structure.md`](docs/structure.md) | what every folder and file is for |
| [`docs/manual_test.md`](docs/manual_test.md) | the by-hand checklist |

## 📜 License

[MIT](LICENSE) for this repository. The engines `install.bat` downloads are separate programs
under their own licenses; see [`docs/stack_and_tooling.md`](docs/stack_and_tooling.md).
