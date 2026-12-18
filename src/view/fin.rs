//! Final look on the canvas (html 1957-1966 `finSig` / `scheduleFin`, 734-737 draw, 1045 free): when the
//! export's look is rendered for the visible part of the sheet, on a worker thread, and its texture.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect};

use super::camera::View;
use crate::export::compose::Stop;
use crate::export::plan::{Format, Seam, Settings};
use crate::export::preview::{self, Out, PieceCache, Request};
use crate::io::decode::Scan;
use crate::model::piece::{Bounds, Piece};
use crate::model::sheet::Sheet;

/// A change must rest this long before a render starts (html 250 ms).
const QUIET: Duration = Duration::from_millis(250);
/// The render reaches this far past the stage, as a share of the stage (html 8 %).
const PAD: f64 = 0.08;
/// Most pixels of one render (html 3e6).
const MAX_AREA: f64 = 3e6;
/// Most pixels of the `Blur check` picture: it covers the whole canvas at one fixed scale, so the red and green
/// do not change with zoom or pan.
const TINT_AREA: f64 = 12e6;
/// Longest side of one render: the texture of it must fit the card.
const MAX_SIDE: f64 = 8192.0;

/// A render in progress: the part of the sheet it covers and the size of its picture.
struct Coming {
    sig: u64,
    x0: f64,
    y0: f64,
    ww: f64,
    wh: f64,
    w: usize,
    h: usize,
}

/// A finished picture and where it sits on the sheet.
struct Shown {
    sig: u64,
    x0: f64,
    y0: f64,
    ww: f64,
    wh: f64,
    tex: egui::TextureHandle,
    /// `Blur check` only: tiles where a soft part was found.
    soft: Option<u32>,
}

pub struct Fin {
    cache: Arc<PieceCache>,
    cancel: Arc<AtomicBool>,
    /// Held by the render that is working: a newer render waits for it, so only one builds piece pictures at a time.
    turn: Arc<Mutex<()>>,
    rx: Option<Receiver<Result<Out, Stop>>>,
    /// What the running or the last render was asked for: pieces + settings, and the view.
    asked: Option<(u64, u64)>,
    /// A change that waits until it has rested, and since when.
    waiting: Option<((u64, u64), Instant)>,
    coming: Option<Coming>,
    shown: Option<Shown>,
    /// Signature of the pieces and settings in this frame.
    now: u64,
    /// Something is held (a picture, cached pieces or a job): `release` has work.
    active: bool,
    /// A render is running (html `finBusy`).
    pub busy: bool,
    error: Option<String>,
}

impl Fin {
    pub fn new() -> Self {
        Self {
            cache: Arc::new(PieceCache::default()),
            cancel: Arc::new(AtomicBool::new(false)),
            turn: Arc::new(Mutex::new(())),
            rx: None,
            asked: None,
            waiting: None,
            coming: None,
            shown: None,
            now: 0,
            active: false,
            busy: false,
            error: None,
        }
    }

    /// Stops a running render and frees the picture and the cached pieces.
    pub fn release(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.cancel.store(true, Ordering::Relaxed);
        self.rx = None;
        self.busy = false;
        self.asked = None;
        self.waiting = None;
        self.coming = None;
        self.shown = None;
        self.cache.clear();
    }

    /// The text of a failed render, once.
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// `Blur check`: how many tiles with a soft part the picture on show has, once it matches this frame.
    pub fn soft_tiles(&self) -> Option<u32> {
        self.shown.as_ref().filter(|s| s.sig == self.now).and_then(|s| s.soft)
    }

    /// The picture to draw, once it matches the pieces and settings of this frame: its texture and the
    /// part of the sheet it covers (x, y, width, height).
    pub fn ready(&self) -> Option<(egui::TextureId, [f64; 4])> {
        let s = self.shown.as_ref()?;
        (s.sig == self.now).then(|| (s.tex.id(), [s.x0, s.y0, s.ww, s.wh]))
    }

