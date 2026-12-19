//! Tile geometry for scans too big for one texture (design D86, review R94). Pure: no GPU types.
//!
//! A scan is cut into tiles of `TILE` pixels. A tile's texture also holds one pixel of each neighbour
//! (the border), so smoothing at a tile edge reads the same pixels as the tile next to it.
//! Every quad corner comes from one formula of the scan pixel, so two tiles that meet get identical floats: no gap.

/// Side of a tile's inner part in scan pixels.
pub const TILE: u32 = 4096;

/// One tile to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub cell: (u32, u32),
    /// Scan pixels the quad shows (the tile's inner part cut to the crop): x0, y0, x1, y1.
    pub inner: [u32; 4],
    /// Corners in the callback's normalised coordinates, from the top left, clockwise.
    pub ndc: [[f32; 2]; 4],
}

/// Scan pixels in the texture of a tile (x0, y0, x1, y1): the inner part and one pixel on each side that has a neighbour.
pub fn region(w: u32, h: u32, cell: (u32, u32)) -> [u32; 4] {
    let (x0, y0) = (cell.0 * TILE, cell.1 * TILE);
    [x0.saturating_sub(1), y0.saturating_sub(1), (x0 + TILE + 1).min(w), (y0 + TILE + 1).min(h)]
}

fn corners(l: f32, t: f32, r: f32, b: f32) -> [[f32; 2]; 4] {
    [[l, t], [r, t], [r, b], [l, b]]
}

/// Texture coordinates of `inner` inside the texture of tile `cell`.
pub fn tile_uv(w: u32, h: u32, cell: (u32, u32), inner: [u32; 4]) -> [[f32; 2]; 4] {
    let r = region(w, h, cell);
    let (tw, th) = ((r[2] - r[0]) as f32, (r[3] - r[1]) as f32);
    let (u, v) = (|x: u32| (x - r[0]) as f32 / tw, |y: u32| (y - r[1]) as f32 / th);
    corners(u(inner[0]), v(inner[1]), u(inner[2]), v(inner[3]))
}

/// Texture coordinates of `inner` in the preview texture, which shows the whole scan.
pub fn preview_uv(w: u32, h: u32, inner: [u32; 4]) -> [[f32; 2]; 4] {
    let (fw, fh) = (w as f32, h as f32);
    corners(inner[0] as f32 / fw, inner[1] as f32 / fh, inner[2] as f32 / fw, inner[3] as f32 / fh)
}

