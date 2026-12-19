//! EXIF orientation of a JPEG: the browser turns such pictures upright by itself, so the app must too.

/// Orientation 1..=8 from the raw EXIF block (it starts at the TIFF header); 1 when absent or unreadable.
pub fn read(exif: &[u8]) -> u8 {
    parse(exif).filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

fn parse(d: &[u8]) -> Option<u8> {
    let big = match d.get(0..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let ifd = usize::try_from(u32_at(d, 4, big)?).ok()?;
    let count = usize::from(u16_at(d, ifd, big)?);
    for i in 0..count {
        let at = ifd.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        if u16_at(d, at, big)? == 0x0112 {
            return u8::try_from(u16_at(d, at.checked_add(8)?, big)?).ok();
        }
    }
    None
}

pub(super) fn u16_at(d: &[u8], at: usize, big: bool) -> Option<u16> {
    let b: [u8; 2] = d.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(if big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
}

pub(super) fn u32_at(d: &[u8], at: usize, big: bool) -> Option<u32> {
    let b: [u8; 4] = d.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
}

/// Turns `data` (`w` x `h` pixels, `ch` bytes each) upright for orientation `o` (2 mirror, 3 half turn,
/// 4 mirror, 5 and 7 diagonal mirrors, 6 and 8 quarter turns). Returns the data and the new size.
pub fn apply(data: Vec<u8>, w: usize, h: usize, ch: usize, o: u8) -> (Vec<u8>, usize, usize) {
    if !(2..=8).contains(&o) || w == 0 || h == 0 || data.len() < w * h * ch {
        return (data, w, h);
    }
    // 5 to 8 swap width and height
    let (ow, oh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; ow * oh * ch];
    // output rows are independent: bands of rows go to the cores (same pixels as one pass)
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 16);
    let band = oh.div_ceil(threads).max(1);
    let data = &data;
    std::thread::scope(|sc| {
        for (b, chunk) in out.chunks_mut(band * ow * ch).enumerate() {
            sc.spawn(move || {
                for (r, row) in chunk.chunks_mut(ow * ch).enumerate() {
                    let y = b * band + r;
                    for x in 0..ow {
                        // source pixel of output pixel (x, y)
                        let (sx, sy) = match o {
                            2 => (w - 1 - x, y),
                            3 => (w - 1 - x, h - 1 - y),
                            4 => (x, h - 1 - y),
                            5 => (y, x),
                            6 => (y, h - 1 - x),
                            7 => (w - 1 - y, h - 1 - x),
                            _ => (w - 1 - y, x),
                        };
                        let s = (sy * w + sx) * ch;
                        row[x * ch..x * ch + ch].copy_from_slice(&data[s..s + ch]);
                    }
                }
            });
        }
    });
    (out, ow, oh)
}
