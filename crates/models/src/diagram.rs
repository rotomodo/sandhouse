//! Diagram spaces' diagrams: shapes on a canvas and the arrows between
//! them, draw.io style but simpler. A diagram is saved whole
//! (`DiagramDoc`, a JSON column), with a version that goes up on every
//! save.
//!
//! Two people can draw at once: a save says which version it started from,
//! and if someone saved in between it's refused with theirs, which the
//! browser merges with its own (`DiagramDoc::merge`, shape by shape and
//! arrow by arrow) and saves again.
//!
//! Coordinates are canvas units (pixels at 100%), y down. Shapes are drawn
//! in the order they're listed, so the last is on top.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{merge, slug::slug_enum, user::PublicUser};

pub const MAX_TITLE: usize = 120;
pub const MAX_SHAPES: usize = 1000;
pub const MAX_EDGES: usize = 2000;
pub const MAX_TEXT: usize = 2000;
/// How far from the origin anything may be, either way.
pub const MAX_COORD: f64 = 1_000_000.0;
pub const MIN_SIZE: f64 = 4.0;
pub const MAX_SIZE: f64 = 100_000.0;

slug_enum! {
    /// What a shape looks like. `ALL` is in the order the toolbar offers
    /// them; the slugs are their wire names.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum ShapeKind {
        Rect = "rect" { label: "Rectangle" },
        Rounded = "rounded" { label: "Rounded rectangle" },
        Ellipse = "ellipse" { label: "Ellipse" },
        Diamond = "diamond" { label: "Decision" },
        Parallelogram = "parallelogram" { label: "Input / output" },
        Cylinder = "cylinder" { label: "Database" },
        /// A sticky note, yellow unless filled otherwise.
        Note = "note" { label: "Sticky note" },
        /// Just text, with no outline.
        Text = "text" { label: "Text" },
    }
}

impl ShapeKind {
    /// The size it's dropped in at with a click.
    pub fn default_size(self) -> (f64, f64) {
        match self {
            ShapeKind::Ellipse => (120.0, 80.0),
            ShapeKind::Diamond => (120.0, 90.0),
            ShapeKind::Cylinder => (90.0, 100.0),
            ShapeKind::Note => (140.0, 120.0),
            ShapeKind::Text => (120.0, 40.0),
            _ => (140.0, 70.0),
        }
    }

    /// Which key picks it in the editor.
    pub fn key(self) -> Option<char> {
        match self {
            ShapeKind::Rect => Some('r'),
            ShapeKind::Ellipse => Some('o'),
            ShapeKind::Diamond => Some('d'),
            ShapeKind::Note => Some('n'),
            ShapeKind::Text => Some('t'),
            _ => None,
        }
    }
}

slug_enum! {
    /// How big a shape's or arrow's text is.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum TextSize {
        Small = "small" { label: "S" },
        #[default]
        Medium = "medium" { label: "M" },
        Large = "large" { label: "L" },
    }
}

impl TextSize {
    pub fn px(self) -> u32 {
        match self {
            TextSize::Small => 12,
            TextSize::Medium => 14,
            TextSize::Large => 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub id: Uuid,
    pub kind: ShapeKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub text: String,
    /// `#rrggbb`, or `None` for the theme's (or a note's yellow).
    #[serde(default)]
    pub fill: Option<String>,
    /// `#rrggbb`, or `None` for the theme's text color. Text too.
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default)]
    pub text_size: TextSize,
    #[serde(default)]
    pub bold: bool,
}

impl Shape {
    pub fn new(kind: ShapeKind, x: f64, y: f64, w: f64, h: f64) -> Shape {
        Shape {
            id: Uuid::new_v4(),
            kind,
            x,
            y,
            w,
            h,
            text: String::new(),
            fill: None,
            stroke: None,
            text_size: TextSize::default(),
            bold: false,
        }
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    /// Where a line from the middle toward `toward` leaves the shape's
    /// outline, so arrows stop at the edge rather than the middle.
    pub fn boundary_point(&self, toward: (f64, f64)) -> (f64, f64) {
        let (cx, cy) = self.center();
        let (dx, dy) = (toward.0 - cx, toward.1 - cy);
        if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
            return (cx, cy);
        }
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        let t = match self.kind {
            ShapeKind::Ellipse => 1.0 / ((dx / a).powi(2) + (dy / b).powi(2)).sqrt(),
            ShapeKind::Diamond => 1.0 / (dx.abs() / a + dy.abs() / b),
            _ => {
                let tx = if dx.abs() < 1e-9 { f64::INFINITY } else { a / dx.abs() };
                let ty = if dy.abs() < 1e-9 { f64::INFINITY } else { b / dy.abs() };
                tx.min(ty)
            }
        };
        (cx + dx * t, cy + dy * t)
    }
}

