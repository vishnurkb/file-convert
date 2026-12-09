# File Convert Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust exe (`fileconvert.exe`) that adds a classic Explorer "File Convert" submenu and converts video, audio, images, Office docs, PDF and markup files beside the source — lossless wherever possible, honestly labeled where not — with a full local log of every conversion and crash.

**Architecture:** One `FORMAT TABLE` (`src/formats.rs`) drives the registry menu, the router and the tests. Explorer calls `fileconvert convert --to <id> "<file>"`; a single-instance coordinator batches multi-select launches; the router runs one or two engine steps (vendored ffmpeg / ImageMagick / pandoc / Tectonic / mutool, Office via COM, Edge headless) into a partial file, verifies it, renames it into place, records it in the conversion history, and shows a toast. Panics and native crashes write crash reports.

**Tech Stack:** Rust stable, `x86_64-pc-windows-gnu` toolchain; crates `clap` (derive), `anyhow`, `thiserror`, `serde`/`serde_json`, `windows` (COM, Toolhelp, pipes, file locks, DbgHelp minidumps, WinRT toasts), `winreg`, `lopdf`, `jpeg-decoder`, `tempfile`, `rand`, `time` (RFC 3339 timestamps).

**Spec:** `docs/superpowers/specs/2026-12-09-file-converter-design.md` — executors read it alongside this plan. §5 (format matrix), §6 (behaviour) and §6a (logging) are normative.

## Global Constraints

