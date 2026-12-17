//! Alignment on a worker thread (html `runBusy` 1750, buttons 1763-1790, `alignSeq` 4510). Each piece
//! is reported as soon as it is placed, so a cancel keeps what was finished.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::{egui, wgpu};

use super::gpu::Gpu;
use super::gray::Cache;
use super::joint::{solve, GLOBAL, LEVELS};
use super::one::{Fail, Found, Run, Searched};
use super::{near_anchors, overlap, Params};
use crate::autofix::arrange::{self, Stop};
use crate::autofix::flip;
use crate::finish;
use crate::io::decode::Scan;
use crate::model::frame::Frame;
use crate::model::piece::Piece;
use crate::seams::{self, gpu::Matcher};

/// What to align. The pieces are visible ones.
pub enum Task {
    /// One piece against the others.
    One(Box<Piece>, Vec<Piece>),
    /// All of them, in row and column order; the first one stays where it is.
    All(Vec<Piece>),
    /// Auto-Fix of the `targets`. `pieces` is the whole sheet, `grid` its rows, columns and overlap.
    /// `align`: then align all visible pieces.
    Auto { pieces: Vec<Piece>, targets: Vec<u32>, grid: (usize, usize, f64), align: bool },
}

pub enum Event {
    /// What the worker is doing now.
    Working(String),
    /// A new state of one piece.
    Placed { id: u32, x: f64, y: f64, rot: f64, score: Option<f64>, warn: bool },
    /// Auto-Fix has turned and placed the pieces.
    Arranged { pieces: Vec<Piece>, rows: usize, cols: usize, guess: bool },
    /// Auto-Fix has cropped the aligned pieces and checked which way is up. `turned`: the layout was upside down.
    /// `frame`: new canvas margins, when the borders were evened. `notes`: what the finishing steps did.
    Settled { pieces: Vec<Piece>, turned: bool, frame: Option<Frame>, notes: Vec<String> },
    /// The seam fit has bent a scan: this is its new image. The old one stays in the undo step.
    Reshaped { id: u32, scan: Arc<Scan> },
    /// A piece could not be placed.
    Failed(String),
    /// Time of the searches and seam fits, for the Align card. `gpu_error`: why the card was given up.
    Searched { line: String, gpu_error: Option<String> },
    /// The run is over. `fit`: show the whole layout.
    Done { cancelled: bool, fit: bool },
}

#[derive(Default)]
pub struct Aligner {
    rx: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
    /// The last `Working` line, shown in the Align card.
    pub doing: String,
    /// The graphics card of the window, for the search and the seam matching.
    pub card: Option<(wgpu::Device, wgpu::Queue)>,
    /// The card has failed: it is not used again until the next start.
    card_failed: bool,
    /// "Search: 1.2 s, GPU" and "Seams: ..." of the last run.
    pub searched: String,
}

