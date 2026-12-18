//! `settings.txt` in the program folder (design D46): the Export and Align card values that differ from the defaults.
//! One `name = value` line each. Lines that are not understood are skipped. Not saved: file name, gridlines, card state.

use crate::align::Params;
use crate::config;
use crate::export::plan::{Format, Seam, Settings, BOOSTS, COLOURS, SCALES};
use crate::ui::align_card::RANGES;

const FILE: &str = "settings.txt";

fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-9
}

fn push(text: &mut String, name: &str, value: impl std::fmt::Display) {
    text.push_str(&format!("{name} = {value}\n"));
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Auto => "auto",
        Format::Png => "png",
        Format::Jpeg => "jpeg",
    }
}

fn seam_name(s: Seam) -> &'static str {
    match s {
        Seam::Blend => "blend",
        Seam::Top => "top",
    }
}

/// The `settings.txt` text: one line per changed value, empty when every value is the default.
pub fn to_text(s: &Settings, p: &Params) -> String {
    let (ds, dp) = (Settings::new(), Params::default());
    let mut t = String::new();
    if differs(s.scale, ds.scale) {
        push(&mut t, "scale", s.scale);
    }
    if s.gray != ds.gray {
        push(&mut t, "gray", s.gray);
    }
    if s.format != ds.format {
        push(&mut t, "format", format_name(s.format));
    }
    if s.seam != ds.seam {
        push(&mut t, "seam", seam_name(s.seam));
    }
    if s.blur != ds.blur {
        push(&mut t, "blur", s.blur);
    }
    if s.one_image != ds.one_image {
        push(&mut t, "one_image", s.one_image);
    }
    if differs(s.blend_px, ds.blend_px) {
        push(&mut t, "blend_px", s.blend_px);
    }
    if s.dpi_typed && differs(s.dpi, ds.dpi) {
        push(&mut t, "dpi", s.dpi);
    }
    if differs(s.max_mb, ds.max_mb) {
        push(&mut t, "max_mb", s.max_mb);
    }
    if s.level != ds.level {
        push(&mut t, "level", s.level);
    }
    if differs(s.level_pct, ds.level_pct) {
        push(&mut t, "level_pct", s.level_pct);
    }
    if s.clean != ds.clean {
        push(&mut t, "clean", s.clean);
    }
    if s.clean_colours != ds.clean_colours {
        push(&mut t, "clean_colours", s.clean_colours);
    }
    if differs(s.clean_boost, ds.clean_boost) {
        push(&mut t, "clean_boost", s.clean_boost);
    }
    if p.rotate != dp.rotate {
        push(&mut t, "rotate", p.rotate);
    }
    if differs(p.max_tilt, dp.max_tilt) {
        push(&mut t, "max_tilt", p.max_tilt);
    }
    if differs(p.range, dp.range) {
        push(&mut t, "range", p.range);
    }
    if p.auto_load != dp.auto_load {
        push(&mut t, "auto_load", p.auto_load);
    }
    if p.straighten != dp.straighten {
        push(&mut t, "straighten", p.straighten);
    }
    if p.reshape != dp.reshape {
        push(&mut t, "reshape", p.reshape);
    }
    if p.fast_start != dp.fast_start {
        push(&mut t, "fast_start", p.fast_start);
    }
    if p.global != dp.global {
        push(&mut t, "global", p.global);
    }
    if p.gpu != dp.gpu {
        push(&mut t, "gpu", p.gpu);
    }
    if p.butt != dp.butt {
        push(&mut t, "butt", p.butt);
    }
    if !t.is_empty() {
        t.insert_str(0, "# Scan Stitcher settings. Only values that differ from the defaults are listed.\n");
    }
    t
}

