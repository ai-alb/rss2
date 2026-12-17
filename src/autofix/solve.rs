//! Every piece's quarter turn and first place, from matching the pieces against each other
//! (html `afUp`, `afSolve`, 3096-3177).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread;

use super::bed::PageBox;
use super::mask::edge_map;
use super::orient::Orient;
use super::shift::{self, Mask, BIG_STRIP, MAX_STRIP};
use crate::io::thumb::Thumb;

/// Weakest score that counts, and how far it must beat the next best turn.
const MIN_V: f64 = 0.25;
const RATIO: f64 = 1.3;

pub struct Node<'a> {
    pub pic: &'a Thumb,
    pub w: u32,
    pub h: u32,
    pub page: PageBox,
    pub row: usize,
    pub col: usize,
    /// Quarter turn it has now: 0, 90, 180 or 270.
    pub turn: u32,
    /// Already placed: its turn stays.
    pub fixed: bool,
    pub orient: Orient,
}

/// Where a piece's map lies on its parent's map, in map pixels.
pub struct Place {
    pub node: usize,
    pub parent: usize,
    pub x: isize,
    pub y: isize,
}

pub struct Solution {
    /// New quarter turn per node; `None`: no match at all.
    pub turns: Vec<Option<u32>>,
    /// Parent before child.
    pub places: Vec<Place>,
    /// Nodes that hang together without any fixed piece: each may still be turned as a whole.
    pub groups: Vec<Vec<usize>>,
    /// Which way is up is a guess.
    pub guess: bool,
}

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    /// Turn of `b` when `a` is not turned.
    turn: u32,
    score: f64,
    lead: f64,
    strip: f64,
    weak: bool,
}

/// Map pairs are made when first asked for.
struct Maps {
    scale: f64,
    made: Vec<[OnceLock<Mask>; 4]>,
}

impl Maps {
    fn get(&self, nodes: &[Node], k: usize, turn: u32) -> &Mask {
        let n = &nodes[k];
        self.made[k][(turn / 90 % 4) as usize].get_or_init(|| edge_map(n.pic, n.w, n.h, &n.page, turn, self.scale))
    }
}

/// How upright a piece looks at turn `t`. `text`: the letter-shape vote counts too (design D38).
fn upright(n: &Node, t: u32, text: bool) -> f64 {
    let o = &n.orient;
    let vertical = if o.ambiguous { n.turn % 180 == 90 } else { o.vertical };
    let (base, e) = if vertical { (90, o.ev) } else { (0, o.eh) };
    let d = (t + 360 - base) % 360;
    let mut s = if o.ambiguous {
        0.0
    } else if d % 180 == 0 {
        1.0
    } else {
        -1.0
    };
    let e = if o.ambiguous { e * 0.5 } else { e };
    // the vote is 0.0 for an ambiguous piece
    let vote = if text { o.text } else { 0.0 };
    if d == 0 {
        s += e + vote;
    } else if d == 180 {
        s -= e + vote;
    }
    s + if t == n.turn { 0.02 } else { 0.0 }
}

fn find(group: &mut [usize], mut k: usize) -> usize {
    while group[k] != k {
        group[k] = group[group[k]];
        k = group[k];
    }
    k
}

fn pair(nodes: &[Node], maps: &Maps, a: usize, b: usize) -> Edge {
    let base = maps.get(nodes, a, 0);
    let refs: Vec<&Mask> = (0..4).map(|t| maps.get(nodes, b, t * 90)).collect();
    let (n, corr) = shift::raw(base, &refs);
    let mut edge = Edge { a, b, turn: 0, score: 0.0, lead: 0.0, strip: MAX_STRIP, weak: true };
    // edge strips first; only when unsure, scans that overlap almost fully
    for strip in [MAX_STRIP, BIG_STRIP] {
        let mut scored: Vec<(f64, u32)> =
            (0..4).map(|t| (shift::best(base, refs[t], n, &corr[t], strip).v, t as u32 * 90)).collect();
        scored.sort_by(|p, q| q.0.total_cmp(&p.0));
        (edge.score, edge.turn) = scored[0];
        edge.lead = scored[0].0 - scored[1].0;
        if edge.score >= MIN_V && edge.score >= RATIO * scored[1].0 {
            edge.strip = strip;
            edge.weak = false;
            break;
        }
    }
    edge
}

