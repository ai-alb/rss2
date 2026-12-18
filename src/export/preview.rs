//! Final look (html `renderFin` 1966-2034, `cleanPreview` 2035): the export's picture for the part of the
//! sheet that is on screen. Same compose, levelling, grey and palette clean-up as the export.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::blur;
use super::clean;
use super::compose::{self, Layer, Scene, Stop};
use super::level;
use super::pixels::{self, PieceData};
use super::plan::{Plan, Settings};
use crate::io::decode::Scan;
use crate::model::piece::{Crop, Piece};

/// What one cached piece picture was made from (html `finPieceData` key: crop, scale, level, level amount).
struct Made {
    crop: Crop,
    ds: f64,
    level: Option<f64>,
    scan: Arc<Scan>,
    data: Arc<PieceData>,
}

/// Piece pictures kept between renders, so a pan or a small zoom does not read the scans again.
/// The scan `Arc` is kept too: its address then cannot be taken by another scan while the entry lives.
#[derive(Default)]
pub struct PieceCache {
    map: Mutex<HashMap<u32, Made>>,
}

impl PieceCache {
    /// The upright cropped pixels of `p` at data scale `ds`, levelled when `level` is given.
    /// A render that was stopped does not store anything: the cache may have been freed meanwhile.
    fn get(&self, p: &Piece, scan: &Arc<Scan>, ds: f64, level: Option<f64>, cancel: &AtomicBool) -> Arc<PieceData> {
        if let Ok(map) = self.map.lock() {
            if let Some(m) = map.get(&p.id) {
                if m.crop == p.crop && m.ds == ds && m.level == level && Arc::ptr_eq(&m.scan, scan) {
                    return Arc::clone(&m.data);
                }
            }
        }
        let mut data = pixels::piece_data(p, scan, ds);
        if let Some(pct) = level {
            level::level(&mut data, pct);
        }
        let data = Arc::new(data);
        if cancel.load(Ordering::Relaxed) {
            return data;
        }
        if let Ok(mut map) = self.map.lock() {
            map.insert(p.id, Made { crop: p.crop, ds, level, scan: Arc::clone(scan), data: Arc::clone(&data) });
        }
        data
    }

    /// Drops the pictures of pieces that are gone.
    pub fn keep(&self, ids: &[u32]) {
        if let Ok(mut map) = self.map.lock() {
            map.retain(|id, _| ids.contains(id));
        }
    }

    /// Frees everything (html `freeCaches` when the mode is left).
    pub fn clear(&self) {
        if let Ok(mut map) = self.map.lock() {
            map.clear();
        }
    }
}

/// One render: the part of the sheet that starts at (`x0`, `y0`), `w` x `h` output pixels, `k` output
/// pixels per sheet pixel, piece pictures at data scale `ds`.
pub struct Request {
    pub pieces: Vec<(Piece, Arc<Scan>)>,
    pub settings: Settings,
    pub x0: f64,
    pub y0: f64,
    pub w: u32,
    pub h: u32,
    pub k: f64,
    pub ds: f64,
    /// The `Blur check` display: the picture is tinted where a soft part was found (design D52).
    pub tint: bool,
}

/// A finished render: the picture and, for the `Blur check` display, how many tiles had a soft part.
pub struct Out {
    pub rgba: Vec<u8>,
    pub soft_tiles: Option<u32>,
}

/// The pieces placed in the output, never snapped to whole pixels (html `nearest: false`).
fn layers(req: &Request, cache: &PieceCache, cancel: &AtomicBool) -> Result<Vec<Layer>, Stop> {
    let s = &req.settings;
    let level = s.level.then_some(s.level_pct);
    let mut out = Vec::with_capacity(req.pieces.len());
    for (p, scan) in &req.pieces {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let data = cache.get(p, scan, req.ds, level, cancel);
        let (cw, ch) = p.cropped();
        let half = (f64::from(cw) * req.k / 2.0, f64::from(ch) * req.k / 2.0);
        let (sin, cos) = p.rot.to_radians().sin_cos();
        let centre = ((p.x - req.x0) * req.k, (p.y - req.y0) * req.k);
        out.push(Layer::new(data, centre, (sin, cos), half, false));
    }
    Ok(out)
}

/// RGBA, four bytes per pixel, from RGB.
fn rgba(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for p in rgb.chunks_exact(3) {
        out.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    out
}

/// Renders the picture of `req` as RGBA. Stops with `Stop::Cancelled` soon after `cancel` is set.
pub fn render(req: &Request, cache: &PieceCache, cancel: &AtomicBool) -> Result<Out, Stop> {
    let s = &req.settings;
    let plan = Plan { min_x: req.x0, min_y: req.y0, w: req.w, h: req.h, sc: req.k };
    let mut placed = layers(req, cache, cancel)?;
    if req.tint && blur::enabled(s) {
        return tinted(req, &mut placed, cancel);
    }
    plain(req, placed, &plan, cancel).map(|rgba| Out { rgba, soft_tiles: None })
}

/// The `Blur check` picture: the compose with the check, red / green where a soft part was found. No
/// levelling, grey or clean-up: this display is about sharpness only.
fn tinted(req: &Request, placed: &mut [Layer], cancel: &AtomicBool) -> Result<Out, Stop> {
    let s = &req.settings;
    let (w, h) = (req.w as usize, req.h as usize);
    let blend = s.blend_px.max(0.0) * req.k;
    let before = Scene { w, h, layers: placed, seam: s.seam, blend }.render(cancel, &|_, _| {})?;
    let report = blur::apply(placed, w, h, blend, req.k, cancel);
    let after = Scene { w, h, layers: placed, seam: s.seam, blend }.render(cancel, &|_, _| {})?;
    let mut rgba = rgba(&after);
    let soft_tiles = report.as_ref().map(blur::Report::soft_tiles);
    if let Some(r) = &report {
        blur::tint(&mut rgba, &before, placed, w, h, r);
    }
    Ok(Out { rgba, soft_tiles })
}

/// The picture as the export makes it.
fn plain(req: &Request, mut placed: Vec<Layer>, plan: &Plan, cancel: &AtomicBool) -> Result<Vec<u8>, Stop> {
    let s = &req.settings;
    blur::for_settings(&mut placed, req.w as usize, req.h as usize, s, plan.sc, cancel);
    let scene = Scene { w: req.w as usize, h: req.h as usize, layers: &placed, seam: s.seam, blend: s.blend_px.max(0.0) * plan.sc };
    let rgb = scene.render(cancel, &|_, _| {})?;
    // the same rules as the export: grey, or (PNG only) the palette clean-up built from this picture
    if s.gray {
        let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
        for g in compose::to_gray(&rgb)? {
            out.extend_from_slice(&[g, g, g, 255]);
        }
        return Ok(out);
    }
    if s.clean && s.clean_applies() {
        let pal = clean::build(&rgb, usize::from(s.clean_colours), s.clean_boost, cancel)?;
        let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
        for p in rgb.chunks_exact(3) {
            let i = usize::from(pal.index(p[0], p[1], p[2])) * 3;
            match pal.plte.get(i..i + 3) {
                Some(c) => out.extend_from_slice(&[c[0], c[1], c[2], 255]),
                None => out.extend_from_slice(&[p[0], p[1], p[2], 255]),
            }
        }
        return Ok(out);
    }
    Ok(rgba(&rgb))
}
