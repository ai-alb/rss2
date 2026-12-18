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

/// How many units go in a row: the shape nearest to the one the scans lie in now (`rows_now` x `cols_now` cells).
/// One row stays one row; otherwise the row holds as many units as fit the columns now. One column of single scans
/// stays one column.
pub fn per_row(units: usize, scans: usize, rows_now: usize, cols_now: usize) -> usize {
    if units == 0 {
        return 1;
    }
    if rows_now <= 1 {
        return units;
    }
    let mean = scans as f64 / units as f64;
    ((cols_now as f64 / mean).round() as usize).clamp(1, units)
}

/// The cell (row, column) of every scan when `k` units go in a row: the units in order, the scans of a unit on
/// neighbouring cells of one row, left half first.
pub fn cells(units: &[Vec<usize>], k: usize, scans: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 0); scans];
    for (row, line) in units.chunks(k.max(1)).enumerate() {
        let mut col = 0;
        for unit in line {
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
        // 2 x 4 now: two pairs in a row
        assert_eq!(per_row(4, 8, 2, 4), 2);
        // 4 x 2 now: one pair a row
        assert_eq!(per_row(4, 8, 4, 2), 1);
        // one row now: one row
        assert_eq!(per_row(4, 8, 1, 8), 4);
        let c = cells(&u, 2, 8);
        assert_eq!(c, vec![(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]);
        assert_eq!(cells(&u, 1, 8)[5], (2, 1));
        // single scans in one column stay in one column
        assert_eq!(per_row(5, 5, 5, 1), 1);
    }

    #[test]
    fn singles_keep_added_order_after_pairs_rank() {
        let rank = vec![0, 1, 2, 3, 4];
        let u = units(&rank, &[(3, 4)]);
        assert_eq!(u, vec![vec![0], vec![1], vec![2], vec![3, 4]]);
    }
}
