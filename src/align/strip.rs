//! The maths of the edge match (design D54, slice B): the rows or columns of two touching pieces next to
//! the cut are compared the way jigsaw solvers do it, each side predicting the pixel of the other.

/// A grey picture, rows top to bottom.
pub struct Plane {
    pub a: Vec<u8>,
    pub w: usize,
    pub h: usize,
}

/// Which side of a piece lies against the cut.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn opposite(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }
}

/// Pixels taken from each position along the cut: the one on the cut (not used, scanners and JPEG
/// blocks spoil it) and the two behind it.
pub const DEPTH: usize = 3;

/// Turns the picture a quarter clockwise.
fn turn_once(p: &Plane) -> Plane {
    let (w, h) = (p.w, p.h);
    let mut a = vec![0u8; w * h];
    // the new picture is `h` wide and `w` high; its (x, y) is the old (y, h - 1 - x)
    for y in 0..w {
        for x in 0..h {
            a[y * h + x] = p.a[(h - 1 - x) * w + y];
        }
    }
    Plane { a, w: h, h: w }
}

/// The picture turned `quarters` quarters clockwise, as the piece lies on the sheet.
pub fn turned(a: &[u8], w: usize, h: usize, quarters: u32) -> Plane {
    let mut p = Plane { a: a.to_vec(), w, h };
    for _ in 0..quarters % 4 {
        p = turn_once(&p);
    }
    p
}

/// Length of the cut side.
pub fn along(p: &Plane, side: Side) -> usize {
    if matches!(side, Side::Left | Side::Right) {
        p.h
    } else {
        p.w
    }
}

/// The pixels next to the cut at every position along it, from the top (left and right sides) or the
/// left (top and bottom sides): `out[i * DEPTH + d]` lies `d` pixels in from the cut.
pub fn strip(p: &Plane, side: Side) -> Vec<u8> {
    let n = along(p, side);
    let mut out = Vec::with_capacity(n * DEPTH);
    for i in 0..n {
        for d in 0..DEPTH {
            let (x, y) = match side {
                Side::Right => (p.w - 1 - d.min(p.w - 1), i),
                Side::Left => (d.min(p.w - 1), i),
                Side::Bottom => (i, p.h - 1 - d.min(p.h - 1)),
                Side::Top => (i, d.min(p.h - 1)),
            };
            out.push(p.a[y * p.w + x]);
        }
    }
    out
}

/// Mean cost over the positions both strips cover when position `j` of `b` lies against position
/// `j + s` of `a`. `None` when less than `share` of the shorter strip is covered.
pub fn cost(a: &[u8], b: &[u8], s: i64, share: f64) -> Option<f64> {
    let (na, nb) = ((a.len() / DEPTH) as i64, (b.len() / DEPTH) as i64);
    let (lo, hi) = (0.max(-s), nb.min(na - s));
    if hi <= lo || ((hi - lo) as f64) < share * na.min(nb) as f64 {
        return None;
    }
    let mut sum = 0u64;
    for j in lo..hi {
        let i = (j + s) as usize;
        let j = j as usize;
        let (pa, pb) = (&a[i * DEPTH..i * DEPTH + DEPTH], &b[j * DEPTH..j * DEPTH + DEPTH]);
        let (a1, a2, b1, b2) = (i32::from(pa[1]), i32::from(pa[2]), i32::from(pb[1]), i32::from(pb[2]));
        // each side continues its own last two pixels one step: the guess must meet the other side
        sum += ((2 * a1 - a2 - b1).abs() + (2 * b1 - b2 - a1).abs()) as u64;
    }
    Some(sum as f64 / (hi - lo) as f64)
}

/// The cost of every shift from `centre - reach` to `centre + reach` that can be compared, in order.
pub fn curve(a: &[u8], b: &[u8], centre: i64, reach: i64, share: f64) -> Vec<(i64, f64)> {
    (centre - reach..=centre + reach).filter_map(|s| cost(a, b, s, share).map(|c| (s, c))).collect()
}

