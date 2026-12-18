//! Grey copies of the cropped pieces at the scales the aligner works at (html `getGray` 1148).

use std::collections::HashMap;
use std::sync::Arc;

use super::polish;
use crate::export::pixels;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

pub struct Gray {
    pub a: Vec<u8>,
    pub w: usize,
    pub h: usize,
}

/// Made once per run: crop and pixels do not change while aligning.
#[derive(Default)]
pub struct Cache {
    plain: HashMap<(u32, u64), Arc<Gray>>,
    blurred: HashMap<(u32, u64, usize), Arc<Vec<f32>>>,
    /// Edge strips of the order test: (piece, scale, quarter turns, side) (review R46).
    strips: HashMap<(u32, u64, u32, u8), Arc<Vec<u8>>>,
}

impl Cache {
    /// The strip under `key`, made by `make` the first time only.
    pub fn strip_with(&mut self, key: (u32, u64, u32, u8), make: impl FnOnce(&mut Cache) -> Vec<u8>) -> Arc<Vec<u8>> {
        if let Some(found) = self.strips.get(&key) {
            return Arc::clone(found);
        }
        let made = Arc::new(make(self));
        self.strips.insert(key, Arc::clone(&made));
        made
    }

    /// The cropped piece scaled by `f` (at most 1), white background, html luma formula.
    pub fn gray(&mut self, p: &Piece, scan: &Scan, f: f64) -> Arc<Gray> {
        let made = self.plain.entry((p.id, f.to_bits())).or_insert_with(|| {
            let began = std::time::Instant::now();
            let data = pixels::piece_data(p, scan, f);
            let a = data.d.chunks_exact(3).map(|c| ((u32::from(c[0]) * 77 + u32::from(c[1]) * 150 + u32::from(c[2]) * 29) >> 8) as u8).collect();
            crate::diag::add(crate::diag::Slot::Copies, began.elapsed());
            Arc::new(Gray { a, w: data.w, h: data.h })
        });
        Arc::clone(made)
    }

    /// Makes the blurred copies that are missing, of all `list` at all `radii`, at the same time.
    pub fn blur_ahead(&mut self, list: &[(&Piece, &Scan)], f: f64, radii: &[usize]) {
        let grays: Vec<Arc<Gray>> = list.iter().map(|&(p, scan)| self.gray(p, scan, f)).collect();
        let missing: Vec<(usize, usize)> = radii
            .iter()
            .flat_map(|&r| (0..list.len()).map(move |i| (i, r)))
            .filter(|&(i, r)| !self.blurred.contains_key(&(list[i].0.id, f.to_bits(), r)))
            .collect();
        let made = crate::par::map(missing.len(), |k| polish::box_blur(&grays[missing[k].0], missing[k].1));
        for ((i, r), blur) in missing.into_iter().zip(made) {
            self.blurred.insert((list[i].0.id, f.to_bits(), r), Arc::new(blur));
        }
    }

    /// `blurred` of several pieces, the missing ones made at the same time.
    pub fn blurred_each(&mut self, list: &[(&Piece, &Scan)], f: f64, r: usize) -> Vec<Arc<Vec<f32>>> {
        self.blur_ahead(list, f, &[r]);
        list.iter().map(|&(p, scan)| self.blurred(p, scan, f, r)).collect()
    }

    /// The same, box blurred with radius `r`.
    pub fn blurred(&mut self, p: &Piece, scan: &Scan, f: f64, r: usize) -> Arc<Vec<f32>> {
        let gray = self.gray(p, scan, f);
        let made = self.blurred.entry((p.id, f.to_bits(), r)).or_insert_with(|| Arc::new(polish::box_blur(&gray, r)));
        Arc::clone(made)
    }
}
