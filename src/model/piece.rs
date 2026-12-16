//! One scan on the sheet.

/// Pixels cut from each side of the source image.
#[derive(Clone, Copy, Default)]
pub struct Crop {
    pub l: u32,
    pub t: u32,
    pub r: u32,
    pub b: u32,
}

#[derive(Clone)]
pub struct Piece {
    pub id: u32,
    pub name: String,
    /// Source size in pixels.
    pub w: u32,
    pub h: u32,
    /// Grid cell, from 0.
    pub row: usize,
    pub col: usize,
    /// Centre of the cropped rectangle in sheet pixels.
    pub x: f64,
    pub y: f64,
    /// Degrees, clockwise.
    pub rot: f64,
    pub crop: Crop,
    pub visible: bool,
    /// Match score of the last alignment.
    pub score: Option<f64>,
    pub warn: bool,
    /// Position the grid layout gave the piece, to tell untouched pieces from hand-placed ones.
    pub laid: (f64, f64),
}

impl Piece {
    pub fn new(id: u32, name: String, w: u32, h: u32, row: usize, col: usize) -> Self {
        Self {
            id,
            name,
            w,
            h,
            row,
            col,
            x: 0.0,
            y: 0.0,
            rot: 0.0,
            crop: Crop::default(),
            visible: true,
            score: None,
            warn: false,
            laid: (0.0, 0.0),
        }
    }

    /// Size after cropping.
    pub fn cropped(&self) -> (u32, u32) {
        (self.w.saturating_sub(self.crop.l + self.crop.r), self.h.saturating_sub(self.crop.t + self.crop.b))
    }

    /// Size of the box round the cropped and rotated piece.
    pub fn extent(&self) -> (f64, f64) {
        let (w, h) = self.cropped();
        let (w, h) = (f64::from(w), f64::from(h));
        let (s, c) = self.rot.to_radians().sin_cos();
        (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs())
    }

    /// Takes over the place of the piece whose image this one replaces.
    pub fn inherit(&mut self, old: &Piece) {
        self.x = old.x;
        self.y = old.y;
        self.rot = old.rot;
        self.visible = old.visible;
        self.laid = old.laid;
        // the old crop stays only if at least 50 px are left of the new image
        let c = old.crop;
        let fits = u64::from(c.l) + u64::from(c.r) + 50 <= u64::from(self.w)
            && u64::from(c.t) + u64::from(c.b) + 50 <= u64::from(self.h);
        self.crop = if fits { c } else { Crop::default() };
    }
}