impl Aligner {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.doing = "Cancelling\u{2026}".to_string();
    }

    pub fn start(&mut self, ctx: &egui::Context, task: Task, images: HashMap<u32, Arc<Scan>>, params: Params) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.doing = "Aligning\u{2026}".to_string();
        self.cancel.store(false, Ordering::Relaxed);
        let cancel = Arc::clone(&self.cancel);
        let ctx = ctx.clone();
        self.searched.clear();
        let card = self.card.clone().filter(|_| params.gpu && !self.card_failed);
        thread::spawn(move || {
            let send = |event: Event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            let say = |text: String| send(Event::Working(text));
            crate::diag::reset();
            let mut searched = Searched::default();
            let seam_card = card.clone();
            let gpu = card.and_then(|(device, queue)| Gpu::new(device, queue).map_err(|why| searched.gpu_error = Some(why)).ok());
            // no seam matcher on a card that already failed to build the search
            let matcher = seam_card
                .filter(|_| gpu.is_some())
                .and_then(|(device, queue)| Matcher::new(device, queue).map_err(|why| searched.gpu_error = Some(why)).ok());
            let mut run = Run {
                images: &images,
                params,
                cancel: &cancel,
                say: &say,
                cache: Cache::default(),
                no_polish: false,
                gpu,
                searched,
                seams: matcher,
                seam_time: Duration::ZERO,
            };
            let fit = matches!(task, Task::All(_) | Task::Auto { align: true, .. });
            let result = match task {
                Task::One(piece, others) => one(&mut run, *piece, &others, &send),
                Task::All(pieces) => all(&mut run, pieces, &[], false, &send).map(|_| ()),
                Task::Auto { pieces, targets, grid, align } => auto(&mut run, pieces, &targets, grid, align, &send),
            };
            let cancelled = result.is_err();
            let Searched { time, on_gpu, on_cpu, mut gpu_error } = run.searched;
            let mut parts = Vec::new();
            if on_gpu + on_cpu > 0 {
                let who = match (on_gpu, on_cpu) {
                    (_, 0) => "GPU",
                    (0, _) => "CPU",
                    _ => "GPU + CPU",
                };
                parts.push(format!("Search: {:.2} s, {who}", time.as_secs_f64()));
            }
            if !run.seam_time.is_zero() {
                let (batches, failed) = match run.seams {
                    Some(m) => (m.batches.get(), m.failed.into_inner()),
                    None => (0, None),
                };
                let who = match (batches, &failed) {
                    (0, _) => "CPU",
                    (_, None) => "GPU",
                    _ => "GPU + CPU",
                };
                parts.push(format!("Seams: {:.2} s, {who}", run.seam_time.as_secs_f64()));
                gpu_error = gpu_error.or(failed);
            }
            // the detail lines are not shown (user 2026-12-17); the timings stay in `diag` for later
            crate::diag::take();
            if !parts.is_empty() || gpu_error.is_some() {
                send(Event::Searched { line: parts.join("\n"), gpu_error });
            }
            send(Event::Done { cancelled, fit: fit && !cancelled });
        });
    }

    /// Events since the last call, oldest first.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(rx) = &self.rx else {
            return events;
        };
        let mut finished = false;
        loop {
            match rx.try_recv() {
                Ok(Event::Searched { line, gpu_error }) => {
                    self.searched = line;
                    if let Some(why) = gpu_error {
                        self.card_failed = true;
                        events.push(Event::Failed(format!("Graphics card stopped, the processor is used: {why}")));
                    }
                }
                Ok(event) => {
                    finished |= matches!(event, Event::Done { .. });
                    events.push(event);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            self.rx = None;
        }
        events
    }
}

/// The run was cancelled.
struct Cancelled;

fn label(p: &Piece) -> String {
    format!("R{}C{}", p.row + 1, p.col + 1)
}

fn placed(p: &Piece) -> Event {
    Event::Placed { id: p.id, x: p.x, y: p.y, rot: p.rot, score: p.score, warn: p.warn }
}

/// Html `report`: moves the piece when there is a result and marks the doubtful ones. True when placed.
fn report(p: &mut Piece, result: Result<Found, Fail>, send: &dyn Fn(Event)) -> Result<bool, Cancelled> {
    match result {
        Ok(found) => {
            (p.x, p.y, p.rot) = (found.x, found.y, found.rot);
            p.score = Some(found.score);
            p.warn = found.score < 0.6 || found.unsure;
            send(placed(p));
            Ok(true)
        }
        Err(Fail::Why(why)) => {
            p.warn = true;
            send(placed(p));
            send(Event::Failed(format!("{}: {why}. Align it by hand.", label(p))));
            Ok(false)
        }
        Err(Fail::Cancelled) => Err(Cancelled),
    }
}

fn one(run: &mut Run, mut piece: Piece, others: &[Piece], send: &dyn Fn(Event)) -> Result<(), Cancelled> {
    let anchors = near_anchors(&piece, others, run.params.range);
    let name = label(&piece);
    let result = run.align(&piece, &anchors, &name, false);
    if report(&mut piece, result, send)? && !anchors.is_empty() {
        // html 1755: pixel-exact seam fit of the placed piece against its neighbours
        let mut list = anchors;
        list.push(piece);
        let at = list.len() - 1;
        let stopped = fit_seams(run, &mut list, Some(at), send);
        if let Some(moved) = list.pop() {
            send(placed(&moved));
        }
        stopped.map_err(|_| Cancelled)?;
    }
    Ok(())
}