/// The lowest point of the curve, refined to a fraction of a step by a parabola through it and its two
/// neighbours, and how clearly it stands out: 1 minus its cost over the lowest cost further than
/// `apart` steps away (0 for a flat curve, near 1 for a deep, single dip).
pub fn lowest(c: &[(i64, f64)], apart: i64) -> Option<(f64, f64)> {
    let at = (0..c.len()).min_by(|&i, &j| c[i].1.total_cmp(&c[j].1))?;
    let best = c[at];
    let mut s = best.0 as f64;
    if at > 0 && at + 1 < c.len() && c[at - 1].0 == best.0 - 1 && c[at + 1].0 == best.0 + 1 {
        let (l, m, r) = (c[at - 1].1, best.1, c[at + 1].1);
        let d = l - 2.0 * m + r;
        if d > 1e-12 {
            s += (0.5 * (l - r) / d).clamp(-0.5, 0.5);
        }
    }
    let second = c.iter().filter(|&&(t, _)| (t - best.0).abs() > apart).map(|&(_, v)| v).fold(f64::INFINITY, f64::min);
    let sure = if second.is_finite() && second > 1e-9 { (1.0 - best.1 / second).clamp(0.0, 1.0) } else { 0.0 };
    Some((s, sure))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of soft blobs and strokes, 600 x 400, deterministic.
    fn page(w: usize, h: usize) -> Vec<u8> {
        let mut seed = 12345u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f64 / (1u32 << 24) as f64
        };
        let mut a = vec![235u8; w * h];
        for _ in 0..260 {
            let (cx, cy, rx, ry) = (rnd() * w as f64, rnd() * h as f64, 3.0 + rnd() * 25.0, 3.0 + rnd() * 6.0);
            let tone = (rnd() * 200.0) as f64;
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = ((x as f64 - cx) / rx, (y as f64 - cy) / ry);
                    let d = dx * dx + dy * dy;
                    if d < 1.0 {
                        let k = 1.0 - d;
                        let v = a[y * w + x] as f64;
                        a[y * w + x] = (v - (v - tone) * k.min(0.6) * 1.5).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        a
    }

    fn cut(a: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for y in y0..y1 {
            out.extend_from_slice(&a[y * w + x0..y * w + x1]);
        }
        out
    }

    #[test]
    fn turn_four_times_is_identity_and_one_turn_moves_corner() {
        let a: Vec<u8> = (0..12).collect();
        let p = turned(&a, 4, 3, 1);
        assert_eq!((p.w, p.h), (3, 4));
        // old top left (0) is the new top right
        assert_eq!(p.a[2], 0);
        // old bottom left (8) is the new top left
        assert_eq!(p.a[0], 8);
        let q = turned(&a, 4, 3, 4);
        assert_eq!(q.a, a);
    }

    #[test]
    fn finds_vertical_offset_of_a_split_page() {
        let (w, h) = (600, 400);
        let full = page(w, h);
        // left part columns 0..300 rows 10..390, right part columns 300..600 rows 17..397: B's top is 7 above where it belongs
        let left = Plane { a: cut(&full, w, 0, 300, 10, 390), w: 300, h: 380 };
        let right = Plane { a: cut(&full, w, 300, 600, 17, 397), w: 300, h: 380 };
        // B starts 7 rows lower in the page than A: B position j is A position j + 7
        let sa = strip(&left, Side::Right);
        let sb = strip(&right, Side::Left);
        let c = curve(&sa, &sb, 0, 20, 0.5);
        let (s, sure) = lowest(&c, 3).unwrap();
        assert!((s - 7.0).abs() < 0.6, "s = {s}");
        assert!(sure > 0.3, "sure = {sure}");
    }

    #[test]
    fn flat_page_is_not_sure() {
        let a = vec![240u8; 300 * 380];
        let p = Plane { a, w: 300, h: 380 };
        let sa = strip(&p, Side::Right);
        let sb = strip(&p, Side::Left);
        let c = curve(&sa, &sb, 0, 20, 0.5);
        let (_, sure) = lowest(&c, 3).unwrap();
        assert!(sure < 0.05, "sure = {sure}");
    }

    #[test]
    fn works_for_a_vertical_join() {
        let (w, h) = (600, 400);
        let full = page(w, h);
        let top = Plane { a: cut(&full, w, 5, 585, 0, 200), w: 580, h: 200 };
        let bottom = Plane { a: cut(&full, w, 2, 582, 200, 400), w: 580, h: 200 };
        // bottom starts 3 columns left of top's start: B position j is A position j - 3
        let (sa, sb) = (strip(&top, Side::Bottom), strip(&bottom, Side::Top));
        let c = curve(&sa, &sb, 0, 20, 0.5);
        let (s, _) = lowest(&c, 3).unwrap();
        assert!((s + 3.0).abs() < 0.6, "s = {s}");
    }
}
