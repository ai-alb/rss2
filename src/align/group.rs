//! Side by side Reorder, groups (design D67): which scans continue each other (a pair = one stitched image, left
//! half and right half), and in what shape the pairs and single scans lie. Pure numbers, no pictures.

/// Cost and sureness of one join (`None`: it cannot be tested). `join[a][b]`: scan `b` lies right of scan `a`.
pub type Join = Option<(f64, f64)>;

/// The pairs `(left, right)` found: scan `right` continues scan `left`. A pair needs a sure join one way round that is
/// cheaper than the other way round and surer by `margin` (a true continuation fits one way only). Every scan is in
/// one pair at most; the clearest pairs are taken first.
pub fn pairs(join: &[Vec<Join>], min_sure: f64, margin: f64) -> Vec<(usize, usize)> {
    let n = join.len();
    let mut found: Vec<(f64, usize, usize)> = Vec::new();
    for a in 0..n {
        for b in 0..n {
            if a == b {
                continue;
            }
            let Some((cost, sure)) = join[a][b] else { continue };
            let (back_cost, back_sure) = join[b][a].unwrap_or((f64::INFINITY, 0.0));
            if sure >= min_sure && cost < back_cost && sure >= back_sure + margin {
                found.push((sure - back_sure, a, b));
            }
        }
    }
    found.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut used = vec![false; n];
    let mut out = Vec::new();
    for (_, a, b) in found {
        if !used[a] && !used[b] {
            used[a] = true;
            used[b] = true;
            out.push((a, b));
        }
    }
    out
}

/// Pairs (left, right) and single scans as units, in the order of the first scan of each unit. `rank[s]`: the place of
/// scan `s` in the order the scans lie now.
pub fn units(rank: &[usize], pairs: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut in_pair = vec![false; rank.len()];
    let mut units: Vec<Vec<usize>> = Vec::new();
    for &(a, b) in pairs {
        in_pair[a] = true;
        in_pair[b] = true;
        units.push(vec![a, b]);
    }
    units.extend((0..rank.len()).filter(|&s| !in_pair[s]).map(|s| vec![s]));
    units.sort_by_key(|u| u.iter().map(|&s| rank[s]).min().unwrap_or(0));
    units
}

/// How many units go in a row when the scans lie on one row now (design D71): a grid as square as the units
/// allow, so 4 pairs lie 2 + 2.
pub fn per_row(units: usize) -> usize {
    let mut k = 1;
    while k * k < units {
        k += 1;
    }
    k
}

/// How many units lie on each run of equal rows, units in reading order. `unit_rows[u]`: the row unit `u` lies on now.
fn runs(unit_rows: &[usize]) -> Vec<usize> {
    let mut runs: Vec<usize> = Vec::new();
    for (i, &row) in unit_rows.iter().enumerate() {
        match runs.last_mut() {
            Some(last) if i > 0 && row == unit_rows[i - 1] => *last += 1,
            _ => runs.push(1),
        }
    }
    runs
}

/// Rows as they lie, packed into a grid (design D76, D77): every row full except the last, which may be shorter. Row
/// width = the widest row now. A shape that is a grid already (one column, 2 x 4, 3 + 2) stays; a ragged one (an L,
/// a T, a hole) refills the rows in reading order: rows of 1, 1, 3 units give 3 + 2. One unit left alone on the last
/// row (3 + 1) becomes a rectangle when the units split into full rows of 2 or more (4 units: 2 + 2).
fn pack(runs: &[usize]) -> Vec<usize> {
    let n: usize = runs.iter().sum();
    let wide = runs.iter().copied().max().unwrap_or(0);
    if wide == 0 {
        return runs.to_vec();
    }
    let mut out = if runs[..runs.len() - 1].iter().all(|&r| r == wide) {
        runs.to_vec()
    } else {
        let mut rows = vec![wide; n / wide];
        if n % wide > 0 {
            rows.push(n % wide);
        }
        rows
    };
    if out.last() == Some(&1) && out.len() > 1 {
        if let Some(k) = (2..=wide).rev().find(|k| n % k == 0) {
            out = vec![k; n / k];
        }
    }
    out
}

/// The shape of the result (design D71, D76): how many units each row holds. Scans on several rows now: the rows
/// are packed into a grid (`pack`). One row now: a grid as square as the units allow (`per_row`).
pub fn shape(unit_rows: &[usize]) -> Vec<usize> {
    let n = unit_rows.len();
    let runs = runs(unit_rows);
    if runs.len() > 1 || n == 0 {
        return pack(&runs);
    }
    let k = per_row(n);
    let mut out = vec![k; n / k];
    if n % k > 0 {
        out.push(n % k);
    }
    out
}

/// The shape when no pair was found (design D76): as `shape`, but one row stays one row (pages in a line).
pub fn repack(unit_rows: &[usize]) -> Vec<usize> {
    pack(&runs(unit_rows))
}

