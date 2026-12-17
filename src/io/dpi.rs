//! The resolution a scan file states, for the export's DPI field: PNG `pHYs`, JPEG JFIF density or EXIF.

use super::orient::{u16_at, u32_at};

/// Below this a value is a placeholder written by software (72, 96), not a scanner setting.
const LOWEST: f64 = 100.0;
/// Highest value of the DPI field.
const HIGHEST: f64 = 2400.0;

/// Whole dots per inch, if the value can be a scan resolution.
fn usable(dpi: f64) -> Option<f64> {
    let dpi = dpi.round();
    (LOWEST..=HIGHEST).contains(&dpi).then_some(dpi)
}

/// From PNG pixels per metre.
pub fn from_per_metre(ppm: u32) -> Option<f64> {
    usable(f64::from(ppm) * 0.0254)
}

/// From a JPEG file: the JFIF header first, else the raw EXIF block (it starts at the TIFF header).
pub fn jpeg(bytes: &[u8], exif: Option<&[u8]>) -> Option<f64> {
    // a placeholder in the JFIF header (72, 96) must not hide the scanner's value in the EXIF block
    jfif(bytes).and_then(usable).or_else(|| exif.and_then(tiff).and_then(usable))
}

fn jfif(bytes: &[u8]) -> Option<f64> {
    // after the start of image marker
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // fill byte
            0xFF => at += 1,
            // markers without a length
            0x01 | 0xD0..=0xD8 => at += 2,
            // picture data or end: no header follows
            0xD9 | 0xDA => return None,
            _ => {
                let len = usize::from(u16_at(bytes, at + 2, true)?);
                if marker == 0xE0 && bytes.get(at + 4..at + 9) == Some(b"JFIF\0".as_slice()) {
                    let x = f64::from(u16_at(bytes, at + 12, true)?);
                    return match bytes.get(at + 11)? {
                        1 => Some(x),
                        2 => Some(x * 2.54),
                        // 0: only the shape of a pixel
                        _ => None,
                    };
                }
                at += 2 + len;
            }
        }
    }
}

fn tiff(d: &[u8]) -> Option<f64> {
    let big = match d.get(0..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let ifd = usize::try_from(u32_at(d, 4, big)?).ok()?;
    let count = usize::from(u16_at(d, ifd, big)?);
    let mut x = None;
    // inch unless the file says else
    let mut unit = 2;
    for i in 0..count {
        let at = ifd.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        match u16_at(d, at, big)? {
            // XResolution, a fraction stored elsewhere
            0x011A => {
                let from = usize::try_from(u32_at(d, at.checked_add(8)?, big)?).ok()?;
                let (num, den) = (u32_at(d, from, big)?, u32_at(d, from.checked_add(4)?, big)?);
                x = (den != 0).then(|| f64::from(num) / f64::from(den));
            }
            0x0128 => unit = u16_at(d, at.checked_add(8)?, big)?,
            _ => {}
        }
    }
    match unit {
        2 => x,
        3 => x.map(|v| v * 2.54),
        _ => None,
    }
}
