//! Export settings and the size of the output (html 2036-2060, 2158-2160).

use crate::model::piece::Bounds;

/// Most pixels one export may have: the picture is held in memory, three bytes per pixel.
const MAX_PIXELS: u64 = 1_500_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// PNG, or JPEG when the PNG is over the size limit.
    Auto,
    Png,
    Jpeg,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Seam {
    /// Soft blend in the middle of the overlap.
    Blend,
    /// The top piece wins, hard cut.
    Top,
}

/// The DPI field while no scan states a resolution (html default).
const DPI: f64 = 300.0;

/// The Export card (html 298-332). Defaults as in the html markup.
#[derive(Clone, PartialEq)]
pub struct Settings {
    /// Output size relative to the layout.
    pub scale: f64,
    pub gray: bool,
    pub format: Format,
    pub name: String,
    pub seam: Seam,
    /// Blend only: where one piece is clearly sharper in an overlap, the seam moves toward it (`blur.rs`).
    pub blur: bool,
    /// Side by side mode is on (copied from the Align settings each frame, not saved): see `effective`.
    pub butt: bool,
    /// Side by side (design D69): all scans go in one image. Off: each continuation pair is its own image.
    pub one_image: bool,
    /// Width of the soft blend in output pixels at 100 %.
    pub blend_px: f64,
    /// Resolution written into the file.
    pub dpi: f64,
    /// The DPI field was set by hand: scans no longer change it.
    pub dpi_typed: bool,
    pub max_mb: f64,
    /// Even out the paper tone of each piece (html `#lvl`).
    pub level: bool,
    /// Strength of the levelling in percent (html `#lvlAmt`).
    pub level_pct: f64,
    /// Clean scan noise: paper white, palette PNG (html `#clean`).
    pub clean: bool,
    /// Palette size (html `#cleanN`).
    pub clean_colours: u16,
    /// Colour boost of the clean palette, 1 = off (html `#cleanB`).
    pub clean_boost: f64,
}

impl Settings {
    /// Clean scan noise applies to PNG output in colour only (html `syncExportUI` 1005-1014).
    pub fn clean_applies(&self) -> bool {
        self.format != Format::Jpeg && !self.gray && !self.butt
    }

    /// The settings the export, the size estimate and the final look work with. Side by side (design D56): the
    /// scans' pixels are copied as they are, so no levelling, no clean palette, no sharpness check, no blend (the
    /// top piece wins), full size, colour as they are. The Export card keeps what the user set for the Overlap mode.
    pub fn effective(&self) -> Settings {
        let mut s = self.clone();
        if s.butt {
            s.level = false;
            s.clean = false;
            s.blur = false;
            s.seam = Seam::Top;
            // same size, colour and format as the scans (design D57)
            s.scale = 1.0;
            s.gray = false;
        }
        s
    }

    /// Fills the DPI field from the scans (`None`: they state none), unless it was set by hand.
    pub fn take_dpi(&mut self, scan: Option<f64>) {
        if !self.dpi_typed {
            self.dpi = scan.unwrap_or(DPI);
        }
    }

    pub fn new() -> Self {
        Self {
            scale: 1.0,
            gray: false,
            format: Format::Png,
            name: "stitched-plan".to_string(),
            seam: Seam::Blend,
            blur: true,
            butt: false,
            one_image: false,
            blend_px: 40.0,
            dpi: DPI,
            dpi_typed: false,
            max_mb: 10.0,
            level: true,
            level_pct: 5.0,
            clean: true,
            clean_colours: 256,
            clean_boost: 1.0,
        }
    }
}

/// Palette sizes of the drop-down (html `#cleanN`).
pub const COLOURS: [(u16, &str); 3] = [(256, "256 (best colour)"), (128, "128"), (64, "64 (smallest)")];

/// Colour boost of the drop-down (html `#cleanB`).
pub const BOOSTS: [(f64, &str); 3] = [(1.0, "Off"), (1.35, "Medium"), (1.7, "Strong")];

/// Output sizes of the drop-down: factor and text.
pub const SCALES: [(f64, &str); 4] = [(1.0, "100 % (full)"), (0.75, "75 %"), (0.5, "50 %"), (0.25, "25 %")];

/// Where the output sits on the sheet and how big it is.
#[derive(Clone, Copy)]
pub struct Plan {
    /// Top left of the visible pieces in sheet pixels.
    pub min_x: f64,
    pub min_y: f64,
    pub w: u32,
    pub h: u32,
    pub sc: f64,
}

impl Plan {
    pub fn new(b: Bounds, sc: f64) -> Self {
        let side = |v: f64| v.ceil().clamp(1.0, f64::from(u32::MAX)) as u32;
        Self { min_x: b.min_x, min_y: b.min_y, w: side(b.w() * sc), h: side(b.h() * sc), sc }
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    pub fn too_large(&self) -> bool {
        self.pixels() > MAX_PIXELS
    }

    /// The line over the Download button (html `updateExportInfo`).
    pub fn info(&self, dpi: f64, weak: bool) -> String {
        let mm = |px: u32| (f64::from(px) / (dpi * self.sc) * 25.4).round();
        let mut t = format!(
            "{} \u{d7} {} px ({:.0} MP) \u{2248} {} \u{d7} {} mm at {} dpi",
            self.w,
            self.h,
            self.pixels() as f64 / 1e6,
            mm(self.w),
            mm(self.h),
            dpi
        );
        if weak {
            t.push_str(" \u{b7} \u{26a0} weak alignment");
        }
        if self.too_large() {
            t.push_str(" \u{b7} too large, pick a smaller size");
        }
        t
    }
}

/// The file name from the name field (html `safeFilename`): Windows-forbidden characters become `-`,
/// dots at both ends go, empty gives `stitched-plan`.
pub fn safe_filename(raw: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in raw.trim().chars() {
        let bad = matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control();
        if bad {
            if !in_run {
                out.push('-');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    let out = out.trim_matches(|c| c == '.' || c == ' ');
    if out.is_empty() {
        return "stitched-plan".to_string();
    }
    // Windows device names (also with an extension) can not be file names
    let stem = out.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit() && stem.as_bytes()[3] != b'0');
    if device {
        format!("_{out}")
    } else {
        out.to_string()
    }
}
