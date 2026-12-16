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

/// The Export card (html 298-332). Defaults as in the html markup.
#[derive(Clone)]
pub struct Settings {
    /// Output size relative to the layout.
    pub scale: f64,
    pub gray: bool,
    pub format: Format,
    pub name: String,
    pub seam: Seam,
    /// Width of the soft blend in output pixels at 100 %.
    pub blend_px: f64,
    /// Resolution written into the file.
    pub dpi: f64,
    pub max_mb: f64,
}

impl Settings {
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            gray: false,
            format: Format::Png,
            name: "stitched-plan".to_string(),
            seam: Seam::Blend,
            blend_px: 40.0,
            dpi: 300.0,
            max_mb: 10.0,
        }
    }
}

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
    let out = out.trim_matches('.');
    if out.is_empty() {
        "stitched-plan".to_string()
    } else {
        out.to_string()
    }
}