/// The tiles of a `w` x `h` scan that one draw shows. `crop` = the shown part in scan pixels (x0, y0, x1, y1),
/// `ndc` = its four corners on screen. Tiles wholly off the screen (outside -1..1) are left out.
pub fn plan(w: u32, h: u32, crop: [u32; 4], ndc: &[[f32; 2]; 4]) -> Vec<Quad> {
    let [cl, ct, cr, cb] = crop;
    let mut out = Vec::new();
    if cr <= cl || cb <= ct || cr > w || cb > h {
        return out;
    }
    let (fw, fh) = ((cr - cl) as f32, (cb - ct) as f32);
    let at = |x: u32, y: u32| {
        let (fx, fy) = ((x - cl) as f32 / fw, (y - ct) as f32 / fh);
        [0, 1].map(|k| ndc[0][k] + fx * (ndc[1][k] - ndc[0][k]) + fy * (ndc[3][k] - ndc[0][k]))
    };
    for ty in ct / TILE..=(cb - 1) / TILE {
        for tx in cl / TILE..=(cr - 1) / TILE {
            let inner = [cl.max(tx * TILE), ct.max(ty * TILE), cr.min((tx + 1) * TILE), cb.min((ty + 1) * TILE)];
            let c = [at(inner[0], inner[1]), at(inner[2], inner[1]), at(inner[2], inner[3]), at(inner[0], inner[3])];
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in c {
                for k in 0..2 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            // written so that a NaN corner fails the test and the tile is left out
            if hi[0] >= -1.0 && lo[0] <= 1.0 && hi[1] >= -1.0 && lo[1] <= 1.0 {
                out.push(Quad { cell: (tx, ty), inner, ndc: c });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: [[f32; 2]; 4] = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];

    #[test]
    fn region_has_borders_only_towards_neighbours() {
        assert_eq!(region(10000, 5000, (0, 0)), [0, 0, 4097, 4097]);
        assert_eq!(region(10000, 5000, (1, 0)), [4095, 0, 8193, 4097]);
        assert_eq!(region(10000, 5000, (2, 0)), [8191, 0, 10000, 4097]);
        assert_eq!(region(10000, 5000, (0, 1)), [0, 4095, 4097, 5000]);
        // a scan that ends exactly on a tile edge: no border past the end
        assert_eq!(region(8192, 4096, (1, 0)), [4095, 0, 8192, 4096]);
    }

    #[test]
    fn quads_cover_the_crop_once() {
        let (w, h, crop) = (10000, 9000, [100, 50, 9900, 8800]);
        let quads = plan(w, h, crop, &FULL);
        let area: u64 = quads.iter().map(|q| u64::from(q.inner[2] - q.inner[0]) * u64::from(q.inner[3] - q.inner[1])).sum();
        assert_eq!(area, 9800 * 8750);
        assert_eq!(quads.len(), 3 * 3);
        for q in &quads {
            let r = region(w, h, q.cell);
            assert!(q.inner[0] >= r[0] && q.inner[1] >= r[1] && q.inner[2] <= r[2] && q.inner[3] <= r[3]);
        }
    }

    #[test]
    fn meeting_tiles_share_the_same_floats() {
        // turned a little, so the corners are not round numbers
        let tilted = [[-0.9, 0.8], [0.8, 0.95], [0.9, -0.7], [-0.8, -0.85]];
        let quads = plan(9000, 9000, [0, 0, 9000, 9000], &tilted);
        assert_eq!(quads.len(), 9);
        for a in &quads {
            for b in &quads {
                if a.cell.1 == b.cell.1 && b.cell.0 == a.cell.0 + 1 {
                    assert_eq!(a.ndc[1], b.ndc[0]);
                    assert_eq!(a.ndc[2], b.ndc[3]);
                }
                if a.cell.0 == b.cell.0 && b.cell.1 == a.cell.1 + 1 {
                    assert_eq!(a.ndc[3], b.ndc[0]);
                    assert_eq!(a.ndc[2], b.ndc[1]);
                }
            }
        }
    }

    #[test]
    fn full_quad_corners_are_the_draw_corners() {
        let quads = plan(5000, 3000, [0, 0, 5000, 3000], &FULL);
        assert_eq!(quads.len(), 2);
        assert_eq!(quads[0].ndc[0], FULL[0]);
        assert_eq!(quads[1].ndc[1], FULL[1]);
        assert_eq!(quads[1].ndc[2], FULL[2]);
    }

    #[test]
    fn tiles_off_the_screen_are_left_out() {
        // the scan is twice as wide as the screen: only the left half shows
        let wide = [[-1.0, 1.0], [3.0, 1.0], [3.0, -1.0], [-1.0, -1.0]];
        let quads = plan(12288, 4096, [0, 0, 12288, 4096], &wide);
        assert_eq!(quads.iter().map(|q| q.cell.0).collect::<Vec<_>>(), vec![0, 1]);
        // wholly off the screen
        let away = [[2.0, 1.0], [4.0, 1.0], [4.0, -1.0], [2.0, -1.0]];
        assert!(plan(12288, 4096, [0, 0, 12288, 4096], &away).is_empty());
        // NaN corners
        let nan = [[f32::NAN; 2]; 4];
        assert!(plan(8192, 4096, [0, 0, 8192, 4096], &nan).is_empty());
    }

    #[test]
    fn bad_crops_give_nothing() {
        assert!(plan(5000, 5000, [10, 10, 10, 500], &FULL).is_empty());
        assert!(plan(5000, 5000, [0, 0, 5001, 500], &FULL).is_empty());
        assert!(plan(5000, 5000, [600, 0, 500, 500], &FULL).is_empty());
    }

    #[test]
    fn uv_maps_inner_pixels_into_the_tile_texture() {
        // tile (1, 0) of a 10000 x 5000 scan holds x 4095..8193: 4098 px wide, inner starts at pixel 1
        let uv = tile_uv(10000, 5000, (1, 0), [4096, 0, 8192, 4096]);
        let (tw, th) = (4098.0_f32, 4097.0_f32);
        assert_eq!(uv[0], [1.0 / tw, 0.0]);
        assert_eq!(uv[2], [4097.0 / tw, 4096.0 / th]);
        // first tile: no border on the left / top
        let uv = tile_uv(10000, 5000, (0, 0), [0, 0, 4096, 4096]);
        assert_eq!(uv[0], [0.0, 0.0]);
        // preview: fractions of the whole scan
        let uv = preview_uv(10000, 5000, [5000, 2500, 10000, 5000]);
        assert_eq!(uv[0], [0.5, 0.5]);
        assert_eq!(uv[2], [1.0, 1.0]);
    }
}
