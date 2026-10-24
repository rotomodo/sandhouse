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

use super::user::PublicUser;

pub const MAX_TITLE: usize = 120;
pub const MAX_SHAPES: usize = 1000;
pub const MAX_EDGES: usize = 2000;
pub const MAX_TEXT: usize = 2000;
/// How far from the origin anything may be, either way.
pub const MAX_COORD: f64 = 1_000_000.0;
pub const MIN_SIZE: f64 = 4.0;
pub const MAX_SIZE: f64 = 100_000.0;

/// What a shape looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Rect,
    Rounded,
    Ellipse,
    Diamond,
    Parallelogram,
    Cylinder,
    /// A sticky note, yellow unless filled otherwise.
    Note,
    /// Just text, with no outline.
    Text,
}

impl ShapeKind {
    /// In the order the toolbar offers them.
    pub const ALL: [ShapeKind; 8] = [
        ShapeKind::Rect,
        ShapeKind::Rounded,
        ShapeKind::Ellipse,
        ShapeKind::Diamond,
        ShapeKind::Parallelogram,
        ShapeKind::Cylinder,
        ShapeKind::Note,
        ShapeKind::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rect => "Rectangle",
            ShapeKind::Rounded => "Rounded rectangle",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Diamond => "Decision",
            ShapeKind::Parallelogram => "Input / output",
            ShapeKind::Cylinder => "Database",
            ShapeKind::Note => "Sticky note",
            ShapeKind::Text => "Text",
        }
    }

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

/// How big a shape's or arrow's text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Medium, TextSize::Large];

    pub fn px(self) -> u32 {
        match self {
            TextSize::Small => 12,
            TextSize::Medium => 14,
            TextSize::Large => 20,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "S",
            TextSize::Medium => "M",
            TextSize::Large => "L",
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

/// Which ends of an arrow have heads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arrow {
    None,
    #[default]
    End,
    Both,
}

impl Arrow {
    pub const ALL: [Arrow; 3] = [Arrow::None, Arrow::End, Arrow::Both];

    pub fn label(self) -> &'static str {
        match self {
            Arrow::None => "No arrowheads",
            Arrow::End => "Arrowhead at the end",
            Arrow::Both => "Arrowheads at both ends",
        }
    }
}

/// How an arrow gets from one end to the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Routing {
    Straight,
    /// Right angles only, like draw.io's default.
    #[default]
    Elbow,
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
        }
    }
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
    /// meets the second.
    pub fn route(&self, edge: &Edge) -> Vec<(f64, f64)> {
        let from = edge.from.shape.and_then(|id| self.shape(id));
        let to = edge.to.shape.and_then(|id| self.shape(id));
        let a = from.map_or((edge.from.x, edge.from.y), Shape::center);
        let b = to.map_or((edge.to.x, edge.to.y), Shape::center);
        match edge.routing {
            Routing::Straight => {
                let start = from.map_or(a, |shape| shape.boundary_point(b));
                let end = to.map_or(b, |shape| shape.boundary_point(a));
                vec![start, end]
            }
            Routing::Elbow => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                // Leave and arrive by the sides facing each other, along
                // whichever way they're further apart.
                let half = |shape: Option<&Shape>| shape.map_or((0.0, 0.0), |s| (s.w / 2.0, s.h / 2.0));
                let (ha, hb) = (half(from), half(to));
                if dx.abs() >= dy.abs() {
                    let sign = dx.signum();
                    let start = (a.0 + sign * ha.0, a.1);
                    let end = (b.0 - sign * hb.0, b.1);
                    if (start.1 - end.1).abs() < 0.5 {
                        return vec![start, end];
                    }
                    let mid = (start.0 + end.0) / 2.0;
                    vec![start, (mid, start.1), (mid, end.1), end]
                } else {
                    let sign = dy.signum();
                    let start = (a.0, a.1 + sign * ha.1);
                    let end = (b.0, b.1 - sign * hb.1);
                    if (start.0 - end.0).abs() < 0.5 {
                        return vec![start, end];
                    }
                    let mid = (start.1 + end.1) / 2.0;
                    vec![start, (start.0, mid), (end.0, mid), end]
                }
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
            shapes: merge_list(&base.shapes, &mine.shapes, &theirs.shapes, |shape| shape.id),
            edges: merge_list(&base.edges, &mine.edges, &theirs.edges, |edge| edge.id),
        };
        merged.drop_dangling();
        merged
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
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

/// `DiagramDoc::merge` for one list.
fn merge_list<T: Clone + PartialEq>(base: &[T], mine: &[T], theirs: &[T], id: impl Fn(&T) -> Uuid) -> Vec<T> {
    let base_by: HashMap<Uuid, &T> = base.iter().map(|item| (id(item), item)).collect();
    let mine_by: HashMap<Uuid, &T> = mine.iter().map(|item| (id(item), item)).collect();
    // What I touched: added or changed (mine differs from base), or
    // removed (in base, not in mine).
    let touched = |key: Uuid| -> bool {
        match (base_by.get(&key), mine_by.get(&key)) {
            (Some(was), Some(now)) => was != now,
            (None, Some(_)) | (Some(_), None) => true,
            (None, None) => false,
        }
    };
    let mut out: Vec<T> = Vec::new();
    let mut placed: HashSet<Uuid> = HashSet::new();
    for item in theirs {
        let key = id(item);
        let kept = if touched(key) { mine_by.get(&key).map(|mine| (*mine).clone()) } else { Some(item.clone()) };
        if let Some(kept) = kept {
            out.push(kept);
            placed.insert(key);
        }
    }
    // What I have that they don't: mine where I touched it (they removed
    // what I changed, or I added it); otherwise they removed it, and it
    // stays removed.
    let mut after: Option<Uuid> = None;
    for item in mine {
        let key = id(item);
        if !placed.contains(&key) && touched(key) {
            let at = after.and_then(|prev| out.iter().position(|other| id(other) == prev)).map_or(out.len(), |i| i + 1);
            let at = if after.is_none() { 0 } else { at };
            out.insert(at, item.clone());
            placed.insert(key);
        }
        if placed.contains(&key) {
            after = Some(key);
        }
    }
    out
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
    if title.is_empty() {
        return Err("give it a title".into());
    }
    if title.chars().count() > MAX_TITLE {
        return Err(format!("titles are at most {MAX_TITLE} characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn docs_read_with_defaults() {
        let json = r#"{"shapes":[{"id":"00000000-0000-0000-0000-000000000001","kind":"rect","x":1,"y":2,"w":30,"h":40}]}"#;
        let doc: DiagramDoc = serde_json::from_str(json).unwrap();
        assert_eq!(doc.shapes[0].text_size, TextSize::Medium);
        assert!(doc.edges.is_empty());
    }
}