/// The cell (row, column) of every scan when `per_line[r]` units go in row `r`: the units in order, the scans of
/// a unit on neighbouring cells of one row, left half first.
pub fn cells(units: &[Vec<usize>], per_line: &[usize], scans: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 0); scans];
    let mut next = units.iter();
    for (row, &count) in per_line.iter().enumerate() {
        let mut col = 0;
        for unit in next.by_ref().take(count) {
            for &s in unit {
                out[s] = (row, col);
                col += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight scans, 0-1 2-3 4-5 6-7 continue each other; the other joins are flat.
    fn eight() -> Vec<Vec<Join>> {
        let mut j = vec![vec![Some((50.0, 0.02)); 8]; 8];
        for k in 0..4 {
            j[2 * k][2 * k + 1] = Some((5.0, 0.6));
        }
        j
    }

    #[test]
    fn finds_four_pairs() {
        let mut p = pairs(&eight(), 0.15, 0.15);
        p.sort();
        assert_eq!(p, vec![(0, 1), (2, 3), (4, 5), (6, 7)]);
    }

    #[test]
    fn wrong_order_is_swapped() {
        let mut j = eight();
        // scans 1 and 0 added the other way round: 1 lies left of 0
        j[0][1] = Some((50.0, 0.02));
        j[1][0] = Some((5.0, 0.6));
        let p = pairs(&j, 0.15, 0.15);
        assert!(p.contains(&(1, 0)) && p.len() == 4);
    }

    #[test]
    fn no_pairs_when_both_ways_fit() {
        let j = vec![vec![Some((5.0, 0.6)); 3]; 3];
        assert!(pairs(&j, 0.15, 0.15).is_empty());
    }

    #[test]
    fn shapes() {
        let rank: Vec<usize> = (0..8).collect();
        let u = units(&rank, &pairs(&eight(), 0.15, 0.15));
        assert_eq!(u, vec![vec![0, 1], vec![2, 3], vec![4, 5], vec![6, 7]]);
        // a grid, as square as the units allow
        assert_eq!(per_row(0), 1);
        assert_eq!(per_row(1), 1);
        assert_eq!(per_row(2), 2);
        assert_eq!(per_row(3), 2);
        assert_eq!(per_row(4), 2);
        assert_eq!(per_row(5), 3);
        assert_eq!(per_row(9), 3);
        assert_eq!(per_row(10), 4);
        let c = cells(&u, &[2, 2], 8);
        assert_eq!(c, vec![(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]);
        assert_eq!(cells(&u, &[1, 1, 1, 1], 8)[5], (2, 1));
    }

    #[test]
    fn shape_follows_the_rows_on_screen() {
        // 1&2 3&4 5&6 on row 0, 7 and 8 on row 1: 3 pairs and 2 singles, the rows stay
        assert_eq!(shape(&[0, 0, 0, 1, 1]), vec![3, 2]);
        // 2 x 4 now (two pairs a row), 4 x 2 now (one pair a row)
        assert_eq!(shape(&[0, 0, 1, 1]), vec![2, 2]);
        assert_eq!(shape(&[0, 1, 2, 3]), vec![1, 1, 1, 1]);
        // one row now: a grid
        assert_eq!(shape(&[0, 0, 0, 0]), vec![2, 2]);
        assert_eq!(shape(&[0, 0, 0, 0, 0]), vec![3, 2]);
        assert_eq!(shape(&[0]), vec![1]);
        assert!(shape(&[]).is_empty());
        let units = vec![vec![0, 1], vec![2, 3], vec![4, 5], vec![6], vec![7]];
        let c = cells(&units, &shape(&[0, 0, 0, 1, 1]), 8);
        assert_eq!(c, vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 5), (1, 0), (1, 1)]);
    }

    #[test]
    fn ragged_shapes_pack_into_a_grid() {
        // an L (rows of 1, 1, 3 units): 3 + 2
        assert_eq!(shape(&[0, 1, 2, 2, 2]), vec![3, 2]);
        // a T (3, 1, 1), 1 + 3, a short row in the middle: all packed
        assert_eq!(shape(&[0, 0, 0, 1, 2]), vec![3, 2]);
        assert_eq!(shape(&[0, 1, 1, 1]), vec![2, 2]);
        assert_eq!(shape(&[0, 0, 1, 2, 2]), vec![2, 2, 1]);
        // 3 groups on one row + 1 below: 2 x 2; 5 + 1: 3 + 3; a lone unit that no rectangle takes stays
        assert_eq!(shape(&[0, 0, 0, 1]), vec![2, 2]);
        assert_eq!(shape(&[0, 0, 0, 0, 0, 1]), vec![3, 3]);
        assert_eq!(shape(&[0, 0, 0, 1, 1, 1, 2]), vec![3, 3, 1]);
        assert_eq!(shape(&[0, 0, 1]), vec![2, 1]);
        // a grid already: kept
        assert_eq!(shape(&[0, 1, 2, 3]), vec![1, 1, 1, 1]);
        assert_eq!(shape(&[0, 0, 1, 1, 2]), vec![2, 2, 1]);
        assert_eq!(shape(&[0, 0, 0, 1, 1]), vec![3, 2]);
        // no pair: one row stays one row, a grid stays, a ragged shape packs
        assert_eq!(repack(&[0, 0, 0]), vec![3]);
        assert_eq!(repack(&[0, 0, 1, 1, 2]), vec![2, 2, 1]);
        assert_eq!(repack(&[0, 1, 2, 2, 2]), vec![3, 2]);
        assert_eq!(repack(&[0, 0, 0, 1]), vec![2, 2]);
        assert!(repack(&[]).is_empty());
    }

    #[test]
    fn singles_keep_added_order_after_pairs_rank() {
        let rank = vec![0, 1, 2, 3, 4];
        let u = units(&rank, &[(3, 4)]);
        assert_eq!(u, vec![vec![0], vec![1], vec![2], vec![3, 4]]);
    }
}
