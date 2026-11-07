//! Where things are: a shape's outline (turned, if it is), where an arrow
//! meets it, and the way each arrow goes (`DiagramDoc::route`), which
//! everything that follows a line uses: drawing it, clicking it, its label,
//! what a box drawn across the canvas takes in.

use super::{DiagramDoc, Edge, Head, Rect, Routing, Shape, ShapeKind, Side};

/// A point: x, y.
pub type Pt = (f64, f64);

/// How far an arrow sticks straight out of a fixed side before it turns.
const STUB: f64 = 20.0;

fn distance(a: Pt, b: Pt) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

/// `p` turned `degrees` clockwise (y down) about `about`.
fn turn(p: Pt, about: Pt, degrees: f64) -> Pt {
    if degrees == 0.0 {
        return p;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (dx, dy) = (p.0 - about.0, p.1 - about.1);
    (about.0 + dx * cos - dy * sin, about.1 + dx * sin + dy * cos)
}

/// A shape's outline as corners, from its top left, for those that are
/// polygons; `None` for rectangles, ellipses and the rest.
pub fn outline(kind: ShapeKind, w: f64, h: f64) -> Option<Vec<Pt>> {
    match kind {
        ShapeKind::Diamond => Some(vec![(w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0)]),
        ShapeKind::Parallelogram => {
            let skew = (w * 0.2).min(h * 0.6);
            Some(vec![(skew, 0.0), (w, 0.0), (w - skew, h), (0.0, h)])
        }
        ShapeKind::Hexagon => {
            let cut = (w * 0.2).min(h * 0.5);
            Some(vec![(cut, 0.0), (w - cut, 0.0), (w, h / 2.0), (w - cut, h), (cut, h), (0.0, h / 2.0)])
        }
        ShapeKind::Triangle => Some(vec![(w / 2.0, 0.0), (w, h), (0.0, h)]),
        _ => None,
    }
}

impl Shape {
    pub fn center(&self) -> Pt {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// `p` on the canvas as it'd be if the shape weren't turned.
    pub fn to_local(&self, p: Pt) -> Pt {
        turn(p, self.center(), -self.rotation)
    }

    /// `p`, worked out as if the shape weren't turned, where it is on the
    /// canvas.
    pub fn to_world(&self, p: Pt) -> Pt {
        turn(p, self.center(), self.rotation)
    }

    pub fn contains(&self, p: Pt) -> bool {
        let (px, py) = self.to_local(p);
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    /// Its corners on the canvas, turned with it.
    pub fn corners(&self) -> [Pt; 4] {
        let (x, y, w, h) = (self.x, self.y, self.w, self.h);
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| self.to_world(p))
    }

    /// The upright box around it, turned or not.
    pub fn aabb(&self) -> Rect {
        if self.rotation == 0.0 {
            return (self.x, self.y, self.w, self.h);
        }
        let corners = self.corners();
        let x0 = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let y0 = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let x1 = corners.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let y1 = corners.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// Where a line from the middle toward `toward` leaves the shape's
    /// outline, so arrows stop at the edge rather than the middle.
    pub fn boundary_point(&self, toward: Pt) -> Pt {
        let (cx, cy) = self.center();
        let local = self.to_local(toward);
        let (dx, dy) = (local.0 - cx, local.1 - cy);
        if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
            return (cx, cy);
        }
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        let t = match self.kind {
            ShapeKind::Ellipse | ShapeKind::Cloud => 1.0 / ((dx / a).powi(2) + (dy / b).powi(2)).sqrt(),
            kind => match outline(kind, self.w, self.h) {
                Some(corners) => ray_to_polygon(&corners, (a, b), (dx, dy)).unwrap_or(1.0),
                None => {
                    let tx = if dx.abs() < 1e-9 { f64::INFINITY } else { a / dx.abs() };
                    let ty = if dy.abs() < 1e-9 { f64::INFINITY } else { b / dy.abs() };
                    tx.min(ty)
                }
            },
        };
        self.to_world((cx + dx * t, cy + dy * t))
    }

    /// The middle of `side`, on the canvas.
    pub fn anchor_point(&self, side: Side) -> Pt {
        let (fx, fy) = side.at();
        self.to_world((self.x + self.w * fx, self.y + self.h * fy))
    }

    /// Which way is out of `side`, turned with the shape but kept to the
    /// nearest of right, down, left or up, as elbows only go those ways.
    pub fn anchor_dir(&self, side: Side) -> Pt {
        let (ux, uy) = turn(side.unit(), (0.0, 0.0), self.rotation);
        if ux.abs() >= uy.abs() { (ux.signum(), 0.0) } else { (0.0, uy.signum()) }
    }
}

/// How far along `dir` from the middle (as a multiple of it) a ray meets a
/// polygon's outline: `corners` from the shape's top left, `half` its half
/// width and height.
fn ray_to_polygon(corners: &[Pt], half: Pt, dir: Pt) -> Option<f64> {
    let mut best: Option<f64> = None;
    for i in 0..corners.len() {
        let a = (corners[i].0 - half.0, corners[i].1 - half.1);
        let b = (corners[(i + 1) % corners.len()].0 - half.0, corners[(i + 1) % corners.len()].1 - half.1);
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let denom = dir.0 * ey - dir.1 * ex;
        if denom.abs() < 1e-12 {
            continue;
        }
        let t = (a.0 * ey - a.1 * ex) / denom;
        let u = (a.0 * dir.1 - a.1 * dir.0) / denom;
        if t > 0.0 && (-1e-9..=1.0 + 1e-9).contains(&u) {
            best = Some(best.map_or(t, |was: f64| was.min(t)));
        }
    }
    best
}

/// Where an elbowed or curved arrow leaves and arrives, and which way it
/// goes at each: `d0` out of the start, `d1` into the end (the way it's
/// travelling when it gets there).
struct Facing {
    start: Pt,
    end: Pt,
    d0: Pt,
    d1: Pt,
}

/// A point along the cubic curve through `c` at `t` (0 to 1).
fn cubic(c: &[Pt; 4], t: f64) -> Pt {
    let u = 1.0 - t;
    let (a, b, d, e) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (a * c[0].0 + b * c[1].0 + d * c[2].0 + e * c[3].0, a * c[0].1 + b * c[1].1 + d * c[2].1 + e * c[3].1)
}

/// A unit step to the right of the line from `a` to `b` (y down), or
/// nothing if they're the same point.
fn rightward(a: Pt, b: Pt) -> Pt {
    let length = distance(a, b);
    if length < 1e-9 { (0.0, 0.0) } else { (-(b.1 - a.1) / length, (b.0 - a.0) / length) }
}

/// Right angles from `s`, leaving along `d0`, to `e`, arriving along `d1`.
fn orthogonal(s: Pt, d0: Pt, e: Pt, d1: Pt) -> Vec<Pt> {
    let across0 = d0.1 == 0.0;
    let across1 = d1.1 == 0.0;
    let mut points = match (across0, across1) {
        (true, true) if d0.0 == d1.0 => {
            if (s.1 - e.1).abs() < 0.5 && (e.0 - s.0) * d0.0 > 0.0 {
                vec![s, e]
            } else if (e.0 - s.0) * d0.0 > 0.0 {
                let mid = (s.0 + e.0) / 2.0;
                vec![s, (mid, s.1), (mid, e.1), e]
            } else {
                // Behind where it leaves: out, across, and back in.
                let a = (s.0 + d0.0 * STUB, s.1);
                let b = (e.0 - d1.0 * STUB, e.1);
                let mid = (s.1 + e.1) / 2.0;
                vec![s, a, (a.0, mid), (b.0, mid), b, e]
            }
        }
        (true, true) => {
            // Leaving and arriving the same side's way: round the far side.
            let x = if d0.0 > 0.0 { s.0.max(e.0) + STUB } else { s.0.min(e.0) - STUB };
            vec![s, (x, s.1), (x, e.1), e]
        }
        (false, false) if d0.1 == d1.1 => {
            if (s.0 - e.0).abs() < 0.5 && (e.1 - s.1) * d0.1 > 0.0 {
                vec![s, e]
            } else if (e.1 - s.1) * d0.1 > 0.0 {
                let mid = (s.1 + e.1) / 2.0;
                vec![s, (s.0, mid), (e.0, mid), e]
            } else {
                let a = (s.0, s.1 + d0.1 * STUB);
                let b = (e.0, e.1 - d1.1 * STUB);
                let mid = (s.0 + e.0) / 2.0;
                vec![s, a, (mid, a.1), (mid, b.1), b, e]
            }
        }
        (false, false) => {
            let y = if d0.1 > 0.0 { s.1.max(e.1) + STUB } else { s.1.min(e.1) - STUB };
            vec![s, (s.0, y), (e.0, y), e]
        }
        (true, false) => {
            if (e.0 - s.0) * d0.0 > 0.0 && (e.1 - s.1) * d1.1 > 0.0 {
                vec![s, (e.0, s.1), e]
            } else {
                let a = (s.0 + d0.0 * STUB, s.1);
                let b = (e.0, e.1 - d1.1 * STUB);
                vec![s, a, (a.0, b.1), b, e]
            }
        }
        (false, true) => {
            if (e.1 - s.1) * d0.1 > 0.0 && (e.0 - s.0) * d1.0 > 0.0 {
                vec![s, (s.0, e.1), e]
            } else {
                let a = (s.0, s.1 + d0.1 * STUB);
                let b = (e.0 - d1.0 * STUB, e.1);
                vec![s, a, (b.0, a.1), b, e]
            }
        }
    };
    points.dedup_by(|a, b| distance(*a, *b) < 1e-6);
    points
}

/// The run of an elbow that its handle moves: the middle one, if it isn't
/// the first or the last.
fn middle_run(route: &[Pt]) -> Option<usize> {
    let runs = route.len().checked_sub(1)?;
    let k = runs.checked_sub(1)? / 2;
    (k >= 1 && k + 1 < runs).then_some(k)
}

/// How much of the line to leave off under a head, so a thick line's end
/// doesn't poke out past its tip, in canvas units at line width `width`.
pub fn head_trim(head: Head, width: f64) -> f64 {
    let scale = head_scale(width);
    match head {
        Head::Arrow | Head::Triangle => 8.0 * scale,
        Head::Diamond | Head::DiamondOpen => 14.0 * scale,
        Head::Circle => 6.0 * scale,
        _ => 0.0,
    }
}

/// How much bigger heads are drawn on a thicker line.
pub fn head_scale(width: f64) -> f64 {
    1.0 + (width - 1.5).max(0.0) * 0.35
}

impl DiagramDoc {
    /// The shapes an arrow is stuck to, and its ends' middles (or loose
    /// ends).
    fn ends(&self, edge: &Edge) -> (Option<&Shape>, Option<&Shape>, Pt, Pt) {
        let from = edge.from.shape.and_then(|id| self.shape(id));
        let to = edge.to.shape.and_then(|id| self.shape(id));
        let a = from.map_or((edge.from.x, edge.from.y), Shape::center);
        let b = to.map_or((edge.to.x, edge.to.y), Shape::center);
        (from, to, a, b)
    }

    /// The points an arrow's line goes through, first to last: where it
    /// leaves the first shape (or its loose end), any corners, and where it
    /// meets the second. A curve comes as many points close together, so
    /// everything that follows a line (drawing it, clicking it, its label)
    /// follows a curve the same way.
    pub fn route(&self, edge: &Edge) -> Vec<Pt> {
        match edge.routing {
            Routing::Straight => {
                let (from, to, a, b) = self.ends(edge);
                let first = edge.points.first().copied().unwrap_or(b);
                let last = edge.points.last().copied().unwrap_or(a);
                let start = match (from, edge.from.anchor) {
                    (Some(shape), Some(side)) => shape.anchor_point(side),
                    (Some(shape), None) => shape.boundary_point(first),
                    (None, _) => a,
                };
                let end = match (to, edge.to.anchor) {
                    (Some(shape), Some(side)) => shape.anchor_point(side),
                    (Some(shape), None) => shape.boundary_point(last),
                    (None, _) => b,
                };
                let mut route = vec![start];
                route.extend(edge.points.iter().copied());
                route.push(end);
                route
            }
            Routing::Elbow => {
                let mut route = self.elbow(edge);
                if let Some(k) = middle_run(&route) {
                    let across = (route[k].0 - route[k + 1].0).abs() < 1e-6;
                    for point in &mut route[k..=k + 1] {
                        if across {
                            point.0 += edge.bend;
                        } else {
                            point.1 += edge.bend;
                        }
                    }
                }
                route
            }
            Routing::Curved => {
                let c = self.curve(edge, edge.bend);
                // Enough points to look smooth however far it's zoomed.
                let length = distance(c[0], c[1]) + distance(c[1], c[2]) + distance(c[2], c[3]);
                let steps = (length / 8.0).clamp(12.0, 64.0) as usize;
                (0..=steps).map(|i| cubic(&c, i as f64 / steps as f64)).collect()
            }
        }
    }

    fn facing(&self, edge: &Edge) -> Facing {
        let (from, to, a, b) = self.ends(edge);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let half = |shape: Option<&Shape>| shape.map_or((0.0, 0.0), |s| (s.w / 2.0, s.h / 2.0));
        let (ha, hb) = (half(from), half(to));
        // Unfixed ends leave and arrive by the sides facing each other,
        // along whichever way they're further apart.
        let (mut f, dir) = if dx.abs() >= dy.abs() {
            let sign = if dx == 0.0 { 1.0 } else { dx.signum() };
            (
                Facing {
                    start: (a.0 + sign * ha.0, a.1),
                    end: (b.0 - sign * hb.0, b.1),
                    d0: (sign, 0.0),
                    d1: (sign, 0.0),
                },
                (sign, 0.0),
            )
        } else {
            let sign = dy.signum();
            (
                Facing {
                    start: (a.0, a.1 + sign * ha.1),
                    end: (b.0, b.1 - sign * hb.1),
                    d0: (0.0, sign),
                    d1: (0.0, sign),
                },
                (0.0, sign),
            )
        };
        // A turned shape's facing side isn't upright: from its outline.
        if let (Some(shape), None) = (from, edge.from.anchor)
            && shape.rotation != 0.0
        {
            f.start = shape.boundary_point((a.0 + dir.0 * 1e6, a.1 + dir.1 * 1e6));
        }
        if let (Some(shape), None) = (to, edge.to.anchor)
            && shape.rotation != 0.0
        {
            f.end = shape.boundary_point((b.0 - dir.0 * 1e6, b.1 - dir.1 * 1e6));
        }
        if let (Some(shape), Some(side)) = (from, edge.from.anchor) {
            f.start = shape.anchor_point(side);
            f.d0 = shape.anchor_dir(side);
        }
        if let (Some(shape), Some(side)) = (to, edge.to.anchor) {
            f.end = shape.anchor_point(side);
            let out = shape.anchor_dir(side);
            f.d1 = (-out.0, -out.1);
        }
        f
    }

    /// An elbow's corners, before its handle's bend.
    fn elbow(&self, edge: &Edge) -> Vec<Pt> {
        let Facing { start, end, d0, d1 } = self.facing(edge);
        orthogonal(start, d0, end, d1)
    }

    /// A curved arrow's four control points, bent `bend` sideways.
    fn curve(&self, edge: &Edge, bend: f64) -> [Pt; 4] {
        let Facing { start, end, d0, d1 } = self.facing(edge);
        let reach = (distance(start, end) / 2.0).max(20.0);
        // Moving both middle points sideways by s moves the curve's middle
        // by three quarters of s.
        let (nx, ny) = rightward(start, end);
        let (sx, sy) = (nx * bend / 0.75, ny * bend / 0.75);
        [
            start,
            (start.0 + d0.0 * reach + sx, start.1 + d0.1 * reach + sy),
            (end.0 - d1.0 * reach + sx, end.1 - d1.1 * reach + sy),
            end,
        ]
    }

    /// Where the handle that bends an arrow sits: the middle of a curve, or
    /// of an elbow's middle run. `None` for a straight arrow (which bends
    /// at its `points` instead), or an elbow with no middle run.
    pub fn bend_point(&self, edge: &Edge) -> Option<Pt> {
        match edge.routing {
            Routing::Straight => None,
            Routing::Elbow => {
                let route = self.route(edge);
                middle_run(&route).map(|k| ((route[k].0 + route[k + 1].0) / 2.0, (route[k].1 + route[k + 1].1) / 2.0))
            }
            Routing::Curved => Some(cubic(&self.curve(edge, edge.bend), 0.5)),
        }
    }

    /// The bend that puts an arrow's handle (`bend_point`) as near `at` as
    /// it can go.
    pub fn bend_toward(&self, edge: &Edge, at: Pt) -> f64 {
        match edge.routing {
            Routing::Straight => 0.0,
            Routing::Elbow => {
                let route = self.elbow(edge);
                match middle_run(&route) {
                    Some(k) if (route[k].0 - route[k + 1].0).abs() < 1e-6 => at.0 - route[k].0,
                    Some(k) => at.1 - route[k].1,
                    None => 0.0,
                }
            }
            Routing::Curved => {
                let c = self.curve(edge, 0.0);
                let middle = cubic(&c, 0.5);
                let (nx, ny) = rightward(c[0], c[3]);
                (at.0 - middle.0) * nx + (at.1 - middle.1) * ny
            }
        }
    }

    /// Where an arrow's label sits: halfway along its line.
    pub fn label_point(&self, edge: &Edge) -> Pt {
        let points = self.route(edge);
        let lengths: Vec<f64> = points.windows(2).map(|pair| distance(pair[0], pair[1])).collect();
        let total: f64 = lengths.iter().sum();
        let mut left = total / 2.0;
        for (pair, length) in points.windows(2).zip(&lengths) {
            if left <= *length && *length > 0.0 {
                let t = left / length;
                return (pair[0].0 + (pair[1].0 - pair[0].0) * t, pair[0].1 + (pair[1].1 - pair[0].1) * t);
            }
            left -= length;
        }
        points[0]
    }
}

/// How far `at` is from the nearest part of a line through `route` (an
/// arrow's, from `DiagramDoc::route`).
pub fn distance_to_route(route: &[Pt], at: Pt) -> f64 {
    route
        .windows(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = dx * dx + dy * dy;
            let t =
                if length == 0.0 { 0.0 } else { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / length).clamp(0.0, 1.0) };
            let (px, py) = (a.0 + dx * t, a.1 + dy * t);
            ((at.0 - px).powi(2) + (at.1 - py).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}
