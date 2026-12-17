//! PNG and JPEG output (html 2075-2160). PNG by the `png` crate, JPEG by `libjpeg-turbo-rs`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use libjpeg_turbo_rs::{Encoder, PixelFormat, Subsampling};

use super::compose::Stop;

/// The finished picture: 8 bit grey (1 byte per pixel) or RGB (3), rows top to bottom.
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub gray: bool,
    pub data: Vec<u8>,
}

/// JPEG qualities the size search tries, in percent (html 2145-2155 used .95 and .4).
pub const Q_BEST: u8 = 95;
const Q_WORST: u8 = 40;
/// Bisection rounds between the two.
const ROUNDS: usize = 6;

/// Progress and stop for one PNG encode: `say` gets the whole percent done after each block of rows,
/// `cancel` is checked between blocks. The html shows the percent (2167) but cannot stop the encode.
pub struct Watch<'a> {
    pub cancel: &'a AtomicBool,
    pub say: &'a dyn Fn(usize),
}

/// Raw bytes handed to the PNG writer per step (a progress report after each).
const BLOCK: usize = 4 << 20;
/// Size of one IDAT chunk. The zlib stream is the same as with one big write; only the 12 bytes of chunk
/// framing per chunk differ (`research.md` L37).
const IDAT_CHUNK: usize = 1 << 20;

/// PNG with the resolution in the pHYs chunk (html `encodePng`, `addPhys`).
pub fn png(pic: &Picture, dpi: f64, watch: Option<&Watch>) -> Result<Vec<u8>, Stop> {
    let color = if pic.gray { png::ColorType::Grayscale } else { png::ColorType::Rgb };
    png_bytes(pic.w, pic.h, color, None, &pic.data, dpi, watch)
}

/// Palette PNG: one byte per pixel, `plte` = the palette (3 bytes per entry), `indices` = entry per pixel.
pub fn png_indexed(w: u32, h: u32, indices: &[u8], plte: &[u8], dpi: f64, watch: Option<&Watch>) -> Result<Vec<u8>, Stop> {
    png_bytes(w, h, png::ColorType::Indexed, Some(plte), indices, dpi, watch)
}

fn png_bytes(
    w: u32,
    h: u32,
    color: png::ColorType,
    palette: Option<&[u8]>,
    data: &[u8],
    dpi: f64,
    watch: Option<&Watch>,
) -> Result<Vec<u8>, Stop> {
    let failed = Stop::Failed;
    let per_pixel = if color == png::ColorType::Rgb { 3 } else { 1 };
    if data.len() != w as usize * h as usize * per_pixel {
        return Err(failed("The picture size does not match its pixels.".to_string()));
    }
    let mut out: Vec<u8> = Vec::new();
    if out.try_reserve_exact(data.len() / 2 + 1024).is_err() {
        return Err(failed("Not enough memory for this output size. Pick a smaller size.".to_string()));
    }
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        if let Some(plte) = palette {
            enc.set_palette(plte);
        }
        let ppm = (dpi / 0.0254).round().clamp(1.0, f64::from(u32::MAX)) as u32;
        enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        let mut writer = enc.write_header().map_err(|e| failed(e.to_string()))?;
        {
            // rows go through the stream writer in blocks: same filter and zlib level as one
            // `write_image_data`, with a stop and a percent between blocks
            let mut stream = writer.stream_writer_with_size(IDAT_CHUNK).map_err(|e| failed(e.to_string()))?;
            let mut done = 0usize;
            for block in data.chunks(BLOCK) {
                if watch.is_some_and(|k| k.cancel.load(Ordering::Relaxed)) {
                    return Err(Stop::Cancelled);
                }
                stream.write_all(block).map_err(|e| failed(e.to_string()))?;
                done += block.len();
                if let Some(k) = watch {
                    (k.say)(done * 100 / data.len().max(1));
                }
            }
            stream.finish().map_err(|e| failed(e.to_string()))?;
        }
        writer.finish().map_err(|e| failed(e.to_string()))?;
    }
    Ok(out)
}

/// JPEG at `quality` percent with the resolution in the JFIF header. Chroma is not subsampled: thin
/// coloured lines stay sharp.
pub fn jpeg(pic: &Picture, quality: u8, dpi: f64) -> Result<Vec<u8>, String> {
    if pic.w > 65535 || pic.h > 65535 {
        return Err("A JPEG side is limited to 65535 px. Use PNG or a smaller output size.".to_string());
    }
    let format = if pic.gray { PixelFormat::Grayscale } else { PixelFormat::Rgb };
    let d = dpi.round().clamp(1.0, 65535.0) as u16;
    Encoder::new(&pic.data, pic.w as usize, pic.h as usize, format)
        .quality(quality)
        .subsampling(Subsampling::S444)
        .optimize_huffman(true)
        .density(1, d, d)
        .encode()
        .map_err(|e| format!("JPEG encoding failed: {e}"))
}

/// The JPEG found by `jpeg_fit`.
pub struct Fit {
    pub data: Vec<u8>,
    pub quality: u8,
    /// Still over the limit at the lowest quality.
    pub over: bool,
}

/// The best quality that keeps the file within `max` bytes (html `jpegFit` 2145): the best quality
/// first, then the worst, then bisection between them. Sizes are the real ones of this encoder.
pub fn jpeg_fit(pic: &Picture, max: usize, dpi: f64, cancel: &AtomicBool, say: &dyn Fn(String)) -> Result<Fit, Stop> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let try_q = |q: u8| jpeg(pic, q, dpi).map_err(Stop::Failed);
    let best = try_q(Q_BEST)?;
    if best.len() <= max {
        return Ok(Fit { data: best, quality: Q_BEST, over: false });
    }
    drop(best);
    if stopped() {
        return Err(Stop::Cancelled);
    }
    let worst = try_q(Q_WORST)?;
    if worst.len() > max {
        return Ok(Fit { data: worst, quality: Q_WORST, over: true });
    }
    let mut fit = Fit { data: worst, quality: Q_WORST, over: false };
    let (mut lo, mut hi) = (Q_WORST, Q_BEST);
    for _ in 0..ROUNDS {
        if stopped() {
            return Err(Stop::Cancelled);
        }
        let mid = (lo + hi) / 2;
        if mid == lo {
            break;
        }
        say(format!("Tuning JPEG quality ({mid} %)\u{2026}"));
        let data = try_q(mid)?;
        if data.len() <= max {
            fit = Fit { data, quality: mid, over: false };
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(fit)
}
