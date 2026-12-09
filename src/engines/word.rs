//! Word via COM. Always works on a private copy of the input in a temp
//! folder: a document the user has open (its `~$` owner file) would
//! otherwise raise an invisible "file in use" prompt and hang the call.

use super::com::{ComError, OfficeApp, Variant, Watchdog, WorkDir};
use crate::formats::{Fidelity, WordOp};
use crate::ConvertError;
use std::path::Path;
use std::time::Duration;

const WORD_PASSWORD_ERR: u32 = 0x800A_1520; // 5408 "The password is incorrect"

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Sets `HKCU\Software\Microsoft\Office\<ver>\Word\Options\DisableConvertPdfWarning = 1`
/// for one PDF open and restores the previous state on drop. Word shows its
/// "convert this PDF" prompt (a NUIDialog) even with DisplayAlerts off, which
/// would block the invisible instance until the watchdog kills it.
struct PdfPromptOff {
    key: Option<winreg::RegKey>,
    previous: Option<u32>,
}

impl PdfPromptOff {
    const NAME: &'static str = "DisableConvertPdfWarning";

    fn set(version: &str) -> PdfPromptOff {
        let path = format!(r"Software\Microsoft\Office\{version}\Word\Options");
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        match hkcu.create_subkey(&path) {
            Ok((key, _)) => {
                let previous = key.get_value::<u32, _>(Self::NAME).ok();
                let _ = key.set_value(Self::NAME, &1u32);
                PdfPromptOff { key: Some(key), previous }
            }
            Err(_) => PdfPromptOff { key: None, previous: None },
        }
    }
}

impl Drop for PdfPromptOff {
    fn drop(&mut self) {
        if let Some(key) = &self.key {
            let _ = match self.previous {
                Some(v) => key.set_value(Self::NAME, &v),
                None => key.delete_value(Self::NAME),
            };
        }
    }
}

fn is_password_error(e: &ComError) -> bool {
    e.scode == WORD_PASSWORD_ERR || e.desc.to_ascii_lowercase().contains("password")
}

fn fidelity(op: WordOp) -> Fidelity {
    match op {
        WordOp::SavePdf | WordOp::SaveDocx => Fidelity::Lossless,
        _ => Fidelity::BestEffort,
    }
}

pub fn convert(app: &OfficeApp, job_id: &str, op: WordOp, input: &Path, output: &Path, timeout: Duration) -> Result<Fidelity, ConvertError> {
    let work = WorkDir::new()?;
    let src = work.0.join(format!("in.{}", ext_of(input)));
    std::fs::copy(input, &src)?;
    let dst = work.0.join(format!("out.{}", ext_of(output)));
    let utf8_txt = ext_of(input) == "txt" && std::fs::read(&src).map(|b| std::str::from_utf8(&b).is_ok()).unwrap_or(false);

    let _prompt_off = (op == WordOp::PdfToDocx).then(|| {
        let ver = match app.app.get("Version") {
            Ok(Variant::Str(v)) => v,
            _ => "16.0".to_string(),
        };
        PdfPromptOff::set(&ver)
    });
    let wd = Watchdog::arm(job_id, app.exe(), app.pid, timeout);
    let r = run(app, op, &src, &dst, utf8_txt);
    let fired = wd.disarm();
    match r {
        Ok(()) => {}
        Err(e) if !fired && is_password_error(&e) => return Err(ConvertError::PasswordProtected),
        Err(e) => return Err(app.map_err(job_id, "word", e, fired, timeout)),
    }
    if fired {
        app.mark_dead();
        return Err(ConvertError::Timeout { tool: "word", secs: timeout.as_secs() });
    }
    match std::fs::metadata(&dst) {
        Ok(m) if m.len() > 0 => {}
        _ => return Err(ConvertError::Verify("Word produced no output".into())),
    }
    std::fs::copy(&dst, output)?;
    Ok(fidelity(op))
}

fn run(app: &OfficeApp, op: WordOp, src: &Path, dst: &Path, utf8_txt: bool) -> Result<(), ComError> {
    use Variant::*;
    let docs = app.app.get("Documents")?.disp("Documents")?;
    let encoding = if utf8_txt { I32(65001) } else { Missing };
    let doc = docs
        .call(
            "Open",
            &[
                Variant::str(src.to_string_lossy()), // FileName
                Bool(false),                          // ConfirmConversions
                Bool(true),                           // ReadOnly
                Bool(false),                          // AddToRecentFiles
                Variant::str("\u{1}"),                // PasswordDocument: wrong on purpose, fails protected files fast
                Missing,                              // PasswordTemplate
                Bool(false),                          // Revert
                Missing,                              // WritePasswordDocument
                Missing,                              // WritePasswordTemplate
                Missing,                              // Format
                encoding,                             // Encoding
                Bool(false),                          // Visible
                Missing,                              // OpenAndRepair
                Missing,                              // DocumentDirection
                Bool(true),                           // NoEncodingDialog
            ],
        )?
        .disp("Open")?;
    let out = Variant::str(dst.to_string_lossy());
    let res = match op {
        WordOp::SavePdf => doc
            .call(
                "ExportAsFixedFormat",
                &[
                    out,         // OutputFileName
                    I32(17),     // wdExportFormatPDF
                    Bool(false), // OpenAfterExport
                    I32(0),      // wdExportOptimizeForPrint
                    I32(0),      // wdExportAllDocument
                    Missing,     // From
                    Missing,     // To
                    I32(0),      // wdExportDocumentContent
                    Bool(true),  // IncludeDocProps
                    Bool(true),  // KeepIRM
                    I32(1),      // wdExportCreateHeadingBookmarks
                    Bool(true),  // DocStructureTags
                ],
            )
            .map(|_| ()),
        WordOp::SaveTxt => doc
            .call("SaveAs2", &[out, I32(7), Missing, Missing, Bool(false), Missing, Missing, Missing, Missing, Missing, Missing, I32(65001)])
            .map(|_| ()),
        _ => {
            let fmt = match op {
                WordOp::SaveDocx | WordOp::PdfToDocx => 16,
                WordOp::SaveDoc => 0,
                WordOp::SaveRtf => 6,
                WordOp::SaveOdt => 23,
                _ => unreachable!(),
            };
            doc.call("SaveAs2", &[out, I32(fmt), Missing, Missing, Bool(false)]).map(|_| ())
        }
    };
    let close = doc.call("Close", &[I32(0)]); // wdDoNotSaveChanges
    res?;
    close.map(|_| ())
}
