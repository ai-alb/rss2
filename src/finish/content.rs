//! Where the writing on the stitched picture is, and how much paper lies round it on each side.

use super::{ink, inner};

pub struct Content {
    /// Box round the writing: left, top, right, bottom, in picture pixels (right and bottom excluded).
    pub area: [usize; 4],
    /// Paper between the box and the end of the paper on each side, same order.
    pub paper: [usize; 4],
}

struct Blob {
    area: [usize; 4],
    pixels: usize,
    edge: bool,
}

fn blobs(dark: &[bool], safe: &[bool], w: usize, h: usize) -> Vec<Blob> {
    let mut seen = vec![false; dark.len()];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    for start in 0..dark.len() {
        if !dark[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut b = Blob { area: [w, h, 0, 0], pixels: 0, edge: false };
        while let Some(k) = stack.pop() {
            let (x, y) = (k % w, k / w);
            b.area = [b.area[0].min(x), b.area[1].min(y), b.area[2].max(x + 1), b.area[3].max(y + 1)];
            b.pixels += 1;
            b.edge |= !safe[k];
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let n = ny * w + nx;
                    if dark[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        out.push(b);
    }
    out
}

fn join(area: &mut Option<[usize; 4]>, b: [usize; 4]) {
    *area = Some(match *area {
        None => b,
        Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
    });
}

/// The paper on one side from its runs. Mostly ended by an edge line: nearly the shortest run, so the
/// straight canvas edge stays inside a tilted or wavy line. Else the middle one.
fn side(runs: Vec<(usize, bool)>) -> usize {
    let n = runs.len();
    if n == 0 {
        return 0;
    }
    let lined = runs.iter().filter(|r| r.1).count() * 2 > n;
    let mut lengths: Vec<usize> = runs.iter().map(|r| r.0).collect();
    lengths.sort_unstable();
    lengths[if lined { n / 50 } else { n / 2 }]
}

/// None when nothing on the picture looks like writing.
/// `cut`: true where `cover` is false because a paper edge line was found there.
pub fn find(luma: &[u8], cover: &[bool], cut: &[bool], w: usize, h: usize) -> Option<Content> {
    if w < 64 || h < 64 {
        return None;
    }
    let long = w.max(h);
    // the outermost pixels of a scan are blended with nothing and prove nothing
    let paper = inner(cover, w, h, 1);
    let safe = inner(cover, w, h, (long / 150).max(3));
    let dark = ink(luma, &paper);
    let mut big: Option<[usize; 4]> = None;
    let mut small = Vec::new();
    for b in blobs(&dark, &safe, w, h) {
        let (bw, bh) = (b.area[2] - b.area[0], b.area[3] - b.area[1]);
        let length = bw.max(bh);
        let thickness = b.pixels / length.max(1);
        // shadows of the page edge and strips of scanner lid: long, thin, against the end of a scan
        if b.edge && length * 25 > long && thickness * 40 < long {
            continue;
        }
        if b.pixels < 5 {
            continue;
        }
        if b.pixels < 40 {
            small.push(b.area);
        } else {
            join(&mut big, b.area);
        }
    }
    let core = big?;
    // specks count only close to the writing (dots, commas), dust far out does not
    let near = long * 3 / 100;
    let mut all = Some(core);
    for s in small {
        if s[2] + near >= core[0] && s[0] <= core[2] + near && s[3] + near >= core[1] && s[1] <= core[3] + near {
            join(&mut all, s);
        }
    }
    let area = all?;
    let [l, t, r, b] = area;
    // paper from the box outwards, and whether it ended at an edge line
    let run = |step: &dyn Fn(usize) -> Option<usize>| {
        let mut d = 0;
        while step(d + 1).is_some_and(|k| cover[k]) {
            d += 1;
        }
        (d, step(d + 1).is_some_and(|k| cut[k]))
    };
    let left = side((t..b).map(|y| run(&|d| l.checked_sub(d).map(|x| y * w + x))).collect());
    let right = side((t..b).map(|y| run(&|d| (r - 1 + d < w).then(|| y * w + r - 1 + d))).collect());
    let top = side((l..r).map(|x| run(&|d| t.checked_sub(d).map(|y| y * w + x))).collect());
    let bottom = side((l..r).map(|x| run(&|d| (b - 1 + d < h).then(|| (b - 1 + d) * w + x))).collect());
    Some(Content { area, paper: [left, top, right, bottom] })
}
