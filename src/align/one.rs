//! Aligns one piece to fixed ones (html `alignOne` 1623).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::gpu::{self, Gpu};
use super::gray::Cache;
use super::search::{self, Anchor, Candidate, Window};
use super::{long_side, polish, Params, Pose, THIN_FULL_SHARE, THIN_MIN_SHARE};
use crate::seams;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Peaks of the first pass that are refined.
const TOP: usize = 5;

/// What one run of the aligner shares.
pub struct Run<'a> {
    pub images: &'a HashMap<u32, Arc<Scan>>,
    pub params: Params,
    pub cancel: &'a AtomicBool,
    pub say: &'a dyn Fn(String),
    pub cache: Cache,
    /// Leave out the sub-pixel polish of each piece: one joint solve of all pieces does it (html `noPolish`).
    pub no_polish: bool,
    /// The graphics card, while it is wanted and has not failed.
    pub gpu: Option<Gpu>,
    pub searched: Searched,
    /// The graphics card for the seam matching.
    pub seams: Option<seams::gpu::Matcher>,
}

/// What the searches of a run say about the graphics card.
#[derive(Default)]
pub struct Searched {
    /// Why the card was given up.
    pub gpu_error: Option<String>,
}

/// Where the piece belongs.
pub struct Found {
    pub x: f64,
    pub y: f64,
    /// Degrees.
    pub rot: f64,
    pub score: f64,
    /// A clearly different place scored almost as well: repeating content, check by hand.
    pub unsure: bool,
    /// Found by the edge match (thin overlap mode), not by a strip.
    pub edge: bool,
}

pub enum Fail {
    Cancelled,
    /// Why there is no result.
    Why(String),
}

/// One pass of the search.
struct Level {
    /// Grey pixels per layout pixel.
    f: f64,
    /// Samples wanted.
    cap: usize,
    /// Search half width: in layout pixels for the first pass, else in grey pixels of the pass before.
    window: f64,
    tilt: f64,
    step: f64,
}

fn levels(longest: f64, range: f64, tilt: f64, thin: bool) -> Vec<Level> {
    let f = |side: f64| (side / longest).min(1.0);
    let wide = tilt > 2.5;
    // a strip of a few millimetres is only a pixel or two wide on the 256 px first pass: thin mode starts finer
    let (first, cap) = if thin { (1800.0, 80_000) } else { (256.0, 12_000) };
    let mut list = vec![Level {
        f: f(first),
        cap,
        window: range * longest,
        tilt: if wide { tilt } else { 0.0 },
        step: if wide { (tilt / 2.0).max(2.0) } else { 0.0 },
    }];
    let finer = [
        Level { f: f(768.0), cap: 30_000, window: 3.5, tilt, step: 0.25 },
        Level { f: f(1800.0), cap: 80_000, window: 3.0, tilt: tilt.min(0.3), step: 0.1 },
        Level { f: f(3600.0), cap: 250_000, window: 3.0, tilt: tilt.min(0.1), step: 0.04 },
    ];
    // small scans skip the passes that would not be finer
    for level in finer {
        if level.f >= list[list.len() - 1].f * 1.2 {
            list.push(level);
        }
    }
    if list.len() == 1 && tilt > 0.0 {
        list.push(Level { f: list[0].f, cap: 30_000, window: 3.5, tilt, step: 0.25 });
    }
    list
}