/// One end of an arrow: stuck to a shape, or loose at a point. A loose end
/// keeps `x`, `y`; a stuck one's are where it last was, and ignored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct End {
    #[serde(default)]
    pub shape: Option<Uuid>,
    pub x: f64,
    pub y: f64,
}

impl End {
    pub fn at(x: f64, y: f64) -> End {
        End { shape: None, x, y }
    }

    pub fn on(shape: &Shape) -> End {
        let (x, y) = shape.center();
        End { shape: Some(shape.id), x, y }
    }
}

slug_enum! {
    /// Which ends of an arrow have heads.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Arrow {
        None = "none" { label: "No arrowheads" },
        #[default]
        End = "end" { label: "Arrowhead at the end" },
        Both = "both" { label: "Arrowheads at both ends" },
    }
}

slug_enum! {
    /// How an arrow gets from one end to the other.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Routing {
        Straight = "straight",
        /// Right angles only, like draw.io's default.
        #[default]
        Elbow = "elbow",
        /// A smooth S-curve, leaving and arriving square to the sides the
        /// shapes face each other by.
        Curved = "curved",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub id: Uuid,
    pub from: End,
    pub to: End,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default)]
    pub dashed: bool,
    #[serde(default)]
    pub arrow: Arrow,
    #[serde(default)]
    pub routing: Routing,
    /// How far the middle is pulled off its usual place, by dragging its
    /// handle: an elbow's middle run, along the way it's going (right or
    /// down when positive); a curve's middle, sideways (to the right,
    /// looking from start to end). Ignored when straight.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bend: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Edge {
    pub fn new(from: End, to: End) -> Edge {
        Edge {
            id: Uuid::new_v4(),
            from,
            to,
            label: String::new(),
            stroke: None,
            dashed: false,
            arrow: Arrow::default(),
            routing: Routing::default(),
            bend: 0.0,
        }
    }
}

/// Where an elbowed or curved arrow leaves and arrives: the middles of the
/// sides its shapes (or loose ends) face each other by, along whichever way
/// they're further apart, and which way that is (`dir`, a unit step from
/// the first toward the second).
struct Facing {
    start: (f64, f64),
    end: (f64, f64),
    dir: (f64, f64),
}

