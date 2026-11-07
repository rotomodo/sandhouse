//! Lining up with other shapes, as in Figma and draw.io: a shape being
//! moved or resized snaps to the edges and middles of the shapes around
//! it when it comes close, and a line shows what it's lined up with. Alt
//! held lets it go anywhere.

use models::diagram::Rect;

/// A line to draw: across (`vertical` false: y is `at`, from x `from` to
/// `to`) or down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Guide {
    pub vertical: bool,
    pub at: f64,
    pub from: f64,
    pub to: f64,
}

/// A box's left, middle and right (or top, middle and bottom).
fn lines(start: f64, size: f64) -> [f64; 3] {
    [start, start + size / 2.0, start + size]
}

/// How far to move `moving` (each way, or `None` to leave it) so one of its
/// edges or middles meets one of `others`' within `reach`, and the guides
/// to show for it.
pub(super) fn snap_box(moving: Rect, others: &[Rect], reach: f64) -> (Option<f64>, Option<f64>, Vec<Guide>) {
    let (x, y, w, h) = moving;
    let best = |mine: [f64; 3], theirs: &dyn Fn(&Rect) -> [f64; 3]| -> Option<f64> {
        let mut best: Option<f64> = None;
        for other in others {
            for a in mine {
                for b in theirs(other) {
                    let d = b - a;
                    if d.abs() <= reach && best.is_none_or(|was| d.abs() < was.abs()) {
                        best = Some(d);
                    }
                }
            }
        }
        best
    };
    let dx = best(lines(x, w), &|r| lines(r.0, r.2));
    let dy = best(lines(y, h), &|r| lines(r.1, r.3));
    let placed = (x + dx.unwrap_or(0.0), y + dy.unwrap_or(0.0), w, h);
    (dx, dy, guides_for(placed, others, dx.is_some(), dy.is_some()))
}

/// The lines `placed` now shares with `others`, down (`across`) and across
/// (`down`), each spanning both.
pub(super) fn guides_for(placed: Rect, others: &[Rect], across: bool, down: bool) -> Vec<Guide> {
    let (x, y, w, h) = placed;
    let mut guides: Vec<Guide> = Vec::new();
    let mut add = |guide: Guide| {
        if let Some(same) = guides.iter_mut().find(|g| g.vertical == guide.vertical && (g.at - guide.at).abs() < 0.5) {
            same.from = same.from.min(guide.from);
            same.to = same.to.max(guide.to);
        } else {
            guides.push(guide);
        }
    };
    for other in others {
        if across {
            for a in lines(x, w) {
                if lines(other.0, other.2).iter().any(|b| (a - b).abs() < 0.5) {
                    add(Guide { vertical: true, at: a, from: y.min(other.1), to: (y + h).max(other.1 + other.3) });
                }
            }
        }
        if down {
            for a in lines(y, h) {
                if lines(other.1, other.3).iter().any(|b| (a - b).abs() < 0.5) {
                    add(Guide { vertical: false, at: a, from: x.min(other.0), to: (x + w).max(other.0 + other.2) });
                }
            }
        }
    }
    guides
}

/// How far to move one edge at `at` (an x, or a y with `vertical` false)
/// to meet a line of `others` within `reach`.
pub(super) fn snap_line(at: f64, others: &[Rect], vertical: bool, reach: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for other in others {
        let theirs = if vertical { lines(other.0, other.2) } else { lines(other.1, other.3) };
        for b in theirs {
            let d = b - at;
            if d.abs() <= reach && best.is_none_or(|was| d.abs() < was.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_the_nearest_edge_or_middle() {
        let others = [(0.0, 0.0, 100.0, 50.0)];
        // 3 right of the other's left edge, far below it.
        let (dx, dy, guides) = snap_box((3.0, 300.0, 40.0, 40.0), &others, 6.0);
        assert_eq!((dx, dy), (Some(-3.0), None));
        assert_eq!(guides, vec![Guide { vertical: true, at: 0.0, from: 0.0, to: 340.0 }]);
        // Middles line up too.
        let (dx, _, _) = snap_box((28.0, 300.0, 40.0, 40.0), &others, 6.0);
        assert_eq!(dx, Some(2.0));
        // Too far: nothing.
        assert_eq!(snap_box((20.0, 300.0, 40.0, 40.0), &others, 6.0).0, None);
    }

    #[test]
    fn one_edge_snaps_alone() {
        let others = [(0.0, 0.0, 100.0, 50.0)];
        assert_eq!(snap_line(97.0, &others, true, 6.0), Some(3.0));
        assert_eq!(snap_line(24.0, &others, false, 6.0), Some(1.0));
    }
}