impl Run<'_> {
    fn scan(&self, p: &Piece) -> Result<Arc<Scan>, Fail> {
        self.images.get(&p.id).map(Arc::clone).ok_or_else(|| Fail::Why("the scan is missing".to_string()))
    }

    fn check(&self) -> Result<(), Fail> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        Ok(())
    }

    fn anchors(&mut self, pieces: &[Piece], f: f64) -> Result<Vec<Anchor>, Fail> {
        let mut list = Vec::with_capacity(pieces.len());
        for p in pieces {
            self.check()?;
            let scan = self.scan(p)?;
            list.push(Anchor::new(p, self.cache.gray(p, &scan, f)));
        }
        Ok(list)
    }

    /// One pass round `centre`. `previous` is the scale of the pass before (none for the first).
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        b: &Piece,
        pieces: &[Piece],
        level: &Level,
        previous: Option<f64>,
        longest: f64,
        tilt: f64,
        centre: Pose,
        grid: bool,
    ) -> Result<(Candidate, Option<search::Grid>), Fail> {
        let f = level.f;
        let window = previous.map_or(level.window, |p| level.window / p);
        let step = 1.0 / f;
        let margin = window + 0.71 * longest * tilt.max(0.5).to_radians().sin() + 2.0 / f;
        let scan = self.scan(b)?;
        let gray = self.cache.gray(b, &scan, f);
        let anchors = self.anchors(pieces, f)?;
        let nothing = || Fail::Why("no usable overlap in the search range (or the overlap is blank)".to_string());
        let samples = search::build_samples(b, centre, &gray, &anchors, margin, level.cap).ok_or_else(nothing)?;
        if samples.u.len() < 50 {
            return Err(nothing());
        }
        let angles = search::angle_list(level.tilt, level.step);
        // what share of the piece the overlap must hold, and from where it counts fully
        let share = if self.params.thin { (THIN_MIN_SHARE, THIN_FULL_SHARE) } else { (0.015, 0.06) };
        let window = Window {
            samples: &samples,
            anchors: &anchors,
            centre,
            window,
            step,
            angles: &angles,
            min_n: share.0 * samples.piece_n,
            ref_n: share.1 * samples.piece_n,
        };
        self.run_search(&window, grid)
    }

    /// One search, on the card when it can, else on all processor cores.
    fn run_search(&mut self, window: &Window, grid: bool) -> Result<(Candidate, Option<search::Grid>), Fail> {
        if let Some(card) = &self.gpu {
            match search::run_gpu(window, grid, card, self.cancel) {
                Ok(found) => return Ok(found),
                Err(gpu::Stop::Cancelled) => return Err(Fail::Cancelled),
                Err(gpu::Stop::TooBig) => {}
                Err(gpu::Stop::Failed(why)) => {
                    self.searched.gpu_error = Some(why);
                    self.gpu = None;
                }
            }
        }
        search::run(window, grid, self.cancel).ok_or(Fail::Cancelled)
    }

    /// Finds where `b` fits against `anchors`. `refine` skips the wide first pass and starts round
    /// the place the piece has now. Nothing is changed here.
    pub fn align(&mut self, b: &Piece, anchors: &[Piece], label: &str, refine: bool) -> Result<Found, Fail> {
        self.search(b, anchors, label, refine, false)
    }

    /// As `align`, for a piece that Auto-Fix has already put on its overlap: the narrow search first,
    /// and the full one when that is not clearly confirmed (html `opts.fast`).
    pub fn align_fast(&mut self, b: &Piece, anchors: &[Piece], label: &str) -> Result<Found, Fail> {
        match self.search(b, anchors, label, false, true) {
            Err(Fail::Why(_)) => self.search(b, anchors, label, false, false),
            other => other,
        }
    }

    fn search(&mut self, b: &Piece, anchors: &[Piece], label: &str, refine: bool, fast: bool) -> Result<Found, Fail> {
        let longest = anchors.iter().map(long_side).fold(long_side(b), f64::max);
        let tilt = if self.params.rotate { self.params.max_tilt.max(0.0) } else { 0.0 };
        let list = levels(longest, self.params.reach(), tilt, self.params.thin);
        let none = || Fail::Why("no usable overlap in the search range (or the overlap is blank)".to_string());
        let start = Pose { x: b.x, y: b.y, th: b.rot.to_radians() };
        let fast = fast && list.len() > 1;
        let from = if refine || fast { 1.min(list.len() - 1) } else { 0 };
        let mut found = if from == 0 {
            (self.say)(format!("{label} \u{b7} pass 1 of {}", list.len()));
            let (_, grid) = self.pass(b, anchors, &list[0], None, longest, tilt, start, true)?;
            grid.map_or_else(Vec::new, |g| search::top_peaks(&g, TOP, 1.0 / list[0].f, start))
        } else {
            vec![Candidate { pose: start, score: -1.0 }]
        };
        if found.is_empty() {
            return Err(none());
        }
        for li in from.max(1)..list.len() {
            let more = if found.len() > 1 { format!(" \u{b7} {} candidates", found.len()) } else { String::new() };
            (self.say)(format!("{label} \u{b7} pass {} of {}{more}", li + 1, list.len()));
            let mut kept = Vec::with_capacity(found.len());
            for c in &found {
                let (best, _) = self.pass(b, anchors, &list[li], Some(list[li - 1].f), longest, tilt, c.pose, false)?;
                if best.score >= -1.0 {
                    kept.push(best);
                }
            }
            if kept.is_empty() {
                return Err(none());
            }
            if li == 1 && kept.len() > 1 {
                let top = kept.iter().map(|c| c.score).fold(f64::MIN, f64::max);
                kept.retain(|c| c.score >= 0.8 * top);
            }
            kept.sort_by(|a, b| b.score.total_cmp(&a.score));
            found = kept;
        }
        // the 0.8 filter keeps nothing when every score is negative
        if found.is_empty() {
            return Err(none());
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        if fast {
            // good score, and a result well inside the narrow window
            let c = found[0];
            let reach = 0.8 * list[1].window / list[0].f;
            let turned = (c.pose.th - start.th).to_degrees().abs();
            if c.score < 0.6 || (c.pose.x - start.x).hypot(c.pose.y - start.y) > reach || (tilt > 0.0 && turned > 0.8 * tilt) {
                return Err(Fail::Why("the fast start was not confirmed".to_string()));
            }
        }

        let mut best = found[0];
        if !self.no_polish {
            // the search resolves whole grid steps only: polish the winner
            (self.say)(format!("{label} \u{b7} sub-pixel polish"));
            let coarse = (3200.0 / longest).min(1.0);
            let finest = list[list.len() - 1].f;
            let f = if finest >= coarse && finest <= (3600.0 / longest).min(1.0) + 1e-9 { finest } else { coarse };
            let own = self.scan(b)?;
            let mut scans = Vec::with_capacity(anchors.len());
            for p in anchors {
                scans.push(self.scan(p)?);
            }
            let pairs: Vec<(&Piece, &Scan)> = anchors.iter().zip(&scans).map(|(p, s)| (p, s.as_ref())).collect();
            let views = self.anchors(anchors, f)?;
            if let Some(pose) = polish::run(&mut self.cache, (b, own.as_ref()), &pairs, &views, best.pose, f) {
                best.pose = pose;
            }
            self.check()?;
        }

        let apart = 2.0 / list[0].f;
        let other = found.iter().skip(1).find(|c| (c.pose.x - best.pose.x).hypot(c.pose.y - best.pose.y) >= apart);
        let unsure = other.is_some_and(|c| best.score > 0.0 && c.score / best.score >= 0.9);
        if best.score < 0.3 {
            return Err(Fail::Why(format!("no reliable match (score {:.2})", best.score)));
        }
        Ok(Found { x: best.pose.x, y: best.pose.y, rot: best.pose.th.to_degrees(), score: best.score, unsure, edge: false })
    }
}
