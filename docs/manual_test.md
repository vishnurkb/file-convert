# Manual Explorer checklist

What automation cannot press: the real right-click, the submenu, toasts and their buttons.
Everything else (546 conversion pairs, edge cases, registry keys) is covered by `cargo test`.

Fill in the **Result** column (`pass`, `FAIL: what happened`, or `not run`) and the run line.

**Run:** date ____ · Windows build ____ · commit ____ · tester ____

## Setup

```powershell
cd "D:\File converter"
target\release\fileconvert.exe install
mkdir $env:USERPROFILE\Desktop\fc-manual
copy tests\fixtures\clip.mp4, tests\fixtures\tone24.flac, tests\fixtures\plasma.png, tests\fixtures\report.docx, tests\fixtures\sample.pdf, tests\fixtures\doc.md, tests\fixtures\book.xlsx, tests\fixtures\deck.pptx $env:USERPROFILE\Desktop\fc-manual\
```

`tests\fixtures\` is created by the first `cargo test` run. Close PowerPoint before the slides rows.

For every conversion row, **pass** means all of:

1. a progress toast appears if the job takes over 1 s, then a final toast
   "Converted 1 file(s)" with the output name and time;
2. the output appears beside the source (`name.ext`, or `name (1).ext` on a repeat), and no
   `*.partial-*` file remains;
3. `target\release\fileconvert.exe history --last 1` shows `ok` for that input and target.

## 1. Menu appears

| # | Action | Expect | Result |
|---|---|---|---|
| 1.1 | Right-click `clip.mp4` -> **Show more options** | **File Convert** entry with icon | |
| 1.2 | Shift+right-click `clip.mp4` (Windows 11) | classic menu opens directly, **File Convert** present | |
| 1.3 | Hover **File Convert** on `clip.mp4` | MP4-family remux targets first, a divider, then re-encode targets; labels state fidelity (e.g. `FLAC (lossless)`, `MP3 (320k)`) | |
| 1.4 | Right-click a `.zip` or `.exe` | no **File Convert** entry | |

## 2. Every target, one source per family

Click each target in turn on the file named. One row per family; note any target that fails.

| # | Source | Targets to click | Result |
|---|---|---|---|
| 2.1 | `clip.mp4` | mkv, mov, m4v, webm, flac, wav, m4a-aac, avi, wmv, gif, mp3, opus | |
| 2.2 | `tone24.flac` | wav, aiff, m4a-alac, mp3, m4a-aac, ogg, opus, wma | |
| 2.3 | `plasma.png` | tiff, bmp, webp, avif, pdf, jpg, gif, ico | |
| 2.4 | `report.docx` | pdf, doc, rtf, odt, txt, md, tex, html, epub | |
| 2.5 | `sample.pdf` | pages-png (folder `sample_pages`), docx, txt, pages-jpg | |
| 2.6 | `doc.md` | pdf, docx, html, tex, epub, odt, txt | |
| 2.7 | `book.xlsx` | pdf, xls, ods, csv (folder `book_csv`, one file per sheet) | |
| 2.8 | `deck.pptx` | pdf, slides-png (folder `deck_slides`), ppt, odp, slides-jpg | |
| 2.9 | a real `.ape` file of your own (no test fixture exists: ffmpeg cannot encode APE) | flac | |
| 2.10 | `deck.pptx` -> pdf **with PowerPoint open** | failure toast "PowerPoint is already open; close it and try again"; your PowerPoint untouched | |

## 3. Multi-select

| # | Action | Expect | Result |
|---|---|---|---|
| 3.1 | Make 30 copies of `plasma.png` (select it, Ctrl+C, Ctrl+V repeatedly), select all 30, right-click -> **Show more options** | **File Convert** shown even though more than 15 files are selected | |
| 3.2 | On that selection pick **JPG** | one final toast "Converted 30 file(s)", 30 `.jpg` outputs, no duplicates; `history --last 30` shows 30 `ok` | |
| 3.3 | Select one `clip.mp4` and one `plasma.png` together, right-click | record what Explorer shows (verbs are registered per extension; behaviour on mixed types is not verified) | |

Rows 3.1-3.2 test the one decision automation could not check: `MultiSelectModel=Player`
(see `docs/decisions.md`). If 3.1 fails, the menu is hidden above 15 files.

## 4. Toast buttons

| # | Action | Expect | Result |
|---|---|---|---|
| 4.1 | On any success toast, click **Open folder** | Explorer opens the output's folder | |
| 4.2 | Convert a 0-byte file: `New-Item $env:USERPROFILE\Desktop\fc-manual\empty.mp4`, then right-click -> mkv | failure toast "1 of 1 failed", "empty.mp4: the output failed verification: the input file is empty (0 bytes)" | |
| 4.3 | On that failure toast, click **Open log** | today's `logs\YYYY-MM-DD.jsonl` opens | |
| 4.4 | Run `target\release\fileconvert.exe convert --to mkv --direct "%USERPROFILE%\Desktop\fc-manual\clip.mp4" --debug-panic` | failure toast with **Open crash report**; clicking it opens a `crash-*.txt` in `%LOCALAPPDATA%\FileConvert\crashes` | |

## 5. Uninstall

| # | Action | Expect | Result |
|---|---|---|---|
| 5.1 | `target\release\fileconvert.exe uninstall` | `File Convert menu removed.` | |
| 5.2 | Right-click `clip.mp4` -> **Show more options** | no **File Convert** entry | |
| 5.3 | `target\release\fileconvert.exe install` | menu back (needed for everyday use) | |

Clean up: delete `%USERPROFILE%\Desktop\fc-manual` when done.
