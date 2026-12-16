//! PDF wrapper (html `makePdf` 2216-2260): the encoded PNG or JPEG bytes go into a one page PDF as they
//! are, not re-compressed. JPEG = DCTDecode, PNG = FlateDecode with PNG predictors (IDAT joined).

/// Longest page side in points before `UserUnit` is used (PDF 1.4 limit).
const MAX_POINTS: f64 = 14400.0;

struct Image {
    filter: &'static str,
    colour: String,
    parms: String,
    bits: u8,
    data: Vec<u8>,
}

/// Colour components of a JPEG, found in its frame header (3 when none is found, as the html).
fn jpeg_components(src: &[u8]) -> u8 {
    let mut comps = 3;
    let mut i = 2usize;
    while i + 1 < src.len() {
        if src[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = src[i + 1];
        if m == 0xFF || m == 0x00 || m == 0x01 || (0xD0..=0xD9).contains(&m) {
            i += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
            if i + 9 < src.len() {
                comps = src[i + 9];
            }
            break;
        }
        if i + 3 >= src.len() {
            break;
        }
        i += 2 + ((usize::from(src[i + 2]) << 8) | usize::from(src[i + 3]));
    }
    comps
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn png_image(src: &[u8]) -> Result<Image, String> {
    let (mut ihdr, mut plte): (Option<&[u8]>, Option<&[u8]>) = (None, None);
    let mut idat: Vec<u8> = Vec::new();
    let mut o = 8usize;
    while o + 8 <= src.len() {
        let len = be32(&src[o..]) as usize;
        let kind = &src[o + 4..o + 8];
        let end = (o + 8).saturating_add(len).min(src.len());
        let body = &src[o + 8..end];
        match kind {
            b"IHDR" => ihdr = Some(body),
            b"PLTE" => plte = Some(body),
            b"IDAT" => idat.extend_from_slice(body),
            _ => {}
        }
        o = o.saturating_add(12).saturating_add(len);
    }
    let ihdr = ihdr.filter(|h| h.len() >= 13).ok_or("PNG could not be read.")?;
    let (width, bits, kind, interlaced) = (be32(ihdr), ihdr[8], ihdr[9], ihdr[12]);
    if interlaced != 0 || kind == 4 || kind == 6 {
        return Err("This PNG layout cannot be wrapped without re-encoding.".to_string());
    }
    let colour = match kind {
        2 => "/DeviceRGB".to_string(),
        0 => "/DeviceGray".to_string(),
        _ => {
            let plte = plte.filter(|p| p.len() >= 3).ok_or("PNG palette missing.")?;
            let hex: String = plte.iter().map(|v| format!("{v:02x}")).collect();
            format!("[/Indexed /DeviceRGB {} <{hex}>]", plte.len() / 3 - 1)
        }
    };
    let cols = if kind == 2 { 3 } else { 1 };
    let parms = format!("/DecodeParms << /Predictor 15 /Colors {cols} /BitsPerComponent {bits} /Columns {width} >>");
    Ok(Image { filter: "/FlateDecode", colour, parms, bits, data: idat })
}

/// One page PDF around the image bytes. `dpi` sets the page size: `w / dpi * 72` points.
pub fn wrap(src: &[u8], is_png: bool, w: u32, h: u32, dpi: f64) -> Result<Vec<u8>, String> {
    let img = if is_png {
        png_image(src)?
    } else {
        let comps = jpeg_components(src);
        if comps == 4 {
            return Err("CMYK JPEG cannot be wrapped.".to_string());
        }
        let colour = if comps == 1 { "/DeviceGray" } else { "/DeviceRGB" };
        Image { filter: "/DCTDecode", colour: colour.to_string(), parms: String::new(), bits: 8, data: src.to_vec() }
    };
    let raw_w = f64::from(w) / dpi * 72.0;
    let raw_h = f64::from(h) / dpi * 72.0;
    let unit = (raw_w.max(raw_h) / MAX_POINTS).ceil().clamp(1.0, 75.0);
    let (pw, ph) = (format!("{:.2}", raw_w / unit), format!("{:.2}", raw_h / unit));
    let content = format!("q {pw} 0 0 {ph} 0 0 cm /Im0 Do Q");

    let mut out: Vec<u8> = Vec::with_capacity(img.data.len() + 2048);
    let mut offsets = [0usize; 6];
    out.extend_from_slice(if unit > 1.0 { b"%PDF-1.6\n" } else { b"%PDF-1.4\n" });
    out.extend_from_slice(&[0x25, 0xE2, 0xE3, 0xCF, 0xD3, 0x0A]);
    let mut object = |out: &mut Vec<u8>, n: usize, head: &str, stream: Option<&[u8]>| {
        offsets[n] = out.len();
        out.extend_from_slice(format!("{n} 0 obj\n{head}\n").as_bytes());
        if let Some(s) = stream {
            out.extend_from_slice(b"stream\n");
            out.extend_from_slice(s);
            out.extend_from_slice(b"\nendstream\n");
        }
        out.extend_from_slice(b"endobj\n");
    };
    object(&mut out, 1, "<< /Type /Catalog /Pages 2 0 R >>", None);
    object(&mut out, 2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", None);
    let user_unit = if unit > 1.0 { format!("/UserUnit {unit} ") } else { String::new() };
    let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] {user_unit}/Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>");
    object(&mut out, 3, &page, None);
    let head = format!(
        "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {} /BitsPerComponent {} /Filter {} {} /Length {} >>",
        img.colour,
        img.bits,
        img.filter,
        img.parms,
        img.data.len()
    );
    object(&mut out, 4, &head, Some(&img.data[..]));
    object(&mut out, 5, &format!("<< /Length {} >>", content.len()), Some(content.as_bytes()));
    let xref = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for off in &offsets[1..] {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    Ok(out)
}