/// Html `seamStage`, timed.
fn fit_seams(run: &mut Run, list: &mut [Piece], only: Option<usize>, send: &dyn Fn(Event)) -> Result<(), seams::Stop> {
    let start = Instant::now();
    let emit = |id, scan| send(Event::Reshaped { id, scan });
    let out = seams::stage(list, only, run.images, run.cancel, run.say, run.params.reshape, run.seams.as_ref(), &emit);
    run.seam_time += start.elapsed();
    out
}

/// Html `runAutoAll` (4554) and "Auto-Fix selected" (4549): arrange first, then align from there.
fn auto(run: &mut Run, pieces: Vec<Piece>, targets: &[u32], grid: (usize, usize, f64), align: bool, send: &dyn Fn(Event)) -> Result<(), Cancelled> {
    let began = Instant::now();
    let done = match arrange::run(pieces, run.images, targets, align, grid, &run.params, run.cancel, run.say) {
        Ok(done) => done,
        Err(Stop::Cancelled) => return Err(Cancelled),
        Err(Stop::Why(why)) => {
            send(Event::Failed(why));
            return Ok(());
        }
    };
    let arranged = began.elapsed();
    send(Event::Arranged { pieces: done.pieces.clone(), rows: done.rows, cols: done.cols, guess: done.guess });
    let mut visible: Vec<Piece> = done.pieces.into_iter().filter(|p| p.visible).collect();
    if !align {
        return Ok(());
    }
    visible.sort_by_key(|p| (p.row, p.col));
    let aligning = Instant::now();
    if visible.len() > 1 {
        visible = all(run, visible, &done.matched, true, send)?;
    }
    crate::diag::note(format!("Time: Auto-Fix {:.2} s, align + seams {:.2} s", arranged.as_secs_f64(), aligning.elapsed().as_secs_f64()));
    // html 4566-4567: the crops that waited, then the upside-down check of the finished sheet
    for (id, cut) in done.later {
        if let Some(p) = visible.iter_mut().find(|p| p.id == id) {
            p.recrop(cut);
        }
    }
    let flipped = Instant::now();
    let turned = visible.len() >= 4 && flip::upside_down(&visible, run.images) && flip::turn_around(&mut visible);
    crate::diag::add(crate::diag::Slot::Flip, flipped.elapsed());
    let (frame, notes) = finishing(run, &mut visible);
    if run.cancel.load(Ordering::Relaxed) {
        return Err(Cancelled);
    }
    send(Event::Settled { pieces: visible, turned, frame, notes });
    Ok(())
}

/// Straightens the aligned picture and evens its borders, as far as both are switched on. A seam fit
/// may have bent scans by now: their first images are close enough to measure lines and writing on.
fn finishing(run: &Run, pieces: &mut [Piece]) -> (Option<Frame>, Vec<String>) {
    let mut notes = Vec::new();
    if run.params.straighten {
        (run.say)("Straightening\u{2026}".to_string());
        match finish::upright(pieces, run.images) {
            Ok(Some(degrees)) => {
                finish::turn(pieces, degrees);
                notes.push(finish::turned_text(degrees));
            }
            Ok(None) => {}
            Err(why) => notes.push(format!("Not straightened: {why}.")),
        }
    }
    let mut frame = None;
    if run.params.borders {
        if pieces.iter().any(|p| p.warn) {
            // a piece in the wrong place would give the wrong borders
            notes.push("Borders not evened: check the seams first, then press Even borders.".to_string());
        } else {
            (run.say)("Evening the borders\u{2026}".to_string());
            match finish::even_borders(pieces, run.images) {
                Ok((found, _)) => frame = Some(found),
                Err(why) => notes.push(format!("Borders not evened: {why}.")),
            }
        }
    }
    (frame, notes)
}

