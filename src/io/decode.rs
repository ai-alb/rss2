//! Opens a scan file (PNG or JPEG) as 8-bit grey or RGB pixels, the way the html's browser decode gave
//! them: transparent areas white, EXIF turned upright, no colour conversion.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use super::dpi;
use super::orient;
use super::thumb::{self, Thumb};

/// Largest decoded picture in bytes: a corrupt header must not eat all memory.
const MAX_BYTES: usize = 4 << 30;
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The file a scan was read from, kept for the lossless join of Side by side (design D57).
pub struct Source {
    pub bytes: Arc<Vec<u8>>,
    /// JPEG (else PNG).
    pub jpeg: bool,
    /// The file has no EXIF turn: its stored pixels are the scan's pixels.
    pub upright: bool,
}

/// A number no other scan of this run has: a freed scan and a new one can sit at the same address, never share a number.
pub fn next_serial() -> u64 {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Scan {
    /// See `next_serial`.
    pub serial: u64,
    pub w: u32,
    pub h: u32,
    /// 1 = grey, 3 = RGB. One byte per channel, rows top to bottom.
    pub channels: u8,
    pub data: Vec<u8>,
    /// Dots per inch the file states, if it can be a scan resolution.
    pub dpi: Option<f64>,
    /// Small preview for the grid map.
    pub thumb: Thumb,
    /// Preview for the canvas, 2048 pixels on the long side at most.
    pub preview: Thumb,
    /// Things to tell the user.
    pub notes: Vec<String>,
    /// The folder the file came from, where the save dialog of the export opens.
    pub folder: Option<std::path::PathBuf>,
    /// The file itself. `None` for a scan made by the app (a reshaped one).
    pub source: Option<Source>,
}

/// Reads the file at `path`. The error is a message for the user.
pub fn open(path: &Path) -> Result<Scan, String> {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let bytes = std::fs::read(path).map_err(|e| format!("Can't open \"{name}\". {e}"))?;
    // the scan, JPEG or PNG, no EXIF turn
    let decoded = if bytes.starts_with(&PNG_MAGIC) {
        decode_png(&bytes, &name).map(|scan| (scan, false, true))
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg(&bytes, &name).map(|(scan, upright)| (scan, true, upright))
    } else {
        Err("It is not a PNG or JPEG file.".to_string())
    };
    decoded
        .map(|(mut scan, jpeg, upright)| {
            scan.folder = path.parent().map(Path::to_path_buf);
            scan.source = Some(Source { bytes: Arc::new(bytes), jpeg, upright });
            scan
        })
        .map_err(|why| format!("Can't open \"{name}\". {why}"))
}

fn decode_png(bytes: &[u8], name: &str) -> Result<Scan, String> {
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MAX_BYTES });
    // Palette to RGB, small grey depths to 8 bit, tRNS to alpha. 16 bit stays: the crate's own reduction
    // cuts off the low byte (`transform.rs` 83-87), rounding is wanted.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let dpi;
    {
        let info = reader.info();
        if info.width == 0 || info.height == 0 {
            return Err("The picture has no pixels.".to_string());
        }
        if info.bit_depth == png::BitDepth::Sixteen {
            notes.push(format!("{name} is 16-bit, reduced to 8-bit."));
        }
        if info.srgb.is_none() && info.icc_profile.as_deref().is_some_and(|p| !is_srgb(p)) {
            notes.push(profile_note(name));
        }
        dpi = info.pixel_dims.filter(|d| d.unit == png::Unit::Meter).and_then(|d| dpi::from_per_metre(d.xppu));
    }
    let size = reader.output_buffer_size().filter(|&n| n <= MAX_BYTES).ok_or("The picture is too large.")?;
    // deflate packs 1032 : 1 at most and expanding a 1 bit palette picture to RGBA multiplies by 32 more:
    // a header that asks for more than a file this size can hold is corrupt
    if size / 35_200 > bytes.len() {
        return Err("The picture data is corrupt.".to_string());
    }
    let mut buf = vec![0u8; size];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let px = frame.width as usize * frame.height as usize;
    let (data, channels) = to_8bit(buf, frame.color_type, frame.bit_depth, px)?;
    let thumb = thumb::make(frame.width, frame.height, channels, &data);
    let preview = thumb::preview(frame.width, frame.height, channels, &data);
    Ok(Scan { serial: next_serial(), w: frame.width, h: frame.height, channels, data, dpi, thumb, preview, notes, folder: None, source: None })
}