/// A point along the cubic curve through `c` at `t` (0 to 1).
fn cubic(c: &[(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let (a, b, d, e) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (a * c[0].0 + b * c[1].0 + d * c[2].0 + e * c[3].0, a * c[0].1 + b * c[1].1 + d * c[2].1 + e * c[3].1)
}

/// A unit step to the right of the line from `a` to `b` (y down), or
/// nothing if they're the same point.
fn rightward(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let length = distance(a, b);
    if length < 1e-9 { (0.0, 0.0) } else { (-(b.1 - a.1) / length, (b.0 - a.0) / length) }
}

/// A whole diagram.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagramDoc {
    #[serde(default)]
    pub shapes: Vec<Shape>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

/// A rectangle: x, y, width, height.
pub type Rect = (f64, f64, f64, f64);

impl DiagramDoc {
    pub fn shape(&self, id: Uuid) -> Option<&Shape> {
        self.shapes.iter().find(|shape| shape.id == id)
    }

    pub fn shape_mut(&mut self, id: Uuid) -> Option<&mut Shape> {
        self.shapes.iter_mut().find(|shape| shape.id == id)
    }

    pub fn edge(&self, id: Uuid) -> Option<&Edge> {
        self.edges.iter().find(|edge| edge.id == id)
    }

    pub fn edge_mut(&mut self, id: Uuid) -> Option<&mut Edge> {
        self.edges.iter_mut().find(|edge| edge.id == id)
    }

    /// The topmost shape under a point.
    pub fn shape_at(&self, point: (f64, f64)) -> Option<&Shape> {
        self.shapes.iter().rev().find(|shape| shape.contains(point))
    }

    /// Removes shapes and arrows by id, and any arrow left without a shape
    /// it was stuck to.
    pub fn remove(&mut self, ids: &HashSet<Uuid>) {
        self.shapes.retain(|shape| !ids.contains(&shape.id));
        self.edges.retain(|edge| !ids.contains(&edge.id));
        self.drop_dangling();
    }

    /// Drops arrows stuck to shapes that aren't there.
    fn drop_dangling(&mut self) {
        let shapes: HashSet<Uuid> = self.shapes.iter().map(|shape| shape.id).collect();
        let ok = |end: &End| end.shape.is_none_or(|id| shapes.contains(&id));
        self.edges.retain(|edge| ok(&edge.from) && ok(&edge.to));
    }

    /// The points an arrow's line goes through, first to last: where it
    /// leaves the first shape (or its loose end), any corners, and where it
    /// meets the second. A curve comes as many points close together, so
    /// everything that follows a line (drawing it, clicking it, its label)
    /// follows a curve the same way.
    pub fn route(&self, edge: &Edge) -> Vec<(f64, f64)> {
        match edge.routing {
            Routing::Straight => {
                let from = edge.from.shape.and_then(|id| self.shape(id));
                let to = edge.to.shape.and_then(|id| self.shape(id));
                let a = from.map_or((edge.from.x, edge.from.y), Shape::center);
                let b = to.map_or((edge.to.x, edge.to.y), Shape::center);
                let start = from.map_or(a, |shape| shape.boundary_point(b));
                let end = to.map_or(b, |shape| shape.boundary_point(a));
                vec![start, end]
            }
            Routing::Elbow => {
                let Facing { start, end, dir } = self.facing(edge);
                if dir.0 != 0.0 {
                    if (start.1 - end.1).abs() < 0.5 {
                        return vec![start, end];
                    }
                    let mid = (start.0 + end.0) / 2.0 + edge.bend;
                    vec![start, (mid, start.1), (mid, end.1), end]
                } else {
                    if (start.0 - end.0).abs() < 0.5 {
                        return vec![start, end];
                    }
                    let mid = (start.1 + end.1) / 2.0 + edge.bend;
                    vec![start, (start.0, mid), (end.0, mid), end]
                }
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
        let from = edge.from.shape.and_then(|id| self.shape(id));
        let to = edge.to.shape.and_then(|id| self.shape(id));
        let a = from.map_or((edge.from.x, edge.from.y), Shape::center);
        let b = to.map_or((edge.to.x, edge.to.y), Shape::center);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let half = |shape: Option<&Shape>| shape.map_or((0.0, 0.0), |s| (s.w / 2.0, s.h / 2.0));
        let (ha, hb) = (half(from), half(to));
        if dx.abs() >= dy.abs() {
            let sign = dx.signum();
            Facing { start: (a.0 + sign * ha.0, a.1), end: (b.0 - sign * hb.0, b.1), dir: (sign, 0.0) }
        } else {
            let sign = dy.signum();
            Facing { start: (a.0, a.1 + sign * ha.1), end: (b.0, b.1 - sign * hb.1), dir: (0.0, sign) }
        }
    }

    /// A curved arrow's four control points, bent `bend` sideways.
    fn curve(&self, edge: &Edge, bend: f64) -> [(f64, f64); 4] {
        let Facing { start, end, dir } = self.facing(edge);
        let along = ((end.0 - start.0) * dir.0 + (end.1 - start.1) * dir.1).abs();
        let reach = (along / 2.0).max(20.0);
        // Moving both middle points sideways by s moves the curve's middle
        // by three quarters of s.
        let (nx, ny) = rightward(start, end);
        let (sx, sy) = (nx * bend / 0.75, ny * bend / 0.75);
        [
            start,
            (start.0 + dir.0 * reach + sx, start.1 + dir.1 * reach + sy),
            (end.0 - dir.0 * reach + sx, end.1 - dir.1 * reach + sy),
            end,
        ]
    }

    /// Where the handle that bends an arrow sits: the middle of a curve, or
    /// of an elbow's middle run. `None` for a straight arrow, or an elbow
    /// with no corners.
    pub fn bend_point(&self, edge: &Edge) -> Option<(f64, f64)> {
        match edge.routing {
            Routing::Straight => None,
            Routing::Elbow => {
                let route = self.route(edge);
                (route.len() == 4).then(|| ((route[1].0 + route[2].0) / 2.0, (route[1].1 + route[2].1) / 2.0))
            }
            Routing::Curved => Some(cubic(&self.curve(edge, edge.bend), 0.5)),
        }
    }

    /// The bend that puts an arrow's handle (`bend_point`) as near `at` as
    /// it can go.
    pub fn bend_toward(&self, edge: &Edge, at: (f64, f64)) -> f64 {
        match edge.routing {
            Routing::Straight => 0.0,
            Routing::Elbow => {
                let Facing { start, end, dir } = self.facing(edge);
                if dir.0 != 0.0 { at.0 - (start.0 + end.0) / 2.0 } else { at.1 - (start.1 + end.1) / 2.0 }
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
    pub fn label_point(&self, edge: &Edge) -> (f64, f64) {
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

    /// The shapes among `ids`, with the arrows between them and those among
    /// `ids` not stuck to a shape left out, as a drawing of their own: what
    /// copying a selection takes.
    pub fn part(&self, ids: &HashSet<Uuid>) -> DiagramDoc {
        let shapes: Vec<Shape> = self.shapes.iter().filter(|shape| ids.contains(&shape.id)).cloned().collect();
        let inside: HashSet<Uuid> = shapes.iter().map(|shape| shape.id).collect();
        let ok = |end: &End| end.shape.is_none_or(|id| inside.contains(&id));
        let edges = self
            .edges
            .iter()
            .filter(|edge| {
                let between = edge.from.shape.is_some_and(|id| inside.contains(&id))
                    && edge.to.shape.is_some_and(|id| inside.contains(&id));
                (ids.contains(&edge.id) || between) && ok(&edge.from) && ok(&edge.to)
            })
            .cloned()
            .collect();
        DiagramDoc { shapes, edges }
    }

    /// A copy with new ids throughout, its arrows stuck to the copied
    /// shapes, moved by `offset`: for pasting it beside the original.
    pub fn copied(&self, offset: (f64, f64)) -> DiagramDoc {
        let mut ids: HashMap<Uuid, Uuid> = HashMap::new();
        let shapes: Vec<Shape> = self
            .shapes
            .iter()
            .map(|shape| {
                let id = Uuid::new_v4();
                ids.insert(shape.id, id);
                Shape { id, x: shape.x + offset.0, y: shape.y + offset.1, ..shape.clone() }
            })
            .collect();
        let end = |end: &End| End {
            shape: end.shape.and_then(|id| ids.get(&id).copied()),
            x: end.x + offset.0,
            y: end.y + offset.1,
        };
        let edges: Vec<Edge> = self
            .edges
            .iter()
            .map(|edge| Edge { id: Uuid::new_v4(), from: end(&edge.from), to: end(&edge.to), ..edge.clone() })
            .collect();
        DiagramDoc { shapes, edges }
    }

    /// Moves the shapes among `ids` to the top of the pile (`to_front`) or
    /// the bottom, in the order they were.
    pub fn restack(&mut self, ids: &HashSet<Uuid>, to_front: bool) {
        let (picked, rest): (Vec<Shape>, Vec<Shape>) = self.shapes.drain(..).partition(|shape| ids.contains(&shape.id));
        self.shapes =
            if to_front { rest.into_iter().chain(picked).collect() } else { picked.into_iter().chain(rest).collect() };
    }

    /// The shapes, then the arrows, wholly inside the box with corners `a`
    /// and `b` (either way round): what a drag across them picks.
    pub fn within(&self, a: (f64, f64), b: (f64, f64)) -> Vec<Uuid> {
        let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
        let (x1, y1) = (a.0.max(b.0), a.1.max(b.1));
        let inside = |p: (f64, f64)| p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1;
        let shapes = self
            .shapes
            .iter()
            .filter(|shape| inside((shape.x, shape.y)) && inside((shape.x + shape.w, shape.y + shape.h)));
        let edges = self.edges.iter().filter(|edge| self.route(edge).iter().all(|p| inside(*p)));
        shapes.map(|shape| shape.id).chain(edges.map(|edge| edge.id)).collect()
    }

    /// What everything covers, or `None` for an empty diagram.
    pub fn bounds(&self) -> Option<Rect> {
        let mut points: Vec<(f64, f64)> = Vec::new();
        for shape in &self.shapes {
            points.push((shape.x, shape.y));
            points.push((shape.x + shape.w, shape.y + shape.h));
        }
        for edge in &self.edges {
            points.extend(self.route(edge));
        }
        let first = points.first()?;
        let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0, first.1);
        for (x, y) in points {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        Some((x0, y0, x1 - x0, y1 - y0))
    }

    /// Checks a diagram before it's saved. The browser and the server both
    /// run it.
    pub fn validate(&self) -> Result<(), String> {
        if self.shapes.len() > MAX_SHAPES {
            return Err(format!("a diagram holds at most {MAX_SHAPES} shapes"));
        }
        if self.edges.len() > MAX_EDGES {
            return Err(format!("a diagram holds at most {MAX_EDGES} arrows"));
        }
        let mut ids = HashSet::new();
        let coord = |v: f64| v.is_finite() && v.abs() <= MAX_COORD;
        let size = |v: f64| v.is_finite() && (MIN_SIZE..=MAX_SIZE).contains(&v);
        for shape in &self.shapes {
            if !ids.insert(shape.id) {
                return Err("two things in the diagram have the same id".into());
            }
            if !coord(shape.x) || !coord(shape.y) || !size(shape.w) || !size(shape.h) {
                return Err("a shape is out of bounds".into());
            }
            if shape.text.chars().count() > MAX_TEXT {
                return Err(format!("a shape's text is at most {MAX_TEXT} characters"));
            }
            check_color(shape.fill.as_deref())?;
            check_color(shape.stroke.as_deref())?;
        }
        let shapes: HashSet<Uuid> = self.shapes.iter().map(|shape| shape.id).collect();
        for edge in &self.edges {
            if !ids.insert(edge.id) {
                return Err("two things in the diagram have the same id".into());
            }
            for end in [&edge.from, &edge.to] {
                if !coord(end.x) || !coord(end.y) {
                    return Err("an arrow is out of bounds".into());
                }
                if end.shape.is_some_and(|id| !shapes.contains(&id)) {
                    return Err("an arrow is stuck to a shape that isn't there".into());
                }
            }
            if !coord(edge.bend) {
                return Err("an arrow is bent out of bounds".into());
            }
            if edge.label.chars().count() > MAX_TEXT {
                return Err(format!("an arrow's label is at most {MAX_TEXT} characters"));
            }
            check_color(edge.stroke.as_deref())?;
        }
        Ok(())
    }

    /// Puts together what two people did to the same diagram: `mine` and
    /// `theirs` both started from `base`. Anything I added, changed or
    /// removed since `base` goes my way; everything else is as they have
    /// it. The order (what's on top) is theirs, with what only I have
    /// slotted in after what it followed in mine.
    pub fn merge(base: &DiagramDoc, mine: &DiagramDoc, theirs: &DiagramDoc) -> DiagramDoc {
        let mut merged = DiagramDoc {
            shapes: merge::merge_list(&base.shapes, &mine.shapes, &theirs.shapes, |shape| shape.id),
            edges: merge::merge_list(&base.edges, &mine.edges, &theirs.edges, |edge| edge.id),
        };
        merged.drop_dangling();
        merged
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

/// How far `at` is from the nearest part of a line through `route` (an
/// arrow's, from `DiagramDoc::route`).
pub fn distance_to_route(route: &[(f64, f64)], at: (f64, f64)) -> f64 {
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

/// `#rrggbb`, or none.
fn check_color(color: Option<&str>) -> Result<(), String> {
    match color {
        None => Ok(()),
        Some(color) if is_color(color) => Ok(()),
        Some(_) => Err("colors are #rrggbb".into()),
    }
}

pub fn is_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// A diagram, as its space lists it: with the drawing itself, small enough
/// to show a thumbnail of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagramSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub doc: DiagramDoc,
    pub updated_at: DateTime<Utc>,
    /// `None` if they've since deleted their account, or nobody's saved it.
    pub updated_by: Option<PublicUser>,
}

/// A diagram, to draw on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diagram {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub doc: DiagramDoc,
    pub version: i32,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
    pub trashed_at: Option<DateTime<Utc>>,
}

/// What came of a save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Saved {
    /// It's saved, as this version.
    Saved { version: i32 },
    /// Someone saved first: here's theirs, to merge with and try again.
    Behind { latest: Diagram },
}

/// A diagram in the board's trash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedDiagram {
    pub id: Uuid,
    pub space_id: Uuid,
    pub space_title: String,
    pub title: String,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}

/// A trimmed title, or why it won't do.
pub fn validate_title(title: &str) -> Result<(), String> {
    crate::space::check_title(title, MAX_TITLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    fn rect(x: f64, y: f64) -> Shape {
        Shape::new(ShapeKind::Rect, x, y, 100.0, 50.0)
    }

    #[test]
    fn arrows_stop_at_the_outline() {
        let shape = rect(0.0, 0.0);
        assert_eq!(shape.boundary_point((500.0, 25.0)), (100.0, 25.0));
        assert_eq!(shape.boundary_point((50.0, -500.0)), (50.0, 0.0));
        let ellipse = Shape { kind: ShapeKind::Ellipse, ..shape.clone() };
        let (x, y) = ellipse.boundary_point((50.0, 500.0));
        assert!((x - 50.0).abs() < 1e-9 && (y - 50.0).abs() < 1e-9);
        let diamond = Shape { kind: ShapeKind::Diamond, ..shape };
        let (x, y) = diamond.boundary_point((500.0, 25.0));
        assert!((x - 100.0).abs() < 1e-9 && (y - 25.0).abs() < 1e-9);
    }

    #[test]
    fn elbows_turn_halfway() {
        let a = rect(0.0, 0.0);
        let b = rect(300.0, 200.0);
        let mut doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
        let edge = Edge::new(End::on(&a), End::on(&b));
        doc.edges.push(edge.clone());
        assert_eq!(doc.route(&edge), vec![(100.0, 25.0), (200.0, 25.0), (200.0, 225.0), (300.0, 225.0)]);
        assert_eq!(doc.label_point(&edge), (200.0, 125.0));
        let straight = Edge { routing: Routing::Straight, ..edge };
        assert_eq!(doc.route(&straight).len(), 2);
    }

    #[test]
    fn an_elbow_bends_by_moving_its_middle_run() {
        let (a, b) = (rect(0.0, 0.0), rect(300.0, 200.0));
        let edge = Edge { bend: -50.0, ..Edge::new(End::on(&a), End::on(&b)) };
        let doc = DiagramDoc { shapes: vec![a, b], edges: vec![edge.clone()] };
        assert_eq!(doc.route(&edge), vec![(100.0, 25.0), (150.0, 25.0), (150.0, 225.0), (300.0, 225.0)]);
        assert_eq!(doc.bend_point(&edge), Some((150.0, 125.0)));
        assert_eq!(doc.bend_toward(&edge, (230.0, 999.0)), 30.0);
        // Lined up, there's no middle run to move.
        let (c, d) = (rect(0.0, 0.0), rect(300.0, 0.0));
        let flat = Edge::new(End::on(&c), End::on(&d));
        let doc = DiagramDoc { shapes: vec![c, d], edges: vec![flat.clone()] };
        assert_eq!(doc.bend_point(&flat), None);
    }

    #[test]
    fn curves_leave_square_and_bend_through_their_handle() {
        let (a, b) = (rect(0.0, 0.0), rect(300.0, 200.0));
        let edge = Edge { routing: Routing::Curved, ..Edge::new(End::on(&a), End::on(&b)) };
        let doc = DiagramDoc { shapes: vec![a, b], edges: vec![edge.clone()] };
        let route = doc.route(&edge);
        assert!(route.len() > 10, "smooth: many points");
        assert_eq!(route[0], (100.0, 25.0));
        assert_eq!(route[route.len() - 1], (300.0, 225.0));
        // Leaves the right side going right, arrives at the left going right.
        assert!(route[1].0 > route[0].0 && (route[1].1 - route[0].1).abs() < (route[1].0 - route[0].0));
        let n = route.len();
        assert!(route[n - 1].0 > route[n - 2].0);
        // Unbent, the middle's halfway; dragging the handle anywhere bends
        // it so the handle lands level with the pointer, sideways.
        let (mx, my) = doc.bend_point(&edge).unwrap();
        assert!((mx - 200.0).abs() < 1e-9 && (my - 125.0).abs() < 1e-9);
        let bend = doc.bend_toward(&edge, (150.0, 175.0));
        let bent = Edge { bend, ..edge };
        let (bx, by) = doc.bend_point(&bent).unwrap();
        assert!((bx - 150.0).abs() < 1e-6 && (by - 175.0).abs() < 1e-6, "{bx},{by}");
        assert!(bend > 0.0, "below the line going right is to its right");
        // Two arrows back and forth, bent apart, don't overlap.
        let back = Edge {
            bend: 40.0,
            ..Edge { routing: Routing::Curved, ..Edge::new(End::at(0.0, 0.0), End::at(200.0, 0.0)) }
        };
        let doc = DiagramDoc::default();
        assert!((doc.bend_point(&back).unwrap().1 - 40.0).abs() < 1e-9);
        assert!(distance_to_route(&doc.route(&back), (100.0, 40.0)) < 1.0);
    }

    #[test]
    fn bends_are_checked_and_left_out_when_none() {
        let edge = Edge::new(End::at(0.0, 0.0), End::at(5.0, 5.0));
        assert!(!serde_json::to_string(&edge).unwrap().contains("bend"));
        let wild = DiagramDoc { shapes: vec![], edges: vec![Edge { bend: f64::INFINITY, ..edge }] };
        assert!(wild.validate().is_err());
    }

    #[test]
    fn removing_a_shape_takes_its_arrows() {
        let (a, b) = (rect(0.0, 0.0), rect(300.0, 0.0));
        let edge = Edge::new(End::on(&a), End::on(&b));
        let loose = Edge::new(End::at(0.0, 0.0), End::at(5.0, 5.0));
        let mut doc = DiagramDoc { shapes: vec![a.clone(), b], edges: vec![edge, loose.clone()] };
        doc.remove(&HashSet::from([a.id]));
        assert_eq!(doc.shapes.len(), 1);
        assert_eq!(doc.edges, vec![loose]);
    }

    #[test]
    fn validation_catches_bad_diagrams() {
        let a = rect(0.0, 0.0);
        let ok = DiagramDoc { shapes: vec![a.clone()], edges: vec![] };
        assert!(ok.validate().is_ok());
        let twice = DiagramDoc { shapes: vec![a.clone(), a.clone()], edges: vec![] };
        assert!(twice.validate().is_err());
        let nan = DiagramDoc { shapes: vec![Shape { x: f64::NAN, ..a.clone() }], edges: vec![] };
        assert!(nan.validate().is_err());
        let tiny = DiagramDoc { shapes: vec![Shape { w: 0.0, ..a.clone() }], edges: vec![] };
        assert!(tiny.validate().is_err());
        let color = DiagramDoc { shapes: vec![Shape { fill: Some("red".into()), ..a.clone() }], edges: vec![] };
        assert!(color.validate().is_err());
        let fine = DiagramDoc { shapes: vec![Shape { fill: Some("#ffAA00".into()), ..a.clone() }], edges: vec![] };
        assert!(fine.validate().is_ok());
        let ghost = Edge::new(End { shape: Some(Uuid::new_v4()), x: 0.0, y: 0.0 }, End::at(1.0, 1.0));
        let dangling = DiagramDoc { shapes: vec![a], edges: vec![ghost] };
        assert!(dangling.validate().is_err());
    }

    #[test]
    fn merging_keeps_both_peoples_changes() {
        let (a, b, c) = (rect(0.0, 0.0), rect(200.0, 0.0), rect(400.0, 0.0));
        let base = DiagramDoc { shapes: vec![a.clone(), b.clone(), c.clone()], edges: vec![] };

        // I move a and add d; they rename b and remove c.
        let d = rect(0.0, 300.0);
        let mut mine = base.clone();
        mine.shape_mut(a.id).unwrap().x = 50.0;
        mine.shapes.push(d.clone());
        let mut theirs = base.clone();
        theirs.shape_mut(b.id).unwrap().text = "Server".into();
        theirs.shapes.retain(|shape| shape.id != c.id);

        let merged = DiagramDoc::merge(&base, &mine, &theirs);
        let ids: Vec<Uuid> = merged.shapes.iter().map(|shape| shape.id).collect();
        assert_eq!(ids, vec![a.id, b.id, d.id]);
        assert_eq!(merged.shape(a.id).unwrap().x, 50.0);
        assert_eq!(merged.shape(b.id).unwrap().text, "Server");
    }

    #[test]
    fn merging_my_removal_wins_and_takes_arrows() {
        let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
        let base = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
        let mut mine = base.clone();
        mine.shapes.retain(|shape| shape.id != a.id);
        // They drew an arrow from a to b meanwhile.
        let mut theirs = base.clone();
        theirs.edges.push(Edge::new(End::on(&a), End::on(&b)));
        let merged = DiagramDoc::merge(&base, &mine, &theirs);
        assert_eq!(merged.shapes.len(), 1);
        assert!(merged.edges.is_empty());
    }

    #[test]
    fn merging_what_i_added_keeps_its_place() {
        let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
        let base = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
        let new = rect(5.0, 5.0);
        let mut mine = base.clone();
        mine.shapes.insert(1, new.clone());
        let merged = DiagramDoc::merge(&base, &mine, &base);
        let ids: Vec<Uuid> = merged.shapes.iter().map(|shape| shape.id).collect();
        assert_eq!(ids, vec![a.id, new.id, b.id]);
        let mut first = base.clone();
        first.shapes.insert(0, new.clone());
        let merged = DiagramDoc::merge(&base, &first, &base);
        assert_eq!(merged.shapes[0].id, new.id);
    }

    #[test]
    fn distance_to_a_bent_line() {
        let route = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(distance_to_route(&route, (5.0, 3.0)), 3.0);
        assert_eq!(distance_to_route(&route, (12.0, 5.0)), 2.0);
        assert_eq!(distance_to_route(&route, (-4.0, 3.0)), 5.0);
        // A route that's a single point.
        assert_eq!(distance_to_route(&[(0.0, 0.0), (0.0, 0.0)], (3.0, 4.0)), 5.0);
    }

    #[test]
    fn a_part_takes_the_arrows_it_can() {
        let (a, b, c) = (rect(0.0, 0.0), rect(200.0, 0.0), rect(400.0, 0.0));
        let ab = Edge::new(End::on(&a), End::on(&b));
        let bc = Edge::new(End::on(&b), End::on(&c));
        let loose = Edge::new(End::at(0.0, 300.0), End::at(50.0, 300.0));
        let half = Edge::new(End::on(&a), End::at(0.0, 400.0));
        let doc = DiagramDoc {
            shapes: vec![a.clone(), b.clone(), c],
            edges: vec![ab.clone(), bc.clone(), loose.clone(), half.clone()],
        };

        // a and b: the arrow between them comes along, not b's to c, nor
        // a's loose one unless it's picked too.
        let part = doc.part(&HashSet::from([a.id, b.id]));
        assert_eq!(part.shapes, vec![a.clone(), b.clone()]);
        assert_eq!(part.edges, vec![ab]);
        let part = doc.part(&HashSet::from([a.id, half.id]));
        assert_eq!(part.edges, vec![half.clone()]);
        // A picked arrow stuck to a shape left out stays behind.
        assert!(doc.part(&HashSet::from([bc.id])).edges.is_empty());
        assert!(doc.part(&HashSet::from([half.id])).edges.is_empty());
        assert_eq!(doc.part(&HashSet::from([loose.id])).edges, vec![loose]);
    }

    #[test]
    fn copies_get_new_ids_and_keep_their_arrows() {
        let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
        let ab = Edge::new(End::on(&a), End::on(&b));
        // Stuck to a shape that isn't in what's copied: comes loose.
        let out = Edge::new(End::on(&a), End { shape: Some(Uuid::new_v4()), x: 7.0, y: 8.0 });
        let doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![ab.clone(), out] };
        let copy = doc.copied((20.0, 30.0));
        assert_eq!(copy.shapes.len(), 2);
        assert!(copy.shapes.iter().all(|shape| shape.id != a.id && shape.id != b.id));
        assert_eq!((copy.shapes[0].x, copy.shapes[0].y), (20.0, 30.0));
        assert_eq!(copy.edges[0].from.shape, Some(copy.shapes[0].id));
        assert_eq!(copy.edges[0].to.shape, Some(copy.shapes[1].id));
        assert_ne!(copy.edges[0].id, ab.id);
        assert_eq!(copy.edges[1].to, End::at(27.0, 38.0));
        // Pasted in beside the original, it's still a valid drawing.
        let original = DiagramDoc { edges: vec![ab], ..doc.clone() };
        let mut both = original.clone();
        let copy = original.copied((20.0, 30.0));
        both.shapes.extend(copy.shapes);
        both.edges.extend(copy.edges);
        assert!(both.validate().is_ok());
    }

    #[test]
    fn restacking_keeps_the_order_among_those_moved() {
        let (a, b, c, d) = (rect(0.0, 0.0), rect(1.0, 0.0), rect(2.0, 0.0), rect(3.0, 0.0));
        let mut doc = DiagramDoc { shapes: vec![a.clone(), b.clone(), c.clone(), d.clone()], edges: vec![] };
        let ids = |doc: &DiagramDoc| doc.shapes.iter().map(|shape| shape.id).collect::<Vec<_>>();
        doc.restack(&HashSet::from([a.id, c.id]), true);
        assert_eq!(ids(&doc), vec![b.id, d.id, a.id, c.id]);
        doc.restack(&HashSet::from([d.id, c.id]), false);
        assert_eq!(ids(&doc), vec![d.id, c.id, b.id, a.id]);
    }

    #[test]
    fn within_takes_only_what_fits_whole() {
        let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
        let ab = Edge::new(End::on(&a), End::on(&b));
        let loose = Edge::new(End::at(10.0, 100.0), End::at(60.0, 100.0));
        let doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![ab.clone(), loose.clone()] };
        assert_eq!(doc.within((-10.0, -10.0), (110.0, 110.0)), vec![a.id, loose.id]);
        // Dragged up and to the left: the same.
        assert_eq!(doc.within((110.0, 110.0), (-10.0, -10.0)), vec![a.id, loose.id]);
        assert_eq!(doc.within((-10.0, -10.0), (390.0, 110.0)), vec![a.id, b.id, ab.id, loose.id]);
        assert!(doc.within((0.0, 0.0), (50.0, 50.0)).is_empty());
    }

    #[test]
    fn slugs_round_trip_and_are_the_wire_names() {
        round_trips::<ShapeKind>();
        round_trips::<TextSize>();
        round_trips::<Arrow>();
        round_trips::<Routing>();
        serializes_as(Routing::Curved, "\"curved\"");
        serde_is_slug::<ShapeKind>();
        serde_is_slug::<TextSize>();
        serde_is_slug::<Arrow>();
        serde_is_slug::<Routing>();
        serializes_as(ShapeKind::Parallelogram, "\"parallelogram\"");
        serializes_as(Arrow::None, "\"none\"");
        serializes_as(Routing::Elbow, "\"elbow\"");
    }

    #[test]
    fn docs_read_with_defaults() {
        let json =
            r#"{"shapes":[{"id":"00000000-0000-0000-0000-000000000001","kind":"rect","x":1,"y":2,"w":30,"h":40}]}"#;
        let doc: DiagramDoc = serde_json::from_str(json).unwrap();
        assert_eq!(doc.shapes[0].text_size, TextSize::Medium);
        assert!(doc.edges.is_empty());
    }
}