fn flag(v: &str) -> Option<bool> {
    match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn number(v: &str) -> Option<f64> {
    v.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The value of a drop-down: only the listed ones are allowed.
fn listed(v: &str, values: impl Iterator<Item = f64>) -> Option<f64> {
    let n = number(v)?;
    values.into_iter().find(|x| !differs(*x, n))
}

/// Reads the text into the two settings. A value that is not allowed (out of range, not in the drop-down) is skipped.
pub fn apply(text: &str, s: &mut Settings, p: &mut Params) {
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let (name, v) = (name.trim().to_ascii_lowercase(), value.trim().to_ascii_lowercase());
        match name.as_str() {
            "scale" => s.scale = listed(&v, SCALES.iter().map(|x| x.0)).unwrap_or(s.scale),
            "gray" => s.gray = flag(&v).unwrap_or(s.gray),
            "format" => match v.as_str() {
                "auto" => s.format = Format::Auto,
                "png" => s.format = Format::Png,
                "jpeg" => s.format = Format::Jpeg,
                _ => {}
            },
            "seam" => match v.as_str() {
                "blend" => s.seam = Seam::Blend,
                "top" => s.seam = Seam::Top,
                _ => {}
            },
            "blur" => s.blur = flag(&v).unwrap_or(s.blur),
            "one_image" => s.one_image = flag(&v).unwrap_or(s.one_image),
            "blend_px" => s.blend_px = number(&v).map_or(s.blend_px, |n| n.clamp(0.0, 400.0)),
            "dpi" => {
                if let Some(n) = number(&v) {
                    s.dpi = n.clamp(30.0, 2400.0);
                    s.dpi_typed = true;
                }
            }
            "max_mb" => s.max_mb = number(&v).map_or(s.max_mb, |n| n.clamp(1.0, 100_000.0)),
            "level" => s.level = flag(&v).unwrap_or(s.level),
            "level_pct" => s.level_pct = number(&v).map_or(s.level_pct, |n| n.clamp(0.0, 100.0)),
            "clean" => s.clean = flag(&v).unwrap_or(s.clean),
            "clean_colours" => {
                if let Some(n) = listed(&v, COLOURS.iter().map(|x| f64::from(x.0))) {
                    s.clean_colours = n as u16;
                }
            }
            "clean_boost" => s.clean_boost = listed(&v, BOOSTS.iter().map(|x| x.0)).unwrap_or(s.clean_boost),
            "rotate" => p.rotate = flag(&v).unwrap_or(p.rotate),
            "max_tilt" => p.max_tilt = number(&v).map_or(p.max_tilt, |n| n.clamp(0.0, 10.0)),
            "range" => p.range = listed(&v, RANGES.iter().map(|x| x.0)).unwrap_or(p.range),
            "auto_load" => p.auto_load = flag(&v).unwrap_or(p.auto_load),
            "straighten" => p.straighten = flag(&v).unwrap_or(p.straighten),
            "reshape" => p.reshape = flag(&v).unwrap_or(p.reshape),
            "fast_start" => p.fast_start = flag(&v).unwrap_or(p.fast_start),
            "global" => p.global = flag(&v).unwrap_or(p.global),
            "gpu" => p.gpu = flag(&v).unwrap_or(p.gpu),
            "butt" => p.butt = flag(&v).unwrap_or(p.butt),
            _ => {}
        }
    }
}

/// Reads `settings.txt` (none or unreadable: the defaults).
pub fn load() -> (Settings, Params) {
    let (mut s, mut p) = (Settings::new(), Params::default());
    apply(&config::read(FILE).unwrap_or_default(), &mut s, &mut p);
    (s, p)
}

/// Keeps `settings.txt` equal to the two settings. Compares each frame without allocating; builds the text only
/// when a value changed.
pub struct Saver {
    seen: (Settings, Params),
    text: String,
}

impl Saver {
    pub fn new(s: &Settings, p: &Params) -> Self {
        Self { seen: (s.clone(), *p), text: to_text(s, p) }
    }

    /// Some value differs from the defaults.
    pub fn changed(&self) -> bool {
        !self.text.is_empty()
    }

    /// Call every frame. Writes (or removes) the file when the text changed. `Err`: why it could not be written.
    pub fn sync(&mut self, s: &Settings, p: &Params) -> Result<(), String> {
        if *s == self.seen.0 && *p == self.seen.1 {
            return Ok(());
        }
        self.seen = (s.clone(), *p);
        let text = to_text(s, p);
        if text == self.text {
            return Ok(());
        }
        self.text = text;
        config::write(FILE, &self.text)
    }
}