- Toolchain pinned by `rust-toolchain.toml` → `channel = "stable"`, `targets = ["x86_64-pc-windows-gnu"]`; do **not** run `rustup default` (changes the user's global setting).
- Binary is `#![windows_subsystem = "windows"]` — no console window ever on menu clicks.
- Every external process is spawned with `CREATE_NO_WINDOW` (0x08000000).
- Engines resolved only from vendored `tools/` (located by walking up ≤3 parents of the exe dir for `tools/tools.lock.json`); never from PATH. Office located via COM ProgID, Edge via `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe`.
- Never modify the source file. Never overwrite an existing output: collisions → `name (1).ext`, `name (2).ext`.
- Outputs are written to `<stem>.partial-<8 hex>.<ext>` in the destination folder, verified, then renamed; partials are deleted on any failure.
- Menu labels must state fidelity truthfully (spec §5 legend L/R/Q/B).
- Lossy defaults (spec §10.7): MP3 320k CBR, AAC 256k, Opus 192k, Vorbis q8, WMA 192k, JPG/WebP/AVIF q95 (JPG 4:4:4), NVENC `-preset p7 -tune hq -rc vbr -cq 19`, x264 fallback `-crf 18 -preset slow`.
- GIF from video: fps ≤ 15, width ≤ 720, two-pass palette.
- Office: `Visible=false`, `DisplayAlerts` off, `AutomationSecurity=3`, open read-only, 120 s per-file timeout, kill only the PID we started.
- Concurrency: images/audio = logical cores; NVENC video = 2; each Office app = 1; pandoc/Tectonic = cores/2.
- **Logging root:** `%LOCALAPPDATA%\FileConvert\` (override with env `FILECONVERT_HOME` — tests always set it to a temp dir). Layout: `logs\YYYY-MM-DD.jsonl` (all events), `history.jsonl` (one line per finished job), `crashes\` (reports + minidumps). Local only, never uploaded. Retention: logs 30 days, newest 50 crash reports, `history.jsonl` rotated at 10 MB to `history-YYYYMMDD.jsonl`.
- Every log/history line is one complete JSON object written with a single `WriteFile` under `LockFileEx` (many processes append concurrently).
- **Registry and toast AUMID writes made from the Claude desktop app's own shells land in an app-private HKCU copy.** Real menu install/uninstall (Task 16 step "real install") must run in the user's own terminal. Automated registry tests use a test root key and may run anywhere.
- **Downloads (Task 4) need the user's explicit OK** at execution time: list file, source, size before fetching.
- Git: `git init` + local commits only after the user approves this plan; never push.

## Review Focus

1. **Filenames with `&`, `'`, `%`, `^`, spaces, unicode, and >260-char paths** reaching the exe through the registry `"%1"` command — expected: converts normally and is logged with the exact path. Tests in Task 16 (command quoting) and Task 17 (edge cases).
2. **Office already running with the user's own documents open** — expected: our hidden instance converts, the user's Word window and unsaved docs are untouched, only our PID is killed on timeout. Test in Task 10.
3. **Source on a read-only folder / network share unplugged mid-job** — expected: error toast with reason, history line with the error, no partial left behind, other files in the batch still finish. Test in Task 13.
4. **A 4 GB+ video selected together with 20 small images** — expected: images finish within seconds, not blocked behind the video. Test in Task 14.
5. **An engine crashing natively (ffmpeg access violation, Word RPC disconnect) or our own exe panicking mid-batch** — expected: crash report written with the job, command and stderr tail; the batch's other jobs still finish; user sees a toast pointing at the report. Tests in Task 5 and Task 13.

---

## File map

| Path | Responsibility |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml`, `.gitignore` | build config; ignores `target/ tools/* !tools/tools.lock.json tests/fixtures/` |
| `src/main.rs` | clap CLI: `convert`, `install`, `uninstall`, `doctor`, `list`, `history`, `logs` |
| `src/formats.rs` | FORMAT TABLE + lookups |
| `src/output.rs` | output naming, partial files, atomic commit, `ConvertError` |
| `src/tools.rs` | locate vendored tools, `doctor` checks |
| `src/logging/mod.rs` | home dir, event log writer, retention |
| `src/logging/history.rs` | `HistoryRecord`, append, query (`history` command) |
| `src/logging/crash.rs` | panic hook, unhandled-exception minidump, crash report files |
| `src/proc.rs` | hidden process spawn with timeout + stderr tail + spawn/exit events |
| `src/engines/mod.rs` | `StepKind` dispatch |
| `src/engines/ffprobe.rs`, `audio.rs`, `video.rs` | media |
| `src/engines/image.rs`, `imgpdf.rs` | images |
| `src/engines/com.rs`, `word.rs`, `excel.rs`, `powerpoint.rs` | Office |
| `src/engines/pandoc.rs`, `tectonic.rs`, `edge.rs`, `mutool.rs` | markup/PDF |
| `src/router.rs` | execute a route (≤2 steps), verify, fidelity, `JobResult`, history record |
| `src/coordinator.rs` | single-instance mutex + named pipe + per-engine queues |
| `src/notify.rs` | toasts (progress/final/crash) |
| `src/registry.rs` | menu install/uninstall under a configurable root |
| `scripts/tools.lock.json`, `scripts/setup_tools.ps1` | pinned + hashed engine downloads |
| `tests/common/mod.rs` | fixture generator, CLI runner (sets `FILECONVERT_HOME`), assertion helpers |
| `docs/manual_test.md` | Explorer checklist |

---

### Task 1: Scaffold, toolchain, CLI skeleton

**Files:** Create `rust-toolchain.toml`, `Cargo.toml`, `.gitignore`, `src/main.rs`; Test: unit tests in `src/main.rs`

**Interfaces:**
- Produces: `enum Cmd { Convert(ConvertArgs), Install, Uninstall, Doctor, List, History(HistoryArgs), Logs }`;
  `struct ConvertArgs { to: String, files: Vec<PathBuf>, direct: bool, no_toast: bool, report: Option<PathBuf>, console: bool }`;
  `struct HistoryArgs { failed: bool, last: Option<usize>, json: bool }`.
  (`--direct` = bypass coordinator; `--report` = write `Vec<JobResult>` JSON; `--console` = `AttachConsole(ATTACH_PARENT_PROCESS)` and print results.)
- Hidden test-only flags (`#[arg(hide = true)]` on `convert`): `--debug-panic`, `--debug-access-violation` (used by Task 5).

- [ ] **Step 1:** `git init` in `D:\File converter`; create `.gitignore` per file map.
- [ ] **Step 2: Failing test** `cli_parses_convert`: `Cli::try_parse_from(["fileconvert","convert","--to","mp4","--direct","a b.mkv"])` → `Cmd::Convert` with `to=="mp4"`, `direct`, `files==["a b.mkv"]`; `cli_parses_history`: `["fileconvert","history","--failed","--last","20"]` → `failed && last==Some(20)`.
- [ ] **Step 3: Run** `cargo test` → FAIL (first run installs the GNU toolchain via `rust-toolchain.toml`; confirm `rustc -vV` host `x86_64-pc-windows-gnu`).
- [ ] **Step 4: Implement** clap derive structs; subcommands stubbed.
- [ ] **Step 5: Run** `cargo test` → PASS; `cargo build --release` succeeds (proves GNU linker works; if not, stop and report — MSVC Build Tools fallback is the user's call).
- [ ] **Step 6: Commit** `chore: scaffold fileconvert CLI`.

### Task 2: FORMAT TABLE

**Files:** Create `src/formats.rs`; Modify `src/main.rs` (`list`); Test: unit tests in `src/formats.rs`

**Interfaces:**
- Produces:
  ```rust
  pub enum Family { Video, Audio, Image, WordDoc, Pdf, Markup, Sheet, Slides }
  pub enum Fidelity { Lossless, Remux, Lossy, BestEffort }      // Serialize
  pub enum OutKind { File, Folder }                              // Folder = pages/slides/multi-CSV
  pub struct Target { pub id: &'static str, pub label: &'static str, pub ext: &'static str,
                      pub fidelity: Fidelity, pub out: OutKind, pub group: u8 }
  pub struct Route  { pub family: Family, pub target: &'static Target, pub steps: &'static [StepKind] }
  pub enum StepKind { Audio, Video, VideoGif, ExtractAudio, Image, ImagePdf,
                      Word(WordOp), Excel(ExcelOp), Ppt(PptOp),
                      Pandoc, Tectonic, EdgePdf, MutoolText, MutoolPages }
  pub fn family_of(ext: &str) -> Option<Family>          // case-insensitive, no dot
  pub fn targets_for(ext: &str) -> Vec<&'static Route>   // menu order, excludes same-format
  pub fn route(src_ext: &str, target_id: &str) -> Option<&'static Route>
  pub fn all_source_exts() -> Vec<&'static str>
  pub fn all_pairs() -> Vec<(&'static str, &'static Route)>
  ```
  (`WordOp`, `ExcelOp`, `PptOp` declared here as plain enums; Tasks 10–11 implement them.)
- Target ids (exact): video `mp4 mkv mov m4v webm avi wmv gif` + extract-audio reusing audio ids `mp3 m4a-aac flac wav opus`;
  audio `mp3 m4a-aac m4a-alac flac wav aiff ogg opus wma`; image `png jpg webp avif tiff bmp gif ico pdf`;
  word `pdf docx doc rtf odt txt md tex html epub`; pdf `docx txt pages-png pages-jpg`;
  markup `pdf docx html md tex epub odt txt`; sheet `xlsx xls ods csv pdf`; slides `pdf pptx ppt odp slides-png slides-jpg`.
- Source extension sets and per-target fidelity: copy verbatim from spec §5.
- `group` 0 = lossless/remux block, 1 = lossy/best-effort block (menu separator between).
- Labels carry fidelity: `FLAC (lossless)`, `MP4 (copy when possible)`, `MP3 (320k)`, `DOCX (best-effort)`, `PNG pages (300 dpi)`.
- Chained routes: `doc|docm|dotx|rtf|odt → md|tex|html|epub` = `[Word(SaveDocx), Pandoc]`; `md|rst|epub → pdf` = `[Pandoc]` (Tectonic as `--pdf-engine`).

- [ ] **Step 1: Failing tests:** `no_duplicate_pairs`; `no_identity_routes` (no mp4→mp4, png→png …); `spot_checks` — `targets_for("MKV")` ids ⊇ `{mp4, webm, gif, mp3, flac}`, `route("pdf","docx").target.fidelity == BestEffort`, `route("mp3","flac").target.label == "FLAC (lossless)"`, `route("tex","pdf").steps == [Tectonic]`, `route("doc","md").steps.len() == 2`, `family_of("jfif") == Some(Image)`, `route("xlsx","csv").target.out == Folder`; `every_route_has_steps`.
- [ ] **Step 2: Run** `cargo test formats` → FAIL. **Step 3: Implement** as `static` arrays; `list` prints `ext → id (label)`. **Step 4: Run** → PASS. **Step 5: Commit** `feat: format table`.

### Task 3: Output naming, atomic commit, error type

**Files:** Create `src/output.rs`; Test: `tests/output.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct Pending { pub partial: PathBuf, pub final_path: PathBuf, kind: OutKind }
  pub fn plan_output(src: &Path, target: &Target) -> Result<Pending, ConvertError>
  impl Pending { pub fn commit(self) -> Result<PathBuf, ConvertError>; pub fn abort(self); }   // Drop = abort unless committed
  #[derive(thiserror::Error, Debug)]
  pub enum ConvertError { MissingTool(&'static str), Unsupported { src: String, target: String },
      Engine { tool: &'static str, code: Option<i32>, stderr_tail: String },
      EngineCrashed { tool: &'static str, code: u32, stderr_tail: String },   // NTSTATUS-range exit (>= 0xC0000000)
      Timeout { tool: &'static str, secs: u64 }, Io(#[from] std::io::Error), PasswordProtected,
      Verify(String), Com(String), NotWritable(PathBuf) }
  impl ConvertError { pub fn kind(&self) -> &'static str }   // stable snake_case name, used in logs/history
  ```
- Folder kind: final = `<dir>\<stem>_pages` / `_slides` / `_csv`; partial = `<stem>_pages.partial-XXXXXXXX\`.

- [ ] **Step 1: Failing tests:** `first_free_name` (`a.mp4` exists → `a (1).mp4`; both exist → `a (2).mp4`); `commit_renames_partial`; `drop_without_commit_deletes_partial`; `folder_collision`; `unicode_and_symbols` (`"Résumé & 'notes' 100%.docx"` → `"Résumé & 'notes' 100%.pdf"`); `readonly_dir_is_not_writable_error` (deny-write via `icacls` → `NotWritable`); `error_kind_names` (`Timeout{..}.kind()=="timeout"`, `EngineCrashed{..}.kind()=="engine_crashed"`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** Writability probe = create the partial. Commit uses `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`; on collision race retry next number. **Step 4: Run** → PASS. **Step 5: Commit** `feat: safe output naming and error type`.

### Task 4: Vendored tools, setup script, `doctor`

**Files:** Create `scripts/tools.lock.json`, `scripts/setup_tools.ps1`, `src/tools.rs`; Modify `src/main.rs`; Test `tests/tools.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct Tools { pub ffmpeg: PathBuf, pub ffprobe: PathBuf, pub magick: PathBuf, pub pandoc: PathBuf,
                     pub tectonic: PathBuf, pub mutool: PathBuf, pub edge: Option<PathBuf>,
                     pub versions: BTreeMap<&'static str, String> }   // from lock file; logged per job
  pub fn Tools::locate(exe_dir: &Path) -> Result<Tools, ConvertError>
  pub fn doctor(tools: &Tools) -> Vec<(&'static str, Result<String, String>)>
  ```
- Lock shape: `[{ "name": "ffmpeg", "version": "...", "url": "...", "sha256": "...", "exe": "ffmpeg/bin/ffmpeg.exe" }, ...]`.

- [ ] **Step 1:** Research current stable Windows x64 releases and fill `scripts/tools.lock.json`: ffmpeg GPL build with `h264_nvenc hevc_nvenc av1_nvenc libmp3lame libopus libvorbis libvpx` (BtbN or gyan.dev), pandoc zip, ImageMagick portable Q16-HDRI x64 (`magick -list format` must list HEIC and AVIF read), Tectonic Windows zip, MuPDF Windows zip. Record URL + publisher SHA-256.
- [ ] **Step 2: Ask the user** with the list (file, source host, size) before downloading. Wait for yes.
- [ ] **Step 3:** Write `setup_tools.ps1`: download to temp, SHA-256 must match (else delete + exit 1), expand into `tools\<name>\`, copy lock to `tools\tools.lock.json`; idempotent.
- [ ] **Step 4: Failing tests:** `locate_walks_up` (tools 3 levels up found; 4 levels → `MissingTool`); `doctor_all_ok` (all `Ok`; ffmpeg encoders include `h264_nvenc`, `libmp3lame`).
- [ ] **Step 5: Run** setup script, then `cargo test --test tools` → FAIL. **Step 6: Implement**; `doctor` prints table, exit 1 on any failure. **Step 7: Run** → PASS. **Step 8: Commit** `feat: vendored tools and doctor`.

### Task 5: Logging, conversion history, crash reports

**Files:** Create `src/logging/mod.rs`, `src/logging/history.rs`, `src/logging/crash.rs`; Modify `src/main.rs` (`history`, `logs`, init at startup); Test `tests/logging.rs`

**Interfaces:**
- Produces:
  ```rust
  pub fn home() -> PathBuf                         // FILECONVERT_HOME or %LOCALAPPDATA%\FileConvert
  pub fn init(role: Role /*Runner|Client|Cli*/) -> LogCtx   // creates dirs, sets process session id, runs retention (Runner only)
  pub struct LogCtx { pub session: String /*8 hex*/, pub pid: u32 }
  pub enum Level { Debug, Info, Warn, Error }
  pub fn event(level: Level, kind: &'static str, fields: serde_json::Value)   // one JSONL line into logs\YYYY-MM-DD.jsonl
  pub fn new_job_id() -> String                    // "<session>-<seq>"

  // history.rs
  #[derive(Serialize, Deserialize)]
  pub struct HistoryRecord { pub ts: String /*RFC3339 local*/, pub job_id: String, pub input: PathBuf, pub input_bytes: u64,
      pub target: String, pub output: Option<PathBuf>, pub output_bytes: Option<u64>, pub fidelity: Option<Fidelity>,
      pub notes: Vec<String>, pub error_kind: Option<String>, pub error: Option<String>, pub millis: u64,
      pub engines: Vec<String> /* "ffmpeg 7.1" */, pub crash_report: Option<PathBuf> }
  pub fn append(rec: &HistoryRecord) -> std::io::Result<()>
  pub fn query(failed_only: bool, last: Option<usize>) -> std::io::Result<Vec<HistoryRecord>>   // newest first, reads rotated files too

  // crash.rs
  pub fn install_hooks(ctx: &LogCtx)              // panic hook + SetUnhandledExceptionFilter
  pub fn set_current_job(job_id: Option<&str>, summary: Option<&str>)   // thread-local breadcrumb included in reports
  pub fn engine_crash_report(job_id: &str, tool: &str, args: &[OsString], code: u32, stderr_tail: &str) -> PathBuf
  ```
- Event kinds (exact strings, each line has `ts`, `level`, `kind`, `session`, `pid`, `version` + fields):
  `runner_start`, `runner_stop {jobs, millis}`, `client_handoff {jobs}`, `job_queued {job_id, input, target, queue}`,
  `job_start {job_id}`, `tool_spawn {job_id, tool, args, cwd}`, `tool_exit {job_id, tool, code, millis}`,
  `job_done {job_id, output, fidelity, millis, output_bytes}`, `job_failed {job_id, error_kind, error, stderr_tail}`,
  `office_start {app, pid}`, `office_kill {app, pid, reason}`, `crash {report}`, `retention {deleted}`.
- Crash report = `crashes\crash-YYYYMMDD-HHMMSS-<pid>.txt`: version, args, OS build, current job breadcrumb, panic message + location, `Backtrace::force_capture()`; native exception adds exception code/address and a `.dmp` via `MiniDumpWriteDump(MiniDumpNormal)` beside it. Engine crashes (`EngineCrashed`) produce `engine-crash-…txt` with command line + stderr tail. Each writes a `crash` event.
- `history` command prints `ts  status  target  millis  input → output` (or `--json` lines); `logs` opens `home()` in Explorer.
- Retention (Runner `init` only): delete `logs\*.jsonl` older than 30 days; keep newest 50 crash `.txt` (+ matching `.dmp`); rotate `history.jsonl` at 10 MB.

- [ ] **Step 1: Failing tests** (every test sets `FILECONVERT_HOME` to a temp dir):
  - `event_lines_are_valid_json` (3 events → 3 lines, each parses, has `ts kind session pid version`);
  - `concurrent_appends_do_not_interleave` (20 processes × 50 `event` calls via a test helper binary → 1000 lines, all parse);
  - `history_query_newest_first_and_failed_filter`;
  - `history_rotates_at_10mb` (seed 10 MB file → next append rotates; `query` still returns old + new);
  - `panic_writes_crash_report` (`fileconvert convert --to mp4 --direct --debug-panic x.mkv` → exit ≠ 0, one `crash-*.txt` containing `debug panic`, a backtrace line, and the args);
  - `access_violation_writes_minidump` (`--debug-access-violation` → `crash-*.txt` with code `0xC0000005` and a non-empty `.dmp`);
  - `retention_prunes_old_logs_and_excess_crashes` (seed 40-day-old log + 60 crash files → old log gone, 50 crash files remain).
- [ ] **Step 2: Run** `cargo test --test logging` → FAIL.
- [ ] **Step 3: Implement.** Writer: `OpenOptions::append`, `LockFileEx` exclusive on the handle, single `write_all` of `line + "\n"`, unlock. Panic hook writes report then calls the previous hook. Unhandled-exception filter must not allocate heavily: pre-open the crash dir and pre-format the header at `install_hooks` time.
- [ ] **Step 4: Run** → PASS; `cargo run -- history --console` prints "no conversions yet".
- [ ] **Step 5: Commit** `feat: logging, conversion history and crash reports`.

### Task 6: Hidden process runner

**Files:** Create `src/proc.rs`; Test: unit tests in same file

**Interfaces:**
- Consumes: `logging::event`, `logging::crash::engine_crash_report`.
- Produces: `pub fn run(job_id: &str, tool: &'static str, exe: &Path, args: &[OsString], cwd: Option<&Path>, timeout: Duration) -> Result<Output, ConvertError>`; `Output { stdout: Vec<u8>, stderr_tail: String /* last 4 KB */ }`. Logs `tool_spawn`/`tool_exit`. Exit code ≥ `0xC0000000` → `EngineCrashed` + engine crash report; other non-zero → `Engine`. Args as a vector, never a shell string.

- [ ] **Step 1: Failing tests:** `timeout_kills_child` (`ping -n 30 127.0.0.1`, 1 s → `Timeout` in < 3 s, no `PING.EXE` left); `nonzero_exit_is_engine_error` (`cmd /c exit 3` → `code == Some(3)`); `ntstatus_exit_is_engine_crash_with_report` (`cmd /c exit -1073741819` → `EngineCrashed{code:0xC0000005}`, report file exists); `args_with_quotes_and_ampersand_pass_verbatim`; `spawn_and_exit_logged` (log has `tool_spawn` + `tool_exit` with same `job_id`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** (`creation_flags(CREATE_NO_WINDOW)`, reader threads, deadline loop, kill). **Step 4: Run** → PASS. **Step 5: Commit** `feat: hidden process runner with crash detection`.

### Task 7: Probe + audio engine (+ media fixtures)

**Files:** Create `src/engines/mod.rs`, `src/engines/ffprobe.rs`, `src/engines/audio.rs`, `tests/common/mod.rs`; Test `tests/audio.rs`

**Interfaces:**
- Consumes: `proc::run`, `Tools`.
- Produces:
  ```rust
  pub struct Probe { pub streams: Vec<StreamInfo>, pub duration: f64, pub format_name: String }
  pub struct StreamInfo { pub index: u32, pub kind: StreamKind /*Video|Audio|Subtitle|Attachment|Data*/, pub codec: String,
                          pub sample_fmt: Option<String>, pub bits_per_raw_sample: Option<u32>, pub attached_pic: bool }
  pub fn probe(tools: &Tools, job_id: &str, path: &Path) -> Result<Probe, ConvertError>
  pub struct StepCtx<'a> { pub job_id: &'a str, pub tools: &'a Tools, pub input: &'a Path, pub output: &'a Path,
                           pub target: &'static Target, pub notes: &'a mut Vec<String>, pub engines: &'a mut Vec<String> }
  pub fn run_step(kind: &StepKind, ctx: &mut StepCtx) -> Result<Fidelity /*actual*/, ConvertError>   // engines/mod.rs
  pub fn audio::convert(ctx: &mut StepCtx, probe: &Probe) -> Result<Fidelity, ConvertError>
  ```
  Each engine pushes `"<tool> <version>"` into `ctx.engines` (feeds `HistoryRecord.engines`).
- tests/common: `fixtures_dir()` (`tests/fixtures`, generated once under a lock), `fixture(name)`, `run_cli(args) -> (Vec<JobResult>, PathBuf /*home*/)` (spawns built exe with `--direct --no-toast --report <tmp>` and a fresh `FILECONVERT_HOME`), `pcm_md5(path)`, `ssim(a, b)`, `duration(path)`.
- Audio rules: mp3 `libmp3lame -b:a 320k -id3v2_version 3`; m4a-aac `aac -b:a 256k`; m4a-alac `alac`; flac `flac`; wav/aiff PCM from source: `s16→pcm_s16le/be`, `s32 + bits_per_raw_sample 24 → pcm_s24le/be`, `s32 → pcm_s32le/be`, float or lossy source → `pcm_s16le/be`; ogg `libvorbis -q:a 8`; opus `libopus -b:a 192k`; wma `wmav2 -b:a 192k`. Always `-map 0:a -map_metadata 0`; cover art `-map 0:v? -c:v copy -disposition:v attached_pic` for mp3/m4a/flac. Same codec → `-c:a copy` → `Remux`. Lossy source → lossless target: note `"source is lossy; output can't exceed its quality"`.
- Audio fixtures: 3 s stereo 48 kHz sine in every audio source ext (wav s16 + 24-bit, flac 24-bit, aiff, ape, wv, mp3 with title + cover, m4a aac, m4a alac, aac adts, ogg, oga, opus, wma).

- [ ] **Step 1: Failing tests:** `flac_from_wav24_is_bit_exact`; `wav_from_flac24_stays_24bit`; `aac_to_m4a_is_remux` (streamhash equal); `mp3_tags_and_cover_survive_to_flac`; `mp3_to_flac_has_lossy_note`; `opus_bitrate_192k` (±10%); `history_has_engine_version` (history line `engines` contains `ffmpeg`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: audio engine`.

### Task 8: Video engine

**Files:** Create `src/engines/video.rs`; Test `tests/video.rs`; extend `tests/common` fixtures

**Interfaces:**
- Produces:
  ```rust
  pub enum StreamAction { Copy, Encode(Vec<String>), Drop(&'static str /*reason → note*/) }
  pub fn plan_streams(probe: &Probe, target_id: &str, nvenc: bool) -> Vec<(u32, StreamAction)>   // pure
  pub fn nvenc_available(tools: &Tools) -> bool    // OnceLock; result logged once as event `nvenc {available}`
  pub fn video::convert(ctx, probe) -> Result<Fidelity, ConvertError>     // Remux if all Copy, else Lossy
  pub fn video::gif(ctx, probe) -> Result<Fidelity, ConvertError>
  pub fn video::extract_audio(ctx, probe) -> Result<Fidelity, ConvertError>
  ```
- Container copy support:
  - mp4/m4v/mov: video `h264 hevc av1 vp9 mpeg4 mjpeg` (+ `prores` mov); audio `aac mp3 alac ac3 eac3 opus flac` (+ `pcm_*` mov); text subs → `mov_text`; image subs → Drop.
  - mkv: copy everything.
  - webm: video `vp8 vp9 av1`; audio `opus vorbis`; text subs → `webvtt`; image subs → Drop.
  - avi: video `h264 mpeg4 mjpeg`; audio `mp3 ac3 pcm_s16le`; subs Drop.
  - wmv: always `wmv2 -q:v 2` + `wmav2 -b:a 192k`.
- Encodes: mp4/m4v/mov/avi video → `h264_nvenc` (else `libx264 -crf 18 -preset slow`); audio → `aac -b:a 256k` (avi: `libmp3lame -b:a 320k`); webm → `av1_nvenc` (else `libsvtav1 -crf 30` if present, else `libvpx-vp9 -crf 31 -b:v 0`) + `libopus -b:a 192k`. Always `-map 0 -map_metadata 0 -map_chapters 0`; mp4/mov/m4v add `-movflags +faststart`.
- `nvenc_available`: `ffmpeg -f lavfi -i color=s=256x256:d=0.1 -c:v h264_nvenc -f null -` exits 0.
- GIF filter: `fps='min(15,source_fps)',scale='min(720,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a`.
- Fixtures: 2 s `testsrc2` 640×360 30 fps + sine in every video source ext; `multi.mkv` (h264 + 2 audio + ASS + chapter), `vp8.webm`, `pgs.mkv`, `rotated.mp4` (90°), `pcm.mov`.

- [ ] **Step 1: Failing unit tests:** `h264_aac_to_mp4_all_copy`; `vp8_to_mp4_encodes_video_only`; `ass_to_mp4_becomes_mov_text`; `pgs_to_mp4_dropped_with_reason`; `h264_to_webm_encodes_av1_and_opus` (nvenc true/false); `pcm_mov_to_mp4_encodes_audio_aac`.
- [ ] **Step 2: Failing integration tests:** `mkv_to_mp4_remux_is_packet_identical` (`Remux`; both audio tracks + chapter); `rotated_mp4_to_mkv_keeps_rotation`; `mp4_to_webm_ssim_ge_098` (same res/fps, duration ±50 ms); `mp4_to_gif_caps`; `mkv_extract_flac_bit_exact_vs_source_audio`; `dropped_stream_note_in_history`.
- [ ] **Step 3: Run** → FAIL. **Step 4: Implement.** **Step 5: Run** → PASS. **Step 6: Commit** `feat: video engine with remux-first planning`.

### Task 9: Image engine + lossless image→PDF

**Files:** Create `src/engines/image.rs`, `src/engines/imgpdf.rs`; Test `tests/image.rs`

**Interfaces:**
- Produces: `image::convert(ctx) -> Result<Fidelity, ConvertError>`; `imgpdf::jpeg_to_pdf(jpeg: &Path, out: &Path) -> Result<(), ConvertError>` (raw bytes as `DCTDecode` XObject; page size from JFIF density, default 96 dpi; colour space by component count 1/3/4 → Gray/RGB/CMYK, Adobe CMYK gets `Decode [1 0 1 0 1 0 1 0]`).
- Rules: lossless sources `png bmp tif tiff gif ico svg`; lossy `jpg jpeg jfif webp heic heif avif`.
  - png/tiff/bmp → `Lossless` (svg: `-density 300 -background none`).
  - webp/avif: lossless source → lossless mode (verify vendored IM produces pixel-exact AVIF; if not, change route fidelity in Task 2 to Lossy and record in `docs/decisions.md`); lossy source → `-quality 95`.
  - jpg: `-quality 95 -sampling-factor 4:4:4`; alpha → `-background white -alpha remove -alpha off`.
  - gif keeps frames; ico `-define icon:auto-resize=256,48,32,16`.
  - Multi-frame → single-frame target (png/jpg/bmp/ico/avif): `input[0]` + note `"only first frame/page kept"`.
  - bmp/gif/ico get `-auto-orient`; others keep EXIF/ICC (never `-strip`).
  - pdf: JPEG → `jpeg_to_pdf`; else `magick in -compress Zip out.pdf`.
- Fixtures: `alpha.png`, `photo.jpg` (EXIF orientation 6 + ICC), `cmyk.jpg`, `anim.gif` (5 frames), `multi.tiff` (3 pages), `photo.heic`, `photo.avif`, `lossless.webp`, `icon.ico`, `logo.svg`, `scan.bmp`.

- [ ] **Step 1: Failing tests:** `png_to_tiff_pixel_exact` (AE = 0); `png_to_webp_lossless_pixel_exact`; `jpg_to_webp_ssim_ge_098`; `alpha_png_to_jpg_flattens_white`; `jpg_to_pdf_embeds_original_bytes`; `exif_orientation_preserved_to_png` / `baked_for_bmp`; `anim_gif_to_webp_keeps_5_frames`; `multi_tiff_to_png_notes_first_frame`; `heic_to_png_decodes`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: image engine and lossless image-to-pdf`.

### Task 10: COM helper, Office guard, Word engine

**Files:** Create `src/engines/com.rs`, `src/engines/word.rs`; Test `tests/word.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct Disp(IDispatch);
  impl Disp { pub fn get(&self, name: &str) -> Result<Variant, ConvertError>;
              pub fn put(&self, name: &str, v: Variant) -> Result<(), ConvertError>;
              pub fn call(&self, name: &str, args: &[Variant]) -> Result<Variant, ConvertError>; }
  pub enum Variant { Empty, Bool(bool), I32(i32), Str(String), Disp(Disp), Missing }
  pub struct OfficeApp { pub app: Disp, pub pid: u32, exe: &'static str }   // Drop: Quit(), kill pid after 5 s; logs office_kill
  pub fn OfficeApp::start(prog_id: &str, exe: &'static str) -> Result<OfficeApp, ConvertError>   // logs office_start
  pub enum WordOp { SavePdf, SaveDocx, SaveDoc, SaveRtf, SaveOdt, SaveTxt, PdfToDocx }
  pub fn word::convert(app: &OfficeApp, job_id: &str, op: WordOp, input: &Path, output: &Path, timeout: Duration) -> Result<Fidelity, ConvertError>
  ```
- PID capture: snapshot `exe` PIDs (Toolhelp32) before `CoCreateInstance(CLSCTX_LOCAL_SERVER)`, diff after; 0 or >1 new → `Com("cannot identify our Office process")`, kill nothing.
- Timeout: work on a worker STA thread; on deadline kill our PID → `Timeout`. COM `RPC_E_DISCONNECTED` / `RPC_S_SERVER_UNAVAILABLE` → `EngineCrashed` + engine crash report.
- Word: SaveAs2 `FileFormat` docx 16, doc 0, rtf 6, odt 23, txt 7 + `Encoding` 65001; PDF via `ExportAsFixedFormat(OutputFileName, 17)`. `Documents.Open(FileName, ConfirmConversions=false, ReadOnly=true, AddToRecentFiles=false, PasswordDocument="\u{1}")` — wrong dummy password fails protected files fast → `PasswordProtected`.
- PdfToDocx: open PDF (reflow) then SaveAs2 16. If a reflow dialog appears despite `DisplayAlerts=0`, set `HKCU\Software\Microsoft\Office\16.0\Word\Options\DisableConvertPdfWarning=1` for the call only and restore the previous value; record in `docs/decisions.md`.
- Fixtures via COM: `report.docx` (3 pages: heading, table, PNG, header/footer, marker `FC-MARKER-ALPHA`), also as `.doc .docm .dotx .rtf .odt`; `notes.txt`; `locked.docx` (password `x`); `sample.pdf`.

- [ ] **Step 1: Failing tests:** `docx_to_pdf_page_count_matches_word` (3); `docx_to_odt_and_back_keeps_marker`; `txt_output_is_utf8_with_marker`; `pdf_to_docx_best_effort_contains_marker`; `password_docx_fails_fast` (< 15 s, `PasswordProtected`, history `error_kind == "password_protected"`, no WINWORD.EXE of ours left); `user_word_instance_untouched` (visible user Word with unsaved doc stays alive, doc count unchanged; ours gone; log has `office_start` + `office_kill`/quit for our PID only).
- [ ] **Step 2: Run** `cargo test --test word -- --test-threads=1` → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: COM helper and Word engine`.

### Task 11: Excel and PowerPoint engines

**Files:** Create `src/engines/excel.rs`, `src/engines/powerpoint.rs`; Test `tests/office_other.rs`

**Interfaces:**
- Consumes: `OfficeApp`, `Disp` (Task 10).
- Produces: `pub enum ExcelOp { Xlsx, Xls, Ods, CsvPerSheet, Pdf }`, `excel::convert(app, job_id, op, input, output, timeout)`; `pub enum PptOp { Pptx, Ppt, Odp, Pdf, SlidesPng, SlidesJpg }`, `powerpoint::convert(app, job_id, op, input, output, timeout)`.
- Excel: `Workbooks.Open(path, UpdateLinks=0, ReadOnly=true)`; SaveAs xlsx 51, xls 56, ods 60; CSV per sheet: `ws.Copy()` → new workbook → SaveAs `<folder>\<stem> - <sheet>.csv` FileFormat 62 → close; PDF `ExportAsFixedFormat(0, path)`.
- PowerPoint: `Presentations.Open(path, ReadOnly=-1, Untitled=0, WithWindow=0)`; SaveAs pptx 24, ppt 1, odp 35, pdf 32; slides: `Slides(i).Export(<folder>\slide-%03d.png, "PNG", 1920, round(1920*SlideHeight/SlideWidth))`.
- Fixtures: `book.xlsx` (sheets `Data`, `Summary`; `Summary!A1 = SUM(Data!A1:A10)`; cell `naïve, "quoted"`) also as `.xls .xlsm .ods`, `book.csv`; `deck.pptx` (4 slides, notes, image) also as `.ppt .pptm .odp`.

- [ ] **Step 1: Failing tests:** `xlsx_to_csv_one_file_per_sheet`; `xlsx_to_ods_keeps_formula`; `xlsx_to_pdf_pages_ge_2`; `pptx_to_pdf_4_pages`; `pptx_slides_png_4_files_1920_wide`; `pptx_to_odp_reopens_with_4_slides`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: Excel and PowerPoint engines`.

### Task 12: pandoc, Tectonic, Edge, mutool engines

**Files:** Create `src/engines/{pandoc,tectonic,edge,mutool}.rs`; Test `tests/markup.rs`

**Interfaces:**
- Produces: `pandoc::convert(ctx)`, `tectonic::compile(ctx)`, `edge::print_pdf(ctx)`, `mutool::text(ctx)`, `mutool::pages(ctx, fmt: &str /*"png"|"jpg"*/)` → `Result<Fidelity, ConvertError>`; `mutool::page_count(tools, job_id, pdf) -> Result<u32, ConvertError>`.
- pandoc: `pandoc <in> -o <out> --standalone`; md/html outputs `--extract-media=<stem>_media` (beside output, collision rule); pdf `--pdf-engine=<tectonic>`; cwd = source dir; timeout 120 s.
- Tectonic: `tectonic --outdir <tmp> <file.tex>`, cwd = source dir, move PDF to `ctx.output`; timeout 300 s; bundle-download failure → `Engine` with stderr tail.
- Edge: `msedge --headless=new --disable-gpu --no-pdf-header-footer --user-data-dir=<tmp> --print-to-pdf=<out> <file:/// percent-encoded>`; timeout 60 s.
- mutool: text `mutool draw -F txt -o <out> <in>`; pages `mutool draw -r 300 -o <folder>\page-%03d.<fmt> <in>`; count from `mutool info` `Pages: N`.
- Fixtures: `doc.md` (heading, table, image, marker), `doc.tex` (amsmath, `img/fig.png` relative, marker), `page.html` (CSS-coloured box + marker), `book.epub`, `doc.rst`.

- [ ] **Step 1: Failing tests:** `tex_to_pdf_contains_marker`; `tex_relative_include_resolves`; `md_to_docx_has_table_and_marker`; `docx_to_md_extracts_media_folder`; `html_to_pdf_keeps_css_colour` (pixel in box ±5); `pdf_pages_png_count_equals_page_count`; `edge_uses_temp_profile`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: markup and pdf engines`.

### Task 13: Router + direct `convert`

**Files:** Create `src/router.rs`; Modify `src/main.rs`, `src/engines/mod.rs`; Test `tests/router.rs`

**Interfaces:**
- Consumes: `formats::route`, `output::{plan_output, Pending}`, `engines::run_step`, Office engines, `logging::{event, new_job_id, history::append, crash::set_current_job}`.
- Produces:
  ```rust
  #[derive(Serialize, Deserialize)] pub struct JobResult { pub job_id: String, pub input: PathBuf, pub target: String,
      pub output: Option<PathBuf>, pub fidelity: Option<Fidelity>, pub notes: Vec<String>,
      pub error_kind: Option<String>, pub error: Option<String>, pub crash_report: Option<PathBuf>, pub millis: u64 }
  pub struct Job { pub job_id: String, pub input: PathBuf, pub target_id: String }
  pub fn execute(job: &Job, tools: &Tools, office: &mut OfficePool) -> JobResult   // never panics outward: catch_unwind → error_kind "panic" + crash report
  pub struct OfficePool { /* lazily started OfficeApp per prog id, reused within a batch, dropped at batch end */ }
  ```
- Flow: `job_start` → route lookup (`Unsupported`) → `plan_output` → step 1 into `%TEMP%\FileConvert\<rand>\` if a step 2 follows, else into `pending.partial` → step 2 → verify → `commit` → `job_done` / `job_failed` → `history::append` (always, success or failure).
- Verify: exists, size > 0 (Folder: ≥1 file); media re-`probe` OK and duration within 0.5 s of source.
- Fidelity reported = weakest of route fidelity and every step's actual.
- `convert` exit code 0 if all ok, 2 if any failed.

- [ ] **Step 1: Failing tests:** `doc_to_md_chain_works_and_cleans_temp`; `unknown_pair_is_unsupported`; `zero_byte_mp4_fails_cleanly` (< 10 s, no partial); `mkv_named_mp4_still_converts`; `readonly_dir_reports_not_writable`; `batch_continues_after_one_failure` (3 inputs, middle corrupt → 2 outputs + 1 error, exit 2); `every_job_writes_one_history_line` (success + failure each have one line with matching `job_id`, `input_bytes`, `millis`); `failed_job_logs_stderr_tail`; `panicking_step_is_contained` (debug panic inside one job → that job `error_kind=="panic"` with `crash_report`, other jobs succeed); `source_file_unchanged` (SHA-256 before == after in every test above).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: router with history recording`.

### Task 14: Single-instance coordinator and per-engine queues

**Files:** Create `src/coordinator.rs`; Modify `src/main.rs`; Test `tests/coordinator.rs`

**Interfaces:**
- Produces: `pub fn submit_or_run(jobs: Vec<Job>, opts: RunOpts) -> i32`; `pub struct RunOpts { pub toast: bool, pub report: Option<PathBuf> }`.
- Mutex `Local\FileConvert.Runner`; pipe `\\.\pipe\FileConvert.<session id>`. Mutex owned → connect (retry 50 × 20 ms), send one JSON line per job, log `client_handoff`, exit 0. Else become runner (`logging::init(Runner)` → `runner_start`), serve pipe, exit after queues empty **and** 2 s idle (`runner_stop`).
- Queues: `cpu` (Audio, Image, ImagePdf, Mutool*; cores), `nvenc` (Video, VideoGif, ExtractAudio; 2), `word`/`excel`/`ppt` (1 each, own `OfficePool`), `doc` (Pandoc, Tectonic, EdgePdf; cores/2). Queue = queue of a route's first step; logged in `job_queued`.
- A panic in a worker thread is caught per job (Task 13); the runner itself keeps serving.

- [ ] **Step 1: Failing tests:** `thirty_processes_one_runner` (30 processes within 200 ms → 30 outputs, no duplicates, one survivor after 3 s, 30 history lines, 1 `runner_start`, 29 `client_handoff`); `small_images_not_blocked_by_big_video`; `runner_exits_after_idle` (< 4 s).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: coordinator with per-engine queues`.

### Task 15: Toasts

**Files:** Create `src/notify.rs`; Modify `src/coordinator.rs`; Test unit tests + `tests/notify.rs`

**Interfaces:**
- Produces: `notify::progress(batch_id, done, total, current: &str)`, `notify::finished(results: &[JobResult])`, `notify::build_final_xml(results) -> String` (pure); AUMID `FileConvert.App`.
- All ok → `Converted N file(s)`, body `<first output name> · 2.1 s`, button `Open folder` (protocol `file:///<dir>`). Any failure → `N of M failed`, first error, buttons `Open log` (`logs\<today>.jsonl`) and, if a crash report exists, `Open crash report`. Notes appended as one line.
- Progress toast only if batch still running after 1 s; ≤ 4 updates/s via `NotificationData` (same tag/group).
- AUMID key written by `install` (Task 16); if missing, toast calls fail silently and an `Warn` event `toast_unavailable` is logged.

- [ ] **Step 1: Failing tests:** `final_xml_success` (`Converted 3 file(s)`, percent-encoded `file:///` URL); `final_xml_failure_has_log_and_crash_buttons`; `xml_escapes_filenames` (`<a&b>.png`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat: toasts`.

### Task 16: Registry menu install/uninstall

**Files:** Create `src/registry.rs`, `assets/icon.png`; Modify `src/main.rs`; Test `tests/registry.rs`

**Interfaces:**
- Produces: `pub fn install(root: &RegKey, exe: &Path) -> Result<usize, ConvertError>`; `pub fn uninstall(root: &RegKey) -> Result<(), ConvertError>`; `pub fn command_line(exe: &Path, target_id: &str) -> String` (pure).
- Per ext: `SystemFileAssociations\.<ext>\shell\FileConvert` { `MUIVerb="File Convert"`, `SubCommands=""`, `Icon="<exe>,0"` } → `shell\<NN>_<id>` { `MUIVerb=<label>`, `CommandFlags=0x20` on first group-1 entry } → `command` = `"<exe>" convert --to <id> "%1"`. `HKCU\Software\FileConvert\InstalledExts` (REG_MULTI_SZ) for stale cleanup. Also writes AUMID key `HKCU\Software\Classes\AppUserModelId\FileConvert.App` (`DisplayName=File Convert`, `IconUri=<exe dir>\icon.png`). Both logged (`install {exts}`, `uninstall`).
- Multi-select: verify empirically whether Explorer launches one process per file and whether >15 files hides the verb; if so add `MultiSelectModel="Player"` per subverb and re-verify; record in `docs/decisions.md`.

- [ ] **Step 1: Failing tests (root `HKCU\Software\FileConvertTest\Classes`):** `install_creates_menu_for_every_source_ext`; `uninstall_removes_everything`; `uninstall_removes_stale_ext`; `command_line_quotes` (`C:\A & B\fileconvert.exe` → `"C:\A & B\fileconvert.exe" convert --to mp4 "%1"`); `percent_in_path_survives_round_trip` (`D:\x\100% 'a'&^b.mkv` through `CommandLineToArgvW` → `Cli::try_parse_from` intact).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** with `winreg`. **Step 4: Run** → PASS.
- [ ] **Step 5: Real install** — `cargo build --release`, then in the **user's own terminal**: `target\release\fileconvert.exe install`. Shift+right-click a `.mkv` → submenu shows MP4 first, separator, lossy entries. Convert once; `fileconvert history --console` shows it.
- [ ] **Step 6: Commit** `feat: registry menu install and uninstall`.

### Task 17: Full matrix, edge cases, benchmarks

**Files:** Create `tests/matrix_media.rs`, `tests/matrix_images.rs`, `tests/matrix_office.rs`, `tests/matrix_markup.rs`, `tests/edge_cases.rs`, `tests/bench.rs`

**Interfaces:**
- Consumes: `formats::all_pairs()`, `tests/common`, `run_cli`, `history::query`.
- Each matrix test iterates every pair of its families, collects failures, fails once at the end listing all failing pairs. Every pair must also produce exactly one history line with matching `target` and `fidelity`.
- Assertions by fidelity:
  - `Remux`: per-stream `streamhash` equal for copied streams.
  - `Lossless` audio from lossless source: `pcm_md5` equal. Lossless image: `AE == 0` (svg/ico sources: decodes, ≥ 16 px).
  - `Lossy` video: SSIM ≥ 0.98 (gif ≥ 0.90), same resolution (gif ≤ 720 wide), duration ±50 ms. Lossy audio: same sample rate & channels (opus 48 kHz), duration ±50 ms. Lossy image: SSIM ≥ 0.98 (gif/ico ≥ 0.90).
  - Office/markup → pdf: pages > 0, marker present; Word-family → pdf: 3 pages.
  - `BestEffort`: reopens + marker present.
  - Media title tag preserved where the target container supports tags.

- [ ] **Step 1:** Write the four matrix tests. **Step 2: Run** `cargo test --release --test matrix_media` (etc.; Office `-- --test-threads=1`). Fix failures in the owning engine, each fix with its own focused test there. **Step 3:** All PASS.
- [ ] **Step 4: Edge cases** (`edge_cases.rs`): `long_path_over_260`; `unicode_symbol_names_all_families` (`Ünï 'q' & 100% ^.<ext>`; history `input` equals exact path); `office_file_already_open_in_user_word`.
- [ ] **Step 5: Benchmarks** (`#[ignore]`; `cargo test --release --test bench -- --ignored --nocapture`): 1 GB mkv→mp4 remux (assert < 10 s), 60 s 1080p h264→webm, 100 jpg→png via coordinator. Print timings.
- [ ] **Step 6: Commit** `test: full conversion matrix, edge cases, benchmarks`.

### Task 18: Docs, manual checklist, handover

**Files:** Create `docs/manual_test.md`; project docs via the `project-docs` skill (`README.md`, `start_project.md`, `start_project.bat`, `docs/architecture.md`, `docs/stack_and_tooling.md`, `docs/decisions.md`)

- [ ] **Step 1:** Invoke `project-docs`; start = `scripts\setup_tools.ps1` → `cargo build --release` → `target\release\fileconvert.exe install`. Document where logs/history/crash reports live and how to read them (`fileconvert history`, `fileconvert logs`). `decisions.md` records spec §10 calls + outcomes from Task 9 (AVIF), Task 10 (PDF reflow key), Task 16 (multi-select).
- [ ] **Step 2:** `docs/manual_test.md`: per family, right-click a fixture → each target → expected toast + output + history line; multi-select 30 files; Shift+right-click on Win 11; toast buttons (Open folder / Open log / Open crash report); uninstall removes the menu.
- [ ] **Step 3:** Run the checklist with the user in Explorer; record results.
- [ ] **Step 4:** Full suite `cargo test --release` (Office single-threaded) → PASS; `fileconvert doctor` green.
- [ ] **Step 5: Commit** `docs: project docs and manual test checklist`.
