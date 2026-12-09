//! Lossless JPEG -> PDF: the original JPEG bytes become a DCTDecode image
//! XObject, so not a single bit of the photo is re-encoded.

use crate::ConvertError;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Default)]
struct Jpeg {
    width: u32,
    height: u32,
    components: u8,
    dpi: f64,
    adobe: bool,
    orientation: u16,
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn exif_orientation(d: &[u8]) -> Option<u16> {
    let t = d.get(6..)?;
    let le = match t.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = t.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = t.get(o..o + 4)?;
        Some(if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    };
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n).find_map(|i| {
        let e = ifd + 2 + i * 12;
        (u16_at(e)? == 0x0112).then(|| u16_at(e + 8)).flatten()
    })
}

fn parse(b: &[u8]) -> Result<Jpeg, String> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return Err("not a JPEG".into());
    }
    let mut j = Jpeg { dpi: 96.0, orientation: 1, ..Default::default() };
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return Err(format!("bad marker at {i}"));
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = be16(&b[i + 2..]) as usize;
        let d = b.get(i + 4..i + 2 + len).ok_or("truncated segment")?;
        match m {
            0xE0 if d.starts_with(b"JFIF\0") && d.len() >= 12 => {
                let (units, x) = (d[7], be16(&d[8..]) as f64);
                if x > 0.0 {
                    match units {
                        1 => j.dpi = x,
                        2 => j.dpi = x * 2.54,
                        _ => {}
                    }
                }
            }
            0xE1 if d.starts_with(b"Exif\0\0") => {
                if let Some(o) = exif_orientation(d) {
                    j.orientation = o;
                }
            }
            0xEE if d.starts_with(b"Adobe") => j.adobe = true,
            0xC0..=0xC2 => {
                if d[0] != 8 {
                    return Err(format!("{}-bit JPEG not embeddable", d[0]));
                }
                j.height = be16(&d[1..]) as u32;
                j.width = be16(&d[3..]) as u32;
                j.components = d[5];
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err("lossless/arithmetic JPEG not embeddable".into()),
            0xDA => break,
            _ => {}
        }
        i += 2 + len;
    }
    if j.width == 0 || j.height == 0 {
        return Err("no frame header".into());
    }
    Ok(j)
}

/// Write a one-page PDF holding `jpeg` verbatim. EXIF rotations become the
/// page's /Rotate; mirrored orientations are refused (caller falls back).
pub fn jpeg_to_pdf(jpeg: &Path, out: &Path) -> Result<(), ConvertError> {
    let bytes = std::fs::read(jpeg)?;
    let j = parse(&bytes).map_err(ConvertError::Verify)?;
    let rotate = match j.orientation {
        1 | 0 => 0,
        6 => 90,
        3 => 180,
        8 => 270,
        o => return Err(ConvertError::Verify(format!("mirrored EXIF orientation {o}"))),
    };
    let (cs, decode) = match j.components {
        1 => ("/DeviceGray", ""),
        3 => ("/DeviceRGB", ""),
        4 if j.adobe => ("/DeviceCMYK", " /Decode [1 0 1 0 1 0 1 0]"),
        4 => ("/DeviceCMYK", ""),
        n => return Err(ConvertError::Verify(format!("{n}-component JPEG"))),
    };
    let w = j.width as f64 * 72.0 / j.dpi;
    let h = j.height as f64 * 72.0 / j.dpi;
    let content = format!("q {w:.4} 0 0 {h:.4} 0 0 cm /Im0 Do Q");

    let mut pdf: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs = Vec::new();
    let mut obj = |pdf: &mut Vec<u8>, body: &[u8]| {
        offs.push(pdf.len());
        let _ = write!(pdf, "{} 0 obj\n", offs.len());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut pdf, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut pdf, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let rot = if rotate != 0 { format!(" /Rotate {rotate}") } else { String::new() };
    obj(
        &mut pdf,
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.4} {h:.4}]{rot} /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>").as_bytes(),
    );
    obj(&mut pdf, format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes());
    let mut img = format!(
        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs} /BitsPerComponent 8{decode} /Filter /DCTDecode /Length {} >>\nstream\n",
        j.width,
        j.height,
        bytes.len()
    )
    .into_bytes();
    img.extend_from_slice(&bytes);
    img.extend_from_slice(b"\nendstream");
    obj(&mut pdf, &img);
    let xref = pdf.len();
    let _ = write!(pdf, "xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1);
    for o in &offs {
        let _ = write!(pdf, "{o:010} 00000 n \n");
    }
    let _ = write!(pdf, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len() + 1);
    std::fs::write(out, pdf)?;
    Ok(())
}
