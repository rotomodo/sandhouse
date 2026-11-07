//! Laying shapes out in rows by their arrows, as Mermaid and Graphviz do:
//! each shape a row further on than whatever points at it, the rows ordered
//! so arrows cross as little as they can. For Mermaid flowcharts brought
//! in (`from_mermaid`), and for tidying up what's selected (`arrange`).

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use super::{DiagramDoc, ShapeKind};

/// The gap between rows, and between shapes in a row.
const ROW_GAP: f64 = 70.0;
const GAP: f64 = 50.0;
/// How many times the rows are reordered, down and back up.
const SWEEPS: usize = 6;

/// Which way the rows go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Down,
    Up,
    Right,
    Left,
}

/// Lays out the shapes among `ids` (all of them, for none) by the arrows
/// between them, flowing `flow`, with their top left where theirs was.
/// Containers and locked shapes stay where they are.
pub fn arrange(doc: &mut DiagramDoc, ids: &HashSet<Uuid>, flow: Flow) {
    let nodes: Vec<Uuid> = doc
        .shapes
        .iter()
        .filter(|shape| {
            (ids.is_empty() || ids.contains(&shape.id)) && !shape.locked && shape.kind != ShapeKind::Container
        })
        .map(|shape| shape.id)
        .collect();
    if nodes.len() < 2 {
        return;
    }
    let index: HashMap<Uuid, usize> = nodes.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut links: Vec<(usize, usize)> = Vec::new();
    for edge in &doc.edges {
        if let (Some(a), Some(b)) =
            (edge.from.shape.and_then(|id| index.get(&id)), edge.to.shape.and_then(|id| index.get(&id)))
            && a != b
            && !links.contains(&(*a, *b))
        {
            links.push((*a, *b));
        }
    }
    let sizes: Vec<(f64, f64)> =
        nodes.iter().map(|id| doc.shape(*id).map_or((100.0, 60.0), |shape| (shape.w, shape.h))).collect();
    let starts: Vec<(f64, f64)> =
        nodes.iter().map(|id| doc.shape(*id).map_or((0.0, 0.0), |shape| (shape.x, shape.y))).collect();
    let origin = (
        starts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min),
        starts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min),
    );
    let across = matches!(flow, Flow::Right | Flow::Left);
    // Where they were, along the rows, to start the order from.
    let along: Vec<f64> = starts.iter().map(|p| if across { p.1 } else { p.0 }).collect();
    let places = place(&sizes, &links, &along, across);
    // Turn round for up and left, keeping the top left.
    let (max_x, max_y) =
        places.iter().zip(&sizes).fold((0.0_f64, 0.0_f64), |(mx, my), (p, s)| (mx.max(p.0 + s.0), my.max(p.1 + s.1)));
    for ((id, (x, y)), (w, h)) in nodes.iter().zip(places).zip(&sizes) {
        let (x, y) = match flow {
            Flow::Up => (x, max_y - y - h),
            Flow::Left => (max_x - x - w, y),
            _ => (x, y),
        };
        if let Some(shape) = doc.shape_mut(*id) {
            shape.x = (origin.0 + x).round();
            shape.y = (origin.1 + y).round();
        }
    }
}

/// Where each node goes (its top left, from 0, 0), flowing down (or
/// right, `across`), for nodes of `sizes` joined by `links` (from, to).
/// `along`: where they were along the rows, to break ties.
fn place(sizes: &[(f64, f64)], links: &[(usize, usize)], along: &[f64], across: bool) -> Vec<(f64, f64)> {
    let n = sizes.len();
    let rank = ranks(n, links);
    let rows = rank.iter().copied().max().map_or(0, |max| max + 1);
    let mut order: Vec<Vec<usize>> = vec![Vec::new(); rows];
    for node in 0..n {
        order[rank[node]].push(node);
    }
    for row in &mut order {
        row.sort_by(|a, b| along[*a].total_cmp(&along[*b]));
    }
    // Reorder each row by where what it's linked to in the row before (or
    // after) sits: the barycentre method.
    let up: Vec<Vec<usize>> = (0..n).map(|node| links.iter().filter(|l| l.1 == node).map(|l| l.0).collect()).collect();
    let down: Vec<Vec<usize>> =
        (0..n).map(|node| links.iter().filter(|l| l.0 == node).map(|l| l.1).collect()).collect();
    for sweep in 0..SWEEPS {
        let downward = sweep % 2 == 0;
        let range: Vec<usize> =
            if downward { (1..rows).collect() } else { (0..rows.saturating_sub(1)).rev().collect() };
        for r in range {
            let neighbours = if downward { &up } else { &down };
            let other = if downward { r - 1 } else { r + 1 };
            let position: HashMap<usize, usize> = order[other].iter().enumerate().map(|(i, node)| (*node, i)).collect();
            let current: HashMap<usize, usize> = order[r].iter().enumerate().map(|(i, node)| (*node, i)).collect();
            let weight = |node: &usize| -> f64 {
                let seen: Vec<f64> =
                    neighbours[*node].iter().filter_map(|m| position.get(m)).map(|i| *i as f64).collect();
                if seen.is_empty() { current[node] as f64 } else { seen.iter().sum::<f64>() / seen.len() as f64 }
            };
            order[r].sort_by(|a, b| weight(a).total_cmp(&weight(b)));
        }
    }
    // Sizes along and across the flow.
    let length = |node: usize| if across { sizes[node].0 } else { sizes[node].1 };
    let breadth = |node: usize| if across { sizes[node].1 } else { sizes[node].0 };
    let row_widths: Vec<f64> = order
        .iter()
        .map(|row| row.iter().map(|node| breadth(*node)).sum::<f64>() + GAP * row.len().saturating_sub(1) as f64)
        .collect();
    let widest = row_widths.iter().copied().fold(0.0, f64::max);
    let mut places = vec![(0.0, 0.0); n];
    let mut depth = 0.0;
    for (row, width) in order.iter().zip(&row_widths) {
        let deepest = row.iter().map(|node| length(*node)).fold(0.0, f64::max);
        let mut side = (widest - width) / 2.0;
        for node in row {
            // Middle of the row's depth, so different heights line up.
            let at_depth = depth + (deepest - length(*node)) / 2.0;
            places[*node] = if across { (at_depth, side) } else { (side, at_depth) };
            side += breadth(*node) + GAP;
        }
        depth += deepest + ROW_GAP;
    }
    places
}

