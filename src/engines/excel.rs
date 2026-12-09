//! Excel via COM, on a private copy of the input.

use super::com::{ComError, Disp, OfficeApp, Variant, Watchdog, WorkDir};
use crate::formats::{ExcelOp, Fidelity};
use crate::ConvertError;
use std::path::Path;
use std::time::Duration;

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn fidelity(op: ExcelOp) -> Fidelity {
    match op {
        ExcelOp::Xlsx | ExcelOp::Pdf => Fidelity::Lossless,
        _ => Fidelity::BestEffort,
    }
}

fn is_password_error(e: &ComError) -> bool {
    e.desc.to_ascii_lowercase().contains("password")
}

/// Sheet names can't hold \ / ? * [ ] : but stay safe for file names anyway.
fn safe(name: &str) -> String {
    name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect()
}

/// `output` is a file, or (CsvPerSheet) a folder that receives `<stem> - <sheet>.csv`.
pub fn convert(app: &OfficeApp, job_id: &str, op: ExcelOp, input: &Path, output: &Path, timeout: Duration) -> Result<Fidelity, ConvertError> {
    let work = WorkDir::new()?;
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "sheet".into());
    // Excel ignores OpenText's encoding/delimiter arguments for a *.csv name,
    // so a CSV is opened from a .txt copy named after the source (the sheet
    // takes that name).
    let src = match ext_of(input).as_str() {
        "csv" => work.0.join(format!("{stem}.txt")),
        ext => work.0.join(format!("in.{ext}")),
    };
    std::fs::copy(input, &src)?;
    let out_dir = work.0.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let dst = out_dir.join(format!("out.{}", ext_of(output)));

    let wd = Watchdog::arm(job_id, app.exe(), app.pid, timeout);
    let r = run(app, op, &src, &dst, &out_dir, &stem);
    let fired = wd.disarm();
    match r {
        Ok(()) if fired => {
            app.mark_dead();
            return Err(ConvertError::Timeout { tool: "excel", secs: timeout.as_secs() });
        }
        Ok(()) => {}
        Err(e) if !fired && is_password_error(&e) => return Err(ConvertError::PasswordProtected),
        Err(e) => return Err(app.map_err(job_id, "excel", e, fired, timeout)),
    }
    if op == ExcelOp::CsvPerSheet {
        let mut n = 0;
        for e in std::fs::read_dir(&out_dir)?.flatten() {
            std::fs::copy(e.path(), output.join(e.file_name()))?;
            n += 1;
        }
        if n == 0 {
            return Err(ConvertError::Verify("Excel produced no CSV files".into()));
        }
    } else {
        match std::fs::metadata(&dst) {
            Ok(m) if m.len() > 0 => std::fs::copy(&dst, output).map(|_| ())?,
            _ => return Err(ConvertError::Verify("Excel produced no output".into())),
        }
    }
    Ok(fidelity(op))
}

fn run(app: &OfficeApp, op: ExcelOp, src: &Path, dst: &Path, out_dir: &Path, stem: &str) -> Result<(), ComError> {
    use Variant::*;
    let books = app.app.get("Workbooks")?.disp("Workbooks")?;
    let wb = if ext_of(src) == "txt" { open_csv(app, &books, src)? } else { open_book(&books, src)? };
    let out = Variant::str(dst.to_string_lossy());
    let res = match op {
        ExcelOp::Pdf => wb.call("ExportAsFixedFormat", &[I32(0), out]).map(|_| ()),
        ExcelOp::CsvPerSheet => csv_per_sheet(app, &wb, out_dir, stem),
        _ => {
            let fmt = match op {
                ExcelOp::Xlsx => 51,
                ExcelOp::Xls => 56,
                _ => 60, // ods
            };
            wb.call("SaveAs", &[out, I32(fmt), Missing, Missing, Missing, Missing, Missing, I32(2), Bool(false)]).map(|_| ())
        }
    };
    let close = wb.call("Close", &[Bool(false)]);
    res?;
    close.map(|_| ())
}

fn open_book(books: &Disp, src: &Path) -> Result<Disp, ComError> {
    use Variant::*;
    books
        .call(
            "Open",
            &[
                Variant::str(src.to_string_lossy()), // Filename
                I32(0),                               // UpdateLinks: never
                Bool(true),                           // ReadOnly
                Missing,                              // Format
                Variant::str("\u{1}"),                // Password: wrong on purpose, protected files fail fast
                Missing,                              // WriteResPassword
                Bool(true),                           // IgnoreReadOnlyRecommended
                Missing,                              // Origin
                Missing,                              // Delimiter
                Missing,                              // Editable
                Bool(false),                          // Notify
                Missing,                              // Converter
                Bool(false),                          // AddToMru
            ],
        )?
        .disp("Open")
}

/// CSV as UTF-8, comma-delimited, double-quote qualified (Workbooks.Open
/// would read it in the ANSI code page and the locale's list separator).
fn open_csv(app: &OfficeApp, books: &Disp, src: &Path) -> Result<Disp, ComError> {
    use Variant::*;
    books.call(
        "OpenText",
        &[
            Variant::str(src.to_string_lossy()), // Filename
            I32(65001),                           // Origin: UTF-8
            I32(1),                               // StartRow
            I32(1),                               // DataType: xlDelimited
            I32(1),                               // TextQualifier: xlTextQualifierDoubleQuote
            Bool(false),                          // ConsecutiveDelimiter
            Bool(false),                          // Tab
            Bool(false),                          // Semicolon
            Bool(true),                           // Comma
        ],
    )?;
    app.app.get("ActiveWorkbook")?.disp("ActiveWorkbook")
}

fn csv_per_sheet(app: &OfficeApp, wb: &Disp, out_dir: &Path, stem: &str) -> Result<(), ComError> {
    use Variant::*;
    let sheets = wb.get("Worksheets")?.disp("Worksheets")?;
    let n = sheets.get("Count")?.as_i32().unwrap_or(0);
    for i in 1..=n {
        let ws = sheets.call("Item", &[I32(i)])?.disp("Item")?;
        let name = match ws.get("Name")? {
            Str(s) => s,
            _ => format!("Sheet{i}"),
        };
        ws.call("Copy", &[])?; // no args: copy into a new workbook, which becomes active
        let tmp = app.app.get("ActiveWorkbook")?.disp("ActiveWorkbook")?;
        let path = out_dir.join(format!("{stem} - {}.csv", safe(&name)));
        let saved = tmp.call("SaveAs", &[Variant::str(path.to_string_lossy()), I32(62)]); // xlCSVUTF8
        let closed = tmp.call("Close", &[Bool(false)]);
        saved?;
        closed?;
    }
    Ok(())
}