/// `scale`: map pixels per image pixel, one for all pieces. `None` when cancelled.
pub fn solve(nodes: &[Node], scale: f64, cancel: &AtomicBool, say: &dyn Fn(usize, usize)) -> Option<Solution> {
    let count = nodes.len();
    let maps = Maps { scale, made: (0..count).map(|_| Default::default()).collect() };
    let small = count <= 6;
    let (mut edges, mut weak): (Vec<Edge>, Vec<Edge>) = (Vec::new(), Vec::new());
    // second pass: corner neighbours, only for pieces still without a sure match
    for diagonal_pass in [false, true] {
        let mut degree = vec![0; count];
        for e in &edges {
            degree[e.a] += 1;
            degree[e.b] += 1;
        }
        let mut wanted = Vec::new();
        for a in 0..count {
            for b in a + 1..count {
                let (p, q) = (&nodes[a], &nodes[b]);
                if p.fixed && q.fixed || !small && (p.row.abs_diff(q.row) > 1 || p.col.abs_diff(q.col) > 1) {
                    continue;
                }
                let diagonal = !small && p.row != q.row && p.col != q.col;
                if diagonal != diagonal_pass {
                    continue;
                }
                if diagonal && !(!p.fixed && degree[a] == 0 || !q.fixed && degree[b] == 0) {
                    continue;
                }
                wanted.push((a, b));
            }
        }
        // a batch of pairs at a time, one per core; results are taken in pair order
        let cores = thread::available_parallelism().map_or(2, |n| n.get());
        for batch in wanted.chunks(cores.max(1)) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            say(batch[0].0, batch[0].1);
            for edge in crate::par::map(batch.len(), |i| pair(nodes, &maps, batch[i].0, batch[i].1)) {
                if !edge.weak {
                    edges.push(edge);
                } else if edge.score >= MIN_V {
                    weak.push(edge);
                }
            }
        }
    }
    // a piece with no sure match gets its best weak one
    let mut degree = vec![0; count];
    for e in &edges {
        degree[e.a] += 1;
        degree[e.b] += 1;
    }
    weak.sort_by(|p, q| q.score.total_cmp(&p.score));
    for k in 0..count {
        if degree[k] > 0 || nodes[k].fixed {
            continue;
        }
        if let Some(&e) = weak.iter().find(|e| e.a == k || e.b == k) {
            edges.push(e);
            degree[e.a] += 1;
            degree[e.b] += 1;
        }
    }
    // spanning tree, surest first; all fixed pieces are one group
    let mut group: Vec<usize> = (0..count).collect();
    let first_fixed = nodes.iter().position(|n| n.fixed);
    if let Some(root) = first_fixed {
        for k in 0..count {
            if nodes[k].fixed {
                group[k] = root;
            }
        }
    }
    edges.sort_by(|p, q| q.lead.total_cmp(&p.lead));
    let mut links: Vec<Vec<(usize, u32, Edge)>> = vec![Vec::new(); count];
    for &e in &edges {
        let (a, b) = (find(&mut group, e.a), find(&mut group, e.b));
        if a != b {
            group[a] = b;
            links[e.a].push((e.b, e.turn, e));
            links[e.b].push((e.a, (360 - e.turn) % 360, e));
        }
    }
    let mut out = Solution { turns: vec![None; count], places: Vec::new(), groups: Vec::new(), guess: false };
    let mut relative: Vec<Option<u32>> = nodes.iter().map(|n| n.fixed.then_some(n.turn)).collect();
    let mut parent: Vec<Option<(usize, Edge)>> = vec![None; count];
    // the group of the fixed pieces first, then each free group from its first piece
    let mut starts: Vec<Vec<usize>> = vec![(0..count).filter(|&k| nodes[k].fixed).collect()];
    starts.extend((0..count).filter(|&k| !nodes[k].fixed && !links[k].is_empty()).map(|k| vec![k]));
    for start in starts {
        let free = start.first().is_some_and(|&k| !nodes[k].fixed);
        if start.is_empty() || free && relative[start[0]].is_some() {
            continue;
        }
        if free {
            relative[start[0]] = Some(0);
        }
        let mut list = start;
        let mut at = 0;
        while at < list.len() {
            let k = list[at];
            at += 1;
            for &(to, turn, edge) in &links[k] {
                if relative[to].is_none() {
                    relative[to] = relative[k].map(|r| (r + turn) % 360);
                    parent[to] = Some((k, edge));
                    list.push(to);
                }
            }
        }
        let mut up = 0;
        if free {
            let rank = |text: bool| -> Vec<(f64, u32)> {
                let mut scored: Vec<(f64, u32)> = (0..4)
                    .map(|q| {
                        let r = q * 90;
                        let sum: f64 = list.iter().filter_map(|&k| relative[k].map(|t| upright(&nodes[k], (r + t) % 360, text))).sum();
                        (sum, r)
                    })
                    .collect();
                scored.sort_by(|p, q| q.0.total_cmp(&p.0));
                scored
            };
            let scored = rank(true);
            // the letter shapes changed the winner
            let by_text = list.iter().any(|&k| nodes[k].orient.text != 0.0) && rank(false)[0].1 != scored[0].1;
            let votes: Vec<String> = scored.iter().map(|(s, r)| format!("{r}:{s:.2}")).collect();
            let note = if by_text { " (text lines)" } else { "" };
            crate::diag::note(format!("Up vote of {} pieces (turn:score): {}{note}", list.len(), votes.join(" ")));
            up = scored[0].1;
            out.guess |= scored[0].0 - scored[1].0 < 0.3;
            out.groups.push(list.clone());
        }
        for &k in &list {
            out.turns[k] = relative[k].map(|t| (up + t) % 360);
        }
        // places: match each piece with its parent again at the final turns; the matches stand alone, so
        // they run side by side and their results are taken in list order
        let jobs: Vec<(usize, usize, u32, u32, f64)> = list
            .iter()
            .filter_map(|&k| {
                let (p, edge) = parent[k]?;
                if nodes[k].fixed || edge.weak {
                    return None;
                }
                Some((k, p, out.turns[p]?, out.turns[k]?, edge.strip))
            })
            .collect();
        let found = crate::par::map(jobs.len(), |j| {
            let (k, p, tp, tk, strip) = jobs[j];
            let (base, other) = (maps.get(nodes, p, tp), maps.get(nodes, k, tk));
            let (n, corr) = shift::raw(base, &[other]);
            shift::best(base, other, n, &corr[0], strip)
        });
        for (&(k, p, ..), found) in jobs.iter().zip(found) {
            if found.v > 0.0 {
                out.places.push(Place { node: k, parent: p, x: found.x, y: found.y });
            }
        }
    }
    Some(out)
}
