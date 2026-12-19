//! The export on a worker thread: stitch, encode, ask where to save, write (html `runExport` 2200,
//! `finishExport` 2162). The window stays alive and Esc or the Cancel button stops it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use eframe::egui;

use super::blur;
use super::clean;
use super::compose::{self, Scene, Stop};
use super::encode::{self, Picture};
use super::estimate::Sizes;
use super::join_run;
use super::pdf;
use super::plan::{self, Format, Plan, Seam, Settings};
use super::units;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

pub enum Event {
    /// What the worker is doing now.
    Working(String),
    /// The export is over. `bad`: something the user should fix. `saved`: a file was written.
    Done { text: String, bad: bool, saved: bool },
}

pub struct Exporter {
    rx: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
    /// The last `Working` line, shown on the busy overlay.
    pub doing: String,
}

impl Exporter {
    pub fn new() -> Self {
        Self { rx: None, cancel: Arc::new(AtomicBool::new(false)), doing: String::new() }
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Asks the running export to stop.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Asked to stop, not stopped yet.
    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Starts an export of these visible pieces (drawing order). `folder` is where the save dialog opens.
    pub fn start(&mut self, ctx: &egui::Context, pieces: Vec<(Piece, Arc<Scan>)>, plan: Plan, settings: Settings, folder: Option<PathBuf>, as_pdf: bool, estimate: Option<Sizes>) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.cancel.store(false, Ordering::Relaxed);
        self.doing = "Preparing export\u{2026}".to_string();
        let cancel = Arc::clone(&self.cancel);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let send = |event: Event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            let end = match export(&send, &cancel, &pieces, &plan, &settings, folder.as_deref(), as_pdf, estimate) {
                Ok(text) => Event::Done { text: text.0, bad: text.1, saved: true },
                Err(Stop::Cancelled) => Event::Done { text: "Export cancelled.".to_string(), bad: false, saved: false },
                Err(Stop::Failed(text)) => Event::Done { text, bad: true, saved: false },
            };
            send(end);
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
                Ok(event) => {
                    if let Event::Working(text) = &event {
                        self.doing.clone_from(text);
                    }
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

/// Writes `data` to a side file next to `path`, then moves it over `path`: a full disk or a stop in the
/// middle of the write never leaves a cut file in place of an older one.
pub(super) fn save(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut side = path.as_os_str().to_owned();
    side.push(".tmp");
    let side = PathBuf::from(side);
    let result = std::fs::write(&side, data).and_then(|()| std::fs::rename(&side, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&side);
    }
    result
}

/// Size in MB with one decimal (html `mb`).
pub(super) fn mb(bytes: usize) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

/// Returns the line to show (text, bad) once the file is written.
fn export(
    send: &dyn Fn(Event),
    cancel: &AtomicBool,
    pieces: &[(Piece, Arc<Scan>)],
    plan: &Plan,
    s: &Settings,
    folder: Option<&Path>,
    as_pdf: bool,
    estimate: Option<Sizes>,
) -> Result<(String, bool), Stop> {
    let say = |text: String| send(Event::Working(text));
    // Side by side (design D69): each continuation pair is its own image, unless the user wants one image of all
    if s.butt && !s.one_image {
        let groups = units::groups(pieces);
        if groups.iter().any(|g| g.len() > 1) {
            return units::export_units(&say, cancel, pieces, &groups, s, folder, as_pdf);
        }
    }
    let r = render(&say, cancel, pieces, plan, s, estimate)?;
    finish(&say, cancel, &r.plan, s, folder, as_pdf, r.data, r.ext, r.notes)
}

/// The encoded picture of these pieces, not saved yet.
pub(super) struct Rendered {
    pub data: Vec<u8>,
    /// `png` or `jpg`.
    pub ext: &'static str,
    /// The size of the picture (the joined size for the lossless join).
    pub plan: Plan,
    pub notes: Notes,
}

/// Stitches (or joins) the pieces and encodes the picture.
pub(super) fn render(say: &dyn Fn(String), cancel: &AtomicBool, pieces: &[(Piece, Arc<Scan>)], plan: &Plan, s: &Settings, estimate: Option<Sizes>) -> Result<Rendered, Stop> {
    // Side by side (design D57): JPEG scans are joined as they are, PNG scans go out as PNG, pixel for pixel
    let joined = if s.butt { join_run::run(pieces, say)? } else { None };
    if let Some(j) = joined {
        let notes = Notes { msg: j.text, bad: false, blur: String::new(), estimate: None, first_quality: false, timing: None };
        // the size of the joined picture, not the sheet's rounded box
        return Ok(Rendered { data: j.data, ext: "jpg", plan: Plan { w: j.w, h: j.h, ..*plan }, notes });
    }
    let forced;
    let s = if s.butt && s.format != Format::Png {
        forced = Settings { format: Format::Png, ..s.clone() };
        &forced
    } else {
        s
    };
    let started = Instant::now();
    let (rgb, blur_text) = {
        let mut layers = compose::layers(pieces, plan, s.level.then_some(s.level_pct), cancel, say)?;
        if blur::enabled(s) && layers.len() > 1 {
            say("Checking sharpness of the overlaps\u{2026}".to_string());
        }
        let names: Vec<String> = pieces.iter().map(|(p, _)| format!("R{}C{}", p.row + 1, p.col + 1)).collect();
        let report = blur::for_settings(&mut layers, plan.w as usize, plan.h as usize, s, plan.sc, cancel);
        let blur_text = report.map(|r| blur::sentence(&r, &names)).unwrap_or_default();
        let scene = Scene { w: plan.w as usize, h: plan.h as usize, layers: &layers, seam: s.seam, blend: s.blend_px.max(0.0) * plan.sc };
        let verb = if s.seam == Seam::Blend { "Blending seams" } else { "Drawing" };
        let rgb = scene.render(cancel, &|done, all| say(format!("{verb}\u{2026} {} %", done * 100 / all.max(1))))?;
        (rgb, blur_text)
    };
    let rendered = started.elapsed().as_secs_f64();
    let pic = if s.gray {
        let gray = compose::to_gray(&rgb)?;
        // the colour copy goes now, not after the encode
        drop(rgb);
        Picture { w: plan.w, h: plan.h, gray: true, data: gray }
    } else {
        Picture { w: plan.w, h: plan.h, gray: false, data: rgb }
    };

    // the resolution written into the file is the field times the output size (html 2163)
    let dpi = s.dpi * plan.sc;
    let max = (s.max_mb.max(1.0) * 1_048_576.0) as usize;
    let encoding = Instant::now();
    let mut msg = String::new();
    let mut bad = false;
    let mut chosen: Option<(Vec<u8>, &'static str)> = None;
    // the estimate is for the JPEG at the first quality only
    let mut first_quality = true;
    if s.format != Format::Jpeg {
        // Clean scan noise: paper white, palette PNG (colour only, html 2095-2100)
        let palette = if s.clean && s.clean_applies() {
            say("Cleaning scan palette\u{2026}".to_string());
            Some(clean::build(&pic.data, usize::from(s.clean_colours), s.clean_boost, cancel)?)
        } else {
            None
        };
        say("Encoding PNG\u{2026}".to_string());
        // html 2167: `Encoding PNG… N %`
        let percent = |p: usize| say(format!("Encoding PNG\u{2026} {p} %"));
        let watch = encode::Watch { cancel, say: &percent };
        let png = match &palette {
            Some(pal) => {
                let index = pal.map(&pic.data).map_err(Stop::Failed)?;
                encode::png_indexed(pic.w, pic.h, &index, &pal.plte, dpi, Some(&watch))?
            }
            None => encode::png(&pic, dpi, Some(&watch))?,
        };
        // a JPEG side is limited to 65535 px: Auto keeps the PNG then, with the limit line
        let jpeg_ok = pic.w <= 65535 && pic.h <= 65535;
        if s.format == Format::Png || png.len() <= max || !jpeg_ok {
            if png.len() > max {
                msg = if jpeg_ok || s.format == Format::Png {
                    format!("Over your {} MB limit: use Auto, Grayscale or a smaller output size.", mb(max))
                } else {
                    format!("Over your {} MB limit: a JPEG can not be this large, so the PNG was kept. Use a smaller output size.", mb(max))
                };
                bad = true;
            }
            chosen = Some((png, "png"));
        } else {
            msg = format!("PNG would be {} MB, so it was saved as JPEG", mb(png.len()));
        }
    }
    let (data, ext) = match chosen {
        Some(done) => done,
        None => {
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            say("Finding the best JPEG quality\u{2026}".to_string());
            let fit = encode::jpeg_fit(&pic, max, dpi, cancel, say)?;
            if msg.is_empty() {
                msg = "Saved as JPEG".to_string();
            }
            first_quality = fit.quality == encode::Q_BEST;
            msg.push_str(&format!(" at {} % quality.", fit.quality));
            if fit.over {
                msg.push_str(&format!(" Still over the {} MB limit: choose a smaller output size.", mb(max)));
                bad = true;
            }
            (fit.data, "jpg")
        }
    };
    let encoded = encoding.elapsed().as_secs_f64();
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    let notes = Notes { msg, bad, blur: blur_text, estimate, first_quality, timing: Some((rendered, encoded)) };
    Ok(Rendered { data, ext, plan: *plan, notes })
}

/// What the export tells the user besides the file.
pub(super) struct Notes {
    pub msg: String,
    pub bad: bool,
    blur: String,
    estimate: Option<Sizes>,
    first_quality: bool,
    /// Seconds to render and to encode (not for the lossless join).
    timing: Option<(f64, f64)>,
}

/// From the encoded bytes to the saved file: PDF wrap, save dialog, write, the status line.
fn finish(say: &dyn Fn(String), cancel: &AtomicBool, plan: &Plan, s: &Settings, folder: Option<&Path>, as_pdf: bool, data: Vec<u8>, ext: &str, notes: Notes) -> Result<(String, bool), Stop> {
    let Notes { msg, bad, blur: blur_text, estimate, first_quality, timing } = notes;
    // the resolution written into the file is the field times the output size (html 2163)
    let dpi = s.dpi * plan.sc;
    // PDF: the encoded bytes go in as they are (html 2185)
    let embedded = data.len();
    let (data, out_ext) = if as_pdf {
        say("Building PDF\u{2026}".to_string());
        (pdf::wrap(&data, ext == "png", plan.w, plan.h, dpi).map_err(Stop::Failed)?, "pdf")
    } else {
        (data, ext)
    };

    // where to save: the folder of the scans, the name from the field (design D5)
    let file = format!("{}.{out_ext}", plan::safe_filename(&s.name));
    say("Choose where to save the image.".to_string());
    let kind = match out_ext {
        "png" => "PNG image",
        "pdf" => "PDF document",
        _ => "JPEG image",
    };
    let mut dialog = rfd::FileDialog::new().set_title("Save the stitched image").set_file_name(file.clone()).add_filter(kind, &[out_ext]);
    if let Some(dir) = folder {
        dialog = dialog.set_directory(dir);
    }
    let path = dialog.save_file().ok_or(Stop::Cancelled)?;
    // the window stays usable behind the dialog: Cancel or Esc pressed there still counts
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    save(&path, &data).map_err(|e| Stop::Failed(format!("Can't save \"{}\". {e}", path.display())))?;

    let saved = path.file_name().map_or(file, |n| n.to_string_lossy().into_owned());
    let mut text = format!("{saved}: {} MB, {} \u{d7} {} px.", mb(data.len()), plan.w, plan.h);
    if as_pdf {
        text.push_str(&format!(" {} embedded as is ({} MB), not re-compressed.", ext.to_uppercase(), mb(embedded)));
    }
    if !msg.is_empty() {
        text.push(' ');
        text.push_str(msg.trim());
    }
    if !blur_text.is_empty() {
        text.push(' ');
        text.push_str(&blur_text);
    }
    if let Some(e) = estimate {
        let (r, comparable) = if ext == "png" { (e.png, true) } else { (e.jpeg, first_quality) };
        if comparable {
            text.push_str(&format!(" Estimate was {} MB ({} to {}), the file is {} MB.", mb(r.mid()), mb(r.low), mb(r.high), mb(embedded)));
        }
    }
    if let Some((rendered, encoded)) = timing {
        text.push_str(&format!(" Rendered in {rendered:.1} s, encoded in {encoded:.1} s."));
    }
    Ok((text, bad))
}