/// `matched`: pieces that may start from the place they have now. `auto`: part of Auto-Fix & Align,
/// where the fast start and the global solve (html `opt.fast`, `opt.global`) may apply. Returns all
/// the pieces as they lie at the end.
fn all(run: &mut Run, mut pieces: Vec<Piece>, matched: &[u32], auto: bool, send: &dyn Fn(Event)) -> Result<Vec<Piece>, Cancelled> {
    if pieces.is_empty() {
        return Ok(pieces);
    }
    // 3 or more pieces: the per-piece polish is left to one joint solve (html `glob`)
    let glob = auto && run.params.global && pieces.len() >= 3;
    for p in &mut pieces {
        p.score = None;
        p.warn = false;
        send(placed(p));
    }
    let mut done = vec![pieces.remove(0)];
    let mut unplaced = Vec::new();
    run.no_polish = glob;
    // always the piece that overlaps the placed ones most
    while !pieces.is_empty() {
        let (mut at, mut most) = (0, -1.0);
        for (i, p) in pieces.iter().enumerate() {
            let shared: f64 = done.iter().map(|d| overlap(p, d)).sum();
            if shared > most {
                (at, most) = (i, shared);
            }
        }
        let mut piece = pieces.remove(at);
        let anchors = near_anchors(&piece, &done, run.params.range);
        let name = label(&piece);
        let fast = auto && run.params.fast_start && matched.contains(&piece.id);
        let result = if fast { run.align_fast(&piece, &anchors, &name) } else { run.align(&piece, &anchors, &name, false) };
        if report(&mut piece, result, send)? {
            done.push(piece);
        } else {
            unplaced.push(piece);
        }
    }
    run.no_polish = false;
    let mut joined = false;
    if glob && done.len() >= 3 {
        joined = joint(run, &mut done, send, true)?;
    }
    if glob && !joined {
        // the pieces have not been polished yet: the per-piece way
        refine(run, &mut done, 1, send)?;
    } else if !glob && done.len() >= 3 {
        refine(run, &mut done, 2, send)?;
        joint(run, &mut done, send, false)?;
    }
    // html 4546: pixel-exact seams, each piece against the ones placed before it
    if done.len() >= 2 {
        let stopped = fit_seams(run, &mut done, None, send);
        for p in &done[1..] {
            send(placed(p));
        }
        stopped.map_err(|_| Cancelled)?;
    }
    done.append(&mut unplaced);
    Ok(done)
}

/// Html `refineAll`: once more round the current place, now against every neighbour (at least `min`
/// of them); kept unless clearly worse.
fn refine(run: &mut Run, done: &mut [Piece], min: usize, send: &dyn Fn(Event)) -> Result<(), Cancelled> {
    for i in 1..done.len() {
        let others: Vec<Piece> = done.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, p)| p.clone()).collect();
        let anchors = near_anchors(&done[i], &others, run.params.range);
        if anchors.len() < min {
            continue;
        }
        let name = format!("{} (refine)", label(&done[i]));
        match run.align(&done[i], &anchors, &name, true) {
            Ok(found) if found.score >= done[i].score.unwrap_or(0.0) - 0.02 => {
                report(&mut done[i], Ok(found), send)?;
            }
            Err(Fail::Cancelled) => return Err(Cancelled),
            _ => {}
        }
    }
    Ok(())
}

/// Html `jointPolish` (4544, global 4536): all placed pieces move together, the first stays. Kept only
/// when it clearly fits better; a cancel keeps what came before. True when kept. `global`: the longer
/// level list of the global solve.
fn joint(run: &mut Run, done: &mut [Piece], send: &dyn Fn(Event), global: bool) -> Result<bool, Cancelled> {
    if !(3..=12).contains(&done.len()) {
        return Ok(false);
    }
    let (text, levels) = if global { ("Global sub-pixel solve", &GLOBAL[..]) } else { ("Joint sub-pixel polish", &LEVELS[..]) };
    (run.say)(text.to_string());
    let began = Instant::now();
    let solved = solve(run, done, levels);
    crate::diag::note(format!("{text}: {:.2} s", began.elapsed().as_secs_f64()));
    match solved {
        Ok(Some(poses)) => {
            for (p, pose) in done.iter_mut().zip(poses).skip(1) {
                (p.x, p.y, p.rot) = (pose.x, pose.y, pose.th.to_degrees());
                send(placed(p));
            }
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(Fail::Cancelled) => Err(Cancelled),
        Err(Fail::Why(why)) => {
            send(Event::Failed(format!("{} skipped: {why}.", if global { "Global solve" } else { "Joint polish" })));
            Ok(false)
        }
    }
}
