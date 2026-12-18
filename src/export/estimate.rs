//! Size estimate of the PNG and the JPEG (design D34, review R32). Only after stitching, on a button.
//! About 24 full-width strips of 96 rows, evenly spread over the picture, are drawn and encoded with the
//! export's own code; the sizes are scaled by rows. Compression works on small windows and blocks, so
//! a strip packs like the same rows inside the whole picture: the error is how well the strips stand for
//! the page. Two interleaved halves are encoded apart; their two results give the range.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use eframe::egui;

use super::clean;
use super::blur;
use super::compose::{self, Scene, Stop};
use super::encode::{self, Picture};
use super::plan::{Format, Plan, Seam, Settings};
use crate::io::decode::Scan;
use crate::model::piece::Piece;
use crate::model::sheet::Sheet;

/// Strips at most, and rows per strip (a multiple of 8: a JPEG block row never straddles two strips).
const STRIPS: usize = 24;
const ROWS: usize = 96;
/// Bytes of a file that do not grow with the picture: headers, tables (hypothesis, about right).
const FIXED_PNG: usize = 100;
const FIXED_JPEG: usize = 700;

#[derive(Clone, Copy)]
pub struct Range {
    pub low: usize,
    pub high: usize,
}

impl Range {
    pub fn mid(&self) -> usize {
        (self.low + self.high) / 2
    }
}

/// Estimated file sizes in bytes. The JPEG is at the export's first quality (95 %).
#[derive(Clone, Copy)]
pub struct Sizes {
    pub png: Range,
    pub jpeg: Range,
}

/// Where the strips start: evenly spread, on multiples of 8, never overlapping. A picture under 104 rows
/// is taken whole (the estimate is then exact).
fn strips(h: usize) -> Vec<(usize, usize)> {
    let n = (h / (ROWS + 8)).min(STRIPS);
    if n == 0 {
        return vec![(0, h)];
    }
    if n == 1 {
        let y = (h - ROWS) / 2 / 8 * 8;
        return vec![(y, y + ROWS)];
    }
    (0..n)
        .map(|i| {
            let y = i * (h - ROWS) / (n - 1) / 8 * 8;
            (y, y + ROWS)
        })
        .collect()
}

/// A size scaled from the sampled rows to all rows; the fixed part of the file is not scaled.
fn scaled(len: usize, fixed: usize, factor: f64) -> usize {
    (len.saturating_sub(fixed) as f64 * factor).round() as usize + fixed
}

fn range(values: &[usize]) -> Range {
    let low = values.iter().copied().min().unwrap_or(0);
    let high = values.iter().copied().max().unwrap_or(0);
    Range { low, high }
}

/// A stop from the PNG encoder as text (the estimate passes no stop, so only `Failed` can come).
fn stop_text(e: Stop) -> String {
    match e {
        Stop::Failed(text) => text,
        Stop::Cancelled => "The size estimate was cancelled.".to_string(),
    }
}

