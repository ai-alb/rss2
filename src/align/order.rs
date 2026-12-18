//! Which scan goes in which cell (design D59, D63): the cells of the grid are filled row by row; a cell joins the cell
//! on its left and the cell above it. No pictures here, only the numbers the edge test measured.

/// Cost and sureness of one join (`None`: it cannot be tested).
pub type Join = Option<(f64, f64)>;

/// `right[a][b]`: scan `b` lies right of scan `a`; `below[a][b]`: scan `b` lies under scan `a`.
pub struct Joins {
    pub right: Vec<Vec<Join>>,
    pub below: Vec<Vec<Join>>,
}

/// Which cell lies left of / above each cell (cells in row by row order).
pub struct Cells {
    pub left: Vec<Option<usize>>,
    pub above: Vec<Option<usize>>,
}

impl Cells {
    /// From the (row, column) of each cell, sorted row by row.
    pub fn new(cells: &[(usize, usize)]) -> Self {
        let find = |row: usize, col: usize| cells.iter().position(|&c| c == (row, col));
        let left = cells.iter().map(|&(r, c)| c.checked_sub(1).and_then(|c| find(r, c))).collect();
        let above = cells.iter().map(|&(r, c)| r.checked_sub(1).and_then(|r| find(r, c))).collect();
        Self { left, above }
    }

    /// True when no cell has a neighbour on its left or above.
    pub fn alone(&self) -> bool {
        self.left.iter().chain(&self.above).all(Option::is_none)
    }
}

/// Summed cost and weakest sureness of the joins when scan `order[k]` fills cell `k`; `None` when one join cannot
/// be tested. With no join at all the weakest is infinite.
pub fn score(cells: &Cells, joins: &Joins, order: &[usize]) -> Option<(f64, f64)> {
    let (mut total, mut weakest) = (0.0, f64::INFINITY);
    for (k, &s) in order.iter().enumerate() {
        if let Some(l) = cells.left[k] {
            let (cost, sure) = joins.right[order[l]][s]?;
            total += cost;
            weakest = weakest.min(sure);
        }
        if let Some(a) = cells.above[k] {
            let (cost, sure) = joins.below[order[a]][s]?;
            total += cost;
            weakest = weakest.min(sure);
        }
    }
    Some((total, weakest))
}

/// The cheapest order in which every join is at least `min_sure` sure: (cost, weakest, scan of each cell). Depth
/// first, a branch is dropped when it is already dearer than the best so far.
pub fn best(cells: &Cells, joins: &Joins, min_sure: f64) -> Option<(f64, f64, Vec<usize>)> {
    let n = cells.left.len();
    let mut found = None;
    fill(cells, joins, min_sure, &mut Vec::with_capacity(n), &mut vec![false; n], (0.0, f64::INFINITY), &mut found);
    found
}

fn fill(
    cells: &Cells,
    joins: &Joins,
    min_sure: f64,
    order: &mut Vec<usize>,
    used: &mut [bool],
    (total, weakest): (f64, f64),
    found: &mut Option<(f64, f64, Vec<usize>)>,
) {
    if found.as_ref().is_some_and(|f| total >= f.0) {
        return;
    }
    let k = order.len();
    if k == used.len() {
        *found = Some((total, weakest, order.clone()));
        return;
    }
    for s in 0..used.len() {
        if used[s] {
            continue;
        }
        let (mut cost, mut sure) = (total, weakest);
        let mut ok = true;
        let neighbours = [cells.left[k].map(|l| (&joins.right, l)), cells.above[k].map(|a| (&joins.below, a))];
        for (table, other) in neighbours.into_iter().flatten() {
            match table[order[other]][s] {
                Some((c, q)) if q >= min_sure => {
                    cost += c;
                    sure = sure.min(q);
                }
                _ => ok = false,
            }
        }
        if ok {
            used[s] = true;
            order.push(s);
            fill(cells, joins, min_sure, order, used, (cost, sure), found);
            order.pop();
            used[s] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Joins that are cheap (cost 1, sure 0.9) for the listed pairs and dear (cost 9, sure 0.05) for the others.
    fn joins(n: usize, right: &[(usize, usize)], below: &[(usize, usize)]) -> Joins {
        let make = |good: &[(usize, usize)]| {
            (0..n).map(|a| (0..n).map(|b| Some(if good.contains(&(a, b)) { (1.0, 0.9) } else { (9.0, 0.05) })).collect()).collect()
        };
        Joins { right: make(right), below: make(below) }
    }

    #[test]
    fn row_of_three_finds_the_chain() {
        let cells = Cells::new(&[(0, 0), (0, 1), (0, 2)]);
        // true order 2, 0, 1
        let j = joins(3, &[(2, 0), (0, 1)], &[]);
        let (cost, weakest, order) = best(&cells, &j, 0.15).unwrap();
        assert_eq!(order, vec![2, 0, 1]);
        assert!((cost - 2.0).abs() < 1e-9 && (weakest - 0.9).abs() < 1e-9);
        assert_eq!(score(&cells, &j, &[0, 1, 2]).unwrap().1, 0.05);
    }

    #[test]
    fn column_uses_below() {
        let cells = Cells::new(&[(0, 0), (1, 0), (2, 0)]);
        let j = joins(3, &[], &[(1, 2), (2, 0)]);
        assert_eq!(best(&cells, &j, 0.15).unwrap().2, vec![1, 2, 0]);
    }

    #[test]
    fn two_by_two() {
        // true picture: 3 0 / 1 2
        let cells = Cells::new(&[(0, 0), (0, 1), (1, 0), (1, 1)]);
        let j = joins(4, &[(3, 0), (1, 2)], &[(3, 1), (0, 2)]);
        let (_, _, order) = best(&cells, &j, 0.15).unwrap();
        assert_eq!(order, vec![3, 0, 1, 2]);
    }

    #[test]
    fn hole_has_no_joins() {
        // cells R1C1, R1C2, R2C2: the third lies under the second only
        let cells = Cells::new(&[(0, 0), (0, 1), (1, 1)]);
        assert_eq!(cells.left, vec![None, Some(0), None]);
        assert_eq!(cells.above, vec![None, None, Some(1)]);
        let j = joins(3, &[(1, 0)], &[(0, 2)]);
        assert_eq!(best(&cells, &j, 0.15).unwrap().2, vec![1, 0, 2]);
    }

    #[test]
    fn no_sure_order_gives_none() {
        let cells = Cells::new(&[(0, 0), (0, 1), (0, 2)]);
        let j = joins(3, &[], &[]);
        assert!(best(&cells, &j, 0.15).is_none());
    }

    #[test]
    fn untestable_join_is_refused() {
        let cells = Cells::new(&[(0, 0), (0, 1)]);
        let mut j = joins(2, &[(0, 1), (1, 0)], &[]);
        j.right[0][1] = None;
        assert_eq!(best(&cells, &j, 0.15).unwrap().2, vec![1, 0]);
        assert!(score(&cells, &j, &[0, 1]).is_none());
    }

    #[test]
    fn alone_cells() {
        assert!(Cells::new(&[(0, 0), (1, 1)]).alone());
        assert!(!Cells::new(&[(0, 0), (0, 1)]).alone());
    }
}