/// 16 bit to 8 bit with rounding, alpha laid over white. Returns the pixels and their channel count.
fn to_8bit(mut buf: Vec<u8>, color: png::ColorType, depth: png::BitDepth, px: usize) -> Result<(Vec<u8>, u8), String> {
    use png::ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb, Rgba};
    let samples: usize = match color {
        Grayscale => 1,
        GrayscaleAlpha => 2,
        Rgb => 3,
        Rgba => 4,
        Indexed => return Err("The palette could not be expanded.".to_string()),
    };
    let wide = match depth {
        png::BitDepth::Eight => false,
        png::BitDepth::Sixteen => true,
        _ => return Err("Unexpected bit depth.".to_string()),
    };
    let need = px * samples * if wide { 2 } else { 1 };
    if buf.len() < need {
        return Err("The picture data is incomplete.".to_string());
    }
    buf.truncate(need);
    if wide {
        buf = buf
            .chunks_exact(2)
            .map(|s| {
                let v = u32::from(u16::from_be_bytes([s[0], s[1]]));
                ((v * 255 + 32767) / 65535) as u8
            })
            .collect();
    }
    if samples == 2 || samples == 4 {
        let colour = samples - 1;
        let mut out = Vec::with_capacity(px * colour);
        for p in buf.chunks_exact(samples) {
            let a = u32::from(p[colour]);
            for &c in &p[..colour] {
                out.push(((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8);
            }
        }
        return Ok((out, colour as u8));
    }
    Ok((buf, samples as u8))
}

/// The scan and whether the file has no EXIF turn.
fn decode_jpeg(bytes: &[u8], name: &str) -> Result<(Scan, bool), String> {
    let options = DecoderOptions::default().set_max_width(65535).set_max_height(65535);
    // Headers first: the decoder picks its colour conversion from the output colour space when it reads
    // them, and a grey picture should stay 1 byte per pixel.
    let mut head = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    head.decode_headers().map_err(|e| e.to_string())?;
    let info = head.info().ok_or("The picture header is missing.")?;
    if info.width == 0 || info.height == 0 {
        return Err("The picture has no pixels.".to_string());
    }
    let space = match info.components {
        1 => ColorSpace::Luma,
        3 => ColorSpace::RGB,
        _ => return Err("CMYK JPEG is not supported.".to_string()),
    };
    let orientation = head.exif().map_or(1, |e| orient::read(e));
    let dpi = dpi::jpeg(bytes, head.exif().map(Vec::as_slice));
    let mut notes = Vec::new();
    if head.icc_profile().is_some_and(|p| !is_srgb(&p)) {
        notes.push(profile_note(name));
    }

    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options.jpeg_set_out_colorspace(space));
    decoder.decode_headers().map_err(|e| e.to_string())?;
    // every 8 x 8 block costs at least one bit in the data, so no real JPEG holds more than 512 pixels per byte:
    // a header that asks for more is corrupt (and would ask for gigabytes of zeroed memory)
    if usize::from(info.width).saturating_mul(usize::from(info.height)) / 512 > bytes.len() {
        return Err("The picture data is corrupt.".to_string());
    }
    let size = decoder.output_buffer_size().filter(|&n| n <= MAX_BYTES).ok_or("The picture is too large.")?;
    let mut data = vec![0u8; size];
    decoder.decode_into(&mut data).map_err(|e| e.to_string())?;

    let channels = space.num_components();
    let (data, w, h) = orient::apply(data, usize::from(info.width), usize::from(info.height), channels, orientation);
    let thumb = thumb::make(w as u32, h as u32, channels as u8, &data);
    let preview = thumb::preview(w as u32, h as u32, channels as u8, &data);
    Ok((Scan { serial: next_serial(), w: w as u32, h: h as u32, channels: channels as u8, data, dpi, thumb, preview, notes, folder: None, source: None }, orientation == 1))
}

/// Hypothesis, not proven: an sRGB profile names itself "sRGB" in its description.
fn is_srgb(profile: &[u8]) -> bool {
    profile.windows(4).any(|w| w == b"sRGB")
}

fn profile_note(name: &str) -> String {
    format!("{name} has a colour profile, not converted.")
}