    /// Once per frame while the Final look is on: takes a finished picture, and asks for a new one when
    /// something changed and has rested.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, ctx: &egui::Context, stage: Rect, view: View, ppp: f64, sheet: &Sheet, settings: &Settings, tint: bool) {
        self.active = true;
        self.now = signature(sheet, settings, tint);
        self.poll(ctx);
        let Some(bounds) = sheet.canvas() else {
            return;
        };
        // the Blur check picture does not depend on the view: zoom and pan keep it
        let key = (self.now, if tint { 0 } else { view_signature(view, stage) });
        if self.asked == Some(key) {
            return;
        }
        let waiting = self.waiting;
        let since = match waiting {
            Some((k, t)) if k == key => t,
            _ => {
                let t = Instant::now();
                self.waiting = Some((key, t));
                t
            }
        };
        let rested = since.elapsed();
        if rested < QUIET {
            ctx.request_repaint_after(QUIET - rested);
            return;
        }
        self.waiting = None;
        self.start(ctx, key, bounds, stage, view, ppp, sheet, settings, tint);
    }

    /// Takes the result of the worker, if it is there.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.busy = false;
                return;
            }
        };
        self.rx = None;
        self.busy = false;
        let Some(c) = self.coming.take() else {
            return;
        };
        match result {
            Ok(out) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([c.w, c.h], &out.rgba);
                let tex = ctx.load_texture("final look", image, egui::TextureOptions::LINEAR);
                self.shown = Some(Shown { sig: c.sig, x0: c.x0, y0: c.y0, ww: c.ww, wh: c.wh, tex, soft: out.soft_tiles });
            }
            Err(Stop::Cancelled) => {}
            Err(Stop::Failed(text)) => self.error = Some(text),
        }
    }

    /// Html `renderFin` 1966-1979: the part of the sheet in view plus a pad, clipped to the pieces; the
    /// scale is one output pixel per screen pixel at most, shrunk for big parts.
    #[allow(clippy::too_many_arguments)]
    fn start(&mut self, ctx: &egui::Context, key: (u64, u64), b: Bounds, stage: Rect, view: View, ppp: f64, sheet: &Sheet, settings: &Settings, tint: bool) {
        // a newer request stops an older one, also when there is nothing to draw (html `++finJob`)
        self.cancel.store(true, Ordering::Relaxed);
        self.rx = None;
        self.busy = false;
        self.coming = None;
        self.asked = Some(key);
        let (sw, sh) = (f64::from(stage.width()), f64::from(stage.height()));
        let (vx0, vy0) = view.to_sheet(0.0, 0.0);
        let (vx1, vy1) = view.to_sheet(sw, sh);
        let (pad_x, pad_y) = (sw / view.s * PAD, sh / view.s * PAD);
        let (x0, y0, x1, y1) = if tint {
            (b.min_x, b.min_y, b.max_x, b.max_y)
        } else {
            (b.min_x.max(vx0 - pad_x), b.min_y.max(vy0 - pad_y), b.max_x.min(vx1 + pad_x), b.max_y.min(vy1 + pad_y))
        };
        // nothing of the pieces in view
        if !(x1 - x0 >= 1.0 && y1 - y0 >= 1.0) {
            return;
        }
        let mut k = if tint { 1.0 } else { view.pixels(ppp).min(1.0) };
        let area = (x1 - x0) * (y1 - y0) * k * k;
        let cap = if tint { TINT_AREA } else { MAX_AREA };
        if area > cap {
            k *= (cap / area).sqrt();
        }
        let long = (x1 - x0).max(y1 - y0) * k;
        if long > MAX_SIDE {
            k *= MAX_SIDE / long;
        }
        let w = ((x1 - x0) * k).ceil().max(1.0);
        let h = ((y1 - y0) * k).ceil().max(1.0);
        // data scale: halved while it stays at or above the output scale (html 1975)
        let mut ds = 1.0;
        while ds / 2.0 >= k && ds > 1e-4 {
            ds /= 2.0;
        }
        let pieces: Vec<(Piece, Arc<Scan>)> =
            sheet.pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p.clone(), Arc::clone(sheet.images.get(&p.id)?)))).collect();
        let ids: Vec<u32> = pieces.iter().map(|(p, _)| p.id).collect();
        self.cache.keep(&ids);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        let request = Request { pieces, settings: settings.clone(), x0, y0, w: w as u32, h: h as u32, k, ds, tint };
        let cache = Arc::clone(&self.cache);
        let turn = Arc::clone(&self.turn);
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.busy = true;
        self.coming = Some(Coming { sig: key.0, x0, y0, ww: w / k, wh: h / k, w: w as usize, h: h as usize });
        let ctx = ctx.clone();
        thread::spawn(move || {
            // a render that a newer request has stopped while it waited never starts
            let _turn = turn.lock().unwrap_or_else(|held| held.into_inner());
            let result = if cancel.load(Ordering::Relaxed) { Err(Stop::Cancelled) } else { preview::render(&request, &cache, &cancel) };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

/// Everything that changes the look except the view (html `finSig`): the settings the look depends on and
/// the visible pieces with image, pose and crop.
fn signature(sheet: &Sheet, s: &Settings, tint: bool) -> u64 {
    let round = |v: f64, m: f64| (v * m).round() as i64;
    let mut h = DefaultHasher::new();
    (sheet.frame.l, sheet.frame.t, sheet.frame.r, sheet.frame.b).hash(&mut h);
    (s.seam == Seam::Blend, round(s.blend_px, 100.0), s.level, round(s.level_pct, 100.0), s.gray, s.format == Format::Jpeg, s.clean, s.clean_colours, round(s.clean_boost, 100.0), crate::export::blur::enabled(s), tint)
        .hash(&mut h);
    for p in sheet.pieces.iter().filter(|p| p.visible) {
        let image = sheet.images.get(&p.id).map_or(0, |a| Arc::as_ptr(a) as usize);
        (p.id, image, round(p.x, 100.0), round(p.y, 100.0), round(p.rot, 1000.0), p.crop.l, p.crop.t, p.crop.r, p.crop.b).hash(&mut h);
    }
    h.finish()
}

/// Where the sheet sits on the stage and how big the stage is (html `viewSig`).
fn view_signature(v: View, stage: Rect) -> u64 {
    let mut h = DefaultHasher::new();
    ((v.x * 10.0).round() as i64, (v.y * 10.0).round() as i64, (v.s * 10_000.0).round() as i64, stage.width() as i32, stage.height() as i32).hash(&mut h);
    h.finish()
}