/// Each node's row: one further on than the furthest of what links to it,
/// leaving out links that would go round in a circle.
fn ranks(n: usize, links: &[(usize, usize)]) -> Vec<usize> {
    // Drop the links that close a loop, found by walking from each node.
    let mut state = vec![0u8; n]; // 0 unseen, 1 on the path, 2 done
    let mut kept: Vec<(usize, usize)> = Vec::new();
    fn walk(node: usize, links: &[(usize, usize)], state: &mut [u8], kept: &mut Vec<(usize, usize)>) {
        state[node] = 1;
        for &(a, b) in links.iter().filter(|l| l.0 == node) {
            match state[b] {
                0 => {
                    kept.push((a, b));
                    walk(b, links, state, kept);
                }
                2 => kept.push((a, b)),
                _ => {} // back to one on the path: a loop
            }
        }
        state[node] = 2;
    }
    // Start from those nothing links to, so the loops broken are the ones
    // that come back.
    let targets: HashSet<usize> = links.iter().map(|l| l.1).collect();
    let roots: Vec<usize> = (0..n).filter(|node| !targets.contains(node)).chain(0..n).collect();
    for node in roots {
        if state[node] == 0 {
            walk(node, links, &mut state, &mut kept);
        }
    }
    let mut rank = vec![0usize; n];
    // Longest path: relax until nothing changes (a loop-free graph settles
    // in at most n rounds).
    for _ in 0..n {
        let mut changed = false;
        for &(a, b) in &kept {
            if rank[b] < rank[a] + 1 {
                rank[b] = rank[a] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::{Edge, End, Shape};

    fn chain() -> DiagramDoc {
        let shapes: Vec<Shape> =
            (0..4).map(|i| Shape::new(ShapeKind::Rect, i as f64 * 7.0, 500.0 - i as f64 * 3.0, 100.0, 50.0)).collect();
        let link = |a: usize, b: usize| Edge::new(End::on(&shapes[a]), End::on(&shapes[b]));
        // 0 → 1 → 3, 0 → 2 → 3, and 3 → 0 back round.
        let edges = vec![link(0, 1), link(0, 2), link(1, 3), link(2, 3), link(3, 0)];
        DiagramDoc { shapes, edges }
    }

    #[test]
    fn rows_follow_the_arrows() {
        let mut doc = chain();
        arrange(&mut doc, &HashSet::new(), Flow::Down);
        let y = |i: usize| doc.shapes[i].y;
        assert!(y(0) < y(1) && y(1) == y(2) && y(2) < y(3), "{:?}", (y(0), y(1), y(2), y(3)));
        // Side by side, not on top of each other.
        assert!((doc.shapes[1].x - doc.shapes[2].x).abs() >= 100.0);
        // Where they were: the top left stays.
        let left = doc.shapes.iter().map(|s| s.x).fold(f64::INFINITY, f64::min);
        let top = doc.shapes.iter().map(|s| s.y).fold(f64::INFINITY, f64::min);
        assert_eq!((left, top), (0.0, 491.0));
    }

    #[test]
    fn flowing_right_and_up() {
        let mut doc = chain();
        arrange(&mut doc, &HashSet::new(), Flow::Right);
        assert!(doc.shapes[0].x < doc.shapes[1].x && doc.shapes[1].x < doc.shapes[3].x);
        let mut doc = chain();
        arrange(&mut doc, &HashSet::new(), Flow::Up);
        assert!(doc.shapes[0].y > doc.shapes[1].y && doc.shapes[1].y > doc.shapes[3].y);
    }

    #[test]
    fn only_whats_picked_moves() {
        let mut doc = chain();
        let before = doc.shapes[3].clone();
        let picked: HashSet<Uuid> = doc.shapes[..3].iter().map(|s| s.id).collect();
        arrange(&mut doc, &picked, Flow::Down);
        assert_eq!(doc.shapes[3], before);
    }
}