fn run(pieces: &[(Piece, Arc<Scan>)], plan: &Plan, s: &Settings, cancel: &AtomicBool) -> Result<Sizes, Stop> {
    let nothing = |_: String| {};
    let mut layers = compose::layers(pieces, plan, s.level.then_some(s.level_pct), cancel, &nothing)?;
    blur::for_settings(&mut layers, plan.w as usize, plan.h as usize, s, plan.sc, cancel);
    let scene = Scene { w: plan.w as usize, h: plan.h as usize, layers: &layers, seam: s.seam, blend: s.blend_px.max(0.0) * plan.sc };
    let spans = strips(scene.h);
    let parts = scene.render_strips(&spans, cancel)?;
    // clean scan noise: the palette of the export is made from the whole picture, here from all strips
    let palette = if s.clean && !s.gray {
        let all: Vec<u8> = parts.concat();
        Some(clean::build(&all, usize::from(s.clean_colours), s.clean_boost, cancel)?)
    } else {
        None
    };
    // two interleaved halves; a single strip is its own half
    let mut halves: Vec<Vec<usize>> = vec![(0..parts.len()).step_by(2).collect(), (1..parts.len()).step_by(2).collect()];
    halves.retain(|h| !h.is_empty());
    let total_rows = scene.h;
    let width = plan.w;
    let mut jobs: Vec<(usize, Picture)> = Vec::new();
    for half in &halves {
        let rgb: Vec<u8> = half.iter().flat_map(|&i| parts[i].iter().copied()).collect();
        let rows: usize = half.iter().map(|&i| spans[i].1 - spans[i].0).sum();
        let pic = if s.gray {
            Picture { w: width, h: rows as u32, gray: true, data: compose::to_gray(&rgb)? }
        } else {
            Picture { w: width, h: rows as u32, gray: false, data: rgb }
        };
        jobs.push((rows, pic));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    let fixed_png = FIXED_PNG + palette.as_ref().map_or(0, |p| p.plte.len());
    // every encode on its own thread: one PNG and one JPEG per half
    let results: Vec<(f64, Result<usize, String>, Result<usize, String>)> = thread::scope(|scope| {
        let palette = &palette;
        let handles: Vec<_> = jobs
            .iter()
            .map(|(rows, pic)| {
                let png = scope.spawn(move || {
                    let bytes = match palette {
                        Some(p) => p.map(&pic.data).and_then(|index| encode::png_indexed(pic.w, pic.h, &index, &p.plte, 300.0, None).map_err(stop_text)),
                        None => encode::png(pic, 300.0, None).map_err(stop_text),
                    };
                    bytes.map(|b| b.len())
                });
                let jpeg = scope.spawn(move || encode::jpeg(pic, encode::Q_BEST, 300.0).map(|b| b.len()));
                (total_rows as f64 / *rows as f64, png, jpeg)
            })
            .collect();
        handles
            .into_iter()
            .map(|(factor, png, jpeg)| {
                let lost = || Err("The size estimate failed.".to_string());
                (factor, png.join().unwrap_or_else(|_| lost()), jpeg.join().unwrap_or_else(|_| lost()))
            })
            .collect()
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    let mut png = Vec::new();
    let mut jpeg = Vec::new();
    for (factor, p, j) in results {
        png.push(scaled(p.map_err(Stop::Failed)?, fixed_png, factor));
        jpeg.push(scaled(j.map_err(Stop::Failed)?, FIXED_JPEG, factor));
    }
    // the middle of a range is the mean of the halves
    Ok(Sizes { png: range(&png), jpeg: range(&jpeg) })
}

/// Everything the sizes depend on: the output size and look settings, and the visible pieces with image,
/// pose and crop. The DPI and the max size change no byte count of note, so they are left out.
pub fn signature(sheet: &Sheet, s: &Settings, plan: &Plan) -> u64 {
    let round = |v: f64, m: f64| (v * m).round() as i64;
    let mut h = DefaultHasher::new();
    (plan.w, plan.h, s.gray, s.seam == Seam::Blend, blur::enabled(s), round(s.blend_px, 100.0), s.level, round(s.level_pct, 100.0)).hash(&mut h);
    (s.clean && !s.gray, s.clean_colours, round(s.clean_boost, 100.0)).hash(&mut h);
    for p in sheet.pieces.iter().filter(|p| p.visible) {
        let image = sheet.images.get(&p.id).map_or(0, |a| Arc::as_ptr(a) as usize);
        (p.id, image, round(p.x, 100.0), round(p.y, 100.0), round(p.rot, 1000.0), p.crop.l, p.crop.t, p.crop.r, p.crop.b).hash(&mut h);
    }
    h.finish()
}

/// Size in MB with one decimal.
fn mb(bytes: usize) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

/// One result row on the Export card: a format, its size, the range, and whether it is the smaller file.
pub struct Row {
    pub name: String,
    pub size: String,
    pub range: String,
    pub smaller: bool,
}

fn row(name: &str, r: Range, smaller: bool) -> Row {
    Row { name: name.to_string(), size: format!("{} MB", mb(r.mid())), range: format!("{} to {} MB", mb(r.low), mb(r.high)), smaller }
}

/// The rows and the notes under the Estimate button.
pub fn rows(sizes: &Sizes, s: &Settings) -> (Vec<Row>, Vec<String>) {
    let png = if s.clean && !s.gray { "PNG (clean palette)" } else { "PNG" };
    let png_smaller = sizes.png.mid() <= sizes.jpeg.mid();
    let out = vec![row(png, sizes.png, png_smaller), row("JPEG at 95 %", sizes.jpeg, !png_smaller)];
    let mut notes = Vec::new();
    if s.format != Format::Png {
        let max = (s.max_mb.max(1.0) * 1_048_576.0) as usize;
        if sizes.jpeg.mid() > max {
            notes.push(format!("JPEG is over your {} MB limit: the export lowers the quality.", mb(max)));
        }
    }
    (out, notes)
}

pub enum Outcome {
    Done,
    Cancelled,
    Failed(String),
}

pub struct Estimator {
    rx: Option<Receiver<Result<Sizes, Stop>>>,
    cancel: Arc<AtomicBool>,
    /// Signature the running estimate was started for.
    running_sig: u64,
    /// The last finished estimate and the signature it was made for.
    pub last: Option<(u64, Sizes)>,
}

impl Estimator {
    pub fn new() -> Self {
        Self { rx: None, cancel: Arc::new(AtomicBool::new(false)), running_sig: 0, last: None }
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The last estimate, if it was made for this signature.
    pub fn current(&self, sig: u64) -> Option<Sizes> {
        self.last.filter(|(made, _)| *made == sig).map(|(_, sizes)| sizes)
    }

    pub fn start(&mut self, ctx: &egui::Context, pieces: Vec<(Piece, Arc<Scan>)>, plan: Plan, settings: Settings, sig: u64) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.running_sig = sig;
        self.cancel.store(false, Ordering::Relaxed);
        let cancel = Arc::clone(&self.cancel);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = run(&pieces, &plan, &settings, &cancel);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    /// The end of a running estimate, once.
    pub fn poll(&mut self) -> Option<Outcome> {
        let rx = self.rx.as_ref()?;
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(Stop::Failed("The size estimate stopped without a result.".to_string())),
        };
        self.rx = None;
        Some(match result {
            Ok(sizes) => {
                self.last = Some((self.running_sig, sizes));
                Outcome::Done
            }
            Err(Stop::Cancelled) => Outcome::Cancelled,
            Err(Stop::Failed(text)) => Outcome::Failed(text),
        })
    }
}
