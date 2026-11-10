//! Diagram spaces' diagrams: shapes on a canvas and the arrows between
//! them, draw.io style but simpler. A diagram is a space document
//! (`DIAGRAM`, `.sdiag`; `file.rs`).
//!
//! Two people can draw at once: the editor saves the drawing whole, saying
//! which version it started from, and the server merges it with what
//! others changed since (`Saved::Merged`), which the editor takes in over
//! its own unsaved changes (`DiagramDoc::merge`, shape by shape and arrow
//! by arrow).
//!
//! Coordinates are canvas units (pixels at 100%), y down. Shapes are drawn
//! in the order they're listed, so the last is on top.
//!
//! Its parts:
//!
//! - here: what's in a drawing, and changing it as a whole (copying,
//!   restacking, merging, checking);
//! - `geometry.rs`: where things are: outlines, turned shapes, and the way
//!   each arrow goes (`DiagramDoc::route`);
//! - `drawio.rs`: draw.io files in and out;
//! - `mermaid.rs`: Mermaid flowcharts in;
//! - `layout.rs`: laying shapes out in rows by their arrows, for Mermaid
//!   and for tidying a drawing up.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::space_doc::{Field, Shape as DocShape};
use super::{item::ItemRef, merge, slug::slug_enum, user::PublicUser};

mod drawio;
mod file;
mod geometry;
mod layout;
mod mermaid;

pub use drawio::{DrawioCell, from_drawio, to_drawio};
pub use file::{DIAGRAM, DIAGRAM_GUIDE, DiagramFile, DiagramKind};
pub use geometry::{Pt, distance_to_route, head_scale, head_trim, outline};
pub use layout::{Flow, arrange};
pub use mermaid::from_mermaid;

pub const MAX_TITLE: usize = 120;
pub const MAX_SHAPES: usize = 1000;
pub const MAX_EDGES: usize = 2000;
pub const MAX_TEXT: usize = 2000;

/// A shape's words, as live text in a space document (`models::space_doc`).
pub static SHAPE_FIELDS: DocShape = DocShape { fields: &[("text", Field::Text { max: MAX_TEXT })] };
/// An arrow's label, as live text in a space document.
pub static EDGE_FIELDS: DocShape = DocShape { fields: &[("label", Field::Text { max: MAX_TEXT })] };
/// How long a link or a picture's address may be.
pub const MAX_ADDRESS: usize = 2048;
/// How many bends a straight arrow may be given.
pub const MAX_POINTS: usize = 50;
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
        Hexagon = "hexagon" { label: "Hexagon" },
        Triangle = "triangle" { label: "Triangle" },
        /// A page with a wavy bottom edge.
        Document = "document" { label: "Document" },
        Cloud = "cloud" { label: "Cloud" },
        /// A stick figure, its text underneath.
        Actor = "actor" { label: "Person" },
        /// A sticky note, yellow unless filled otherwise.
        Note = "note" { label: "Sticky note" },
        /// Just text, with no outline.
        Text = "text" { label: "Text" },
        /// A box with a title bar that takes what's inside it along when
        /// it moves: a group, a swimlane, a network boundary. Drawn behind
        /// what's in it.
        Container = "container" { label: "Container" },
        /// One of the built-in icons (`ICONS`, by name in `src`), its text
        /// underneath.
        Icon = "icon" { label: "Icon" },
        /// A picture, uploaded to the board (its address in `src`).
        Image = "image" { label: "Picture" },
    }
}

/// The built-in icons an `Icon` shape can show, by name. The drawings are
/// the browser's (`ui`'s diagram icons); these are what's allowed.
pub const ICONS: &[&str] = &[
    "server",
    "database",
    "storage",
    "cloud",
    "globe",
    "user",
    "users",
    "laptop",
    "phone",
    "lock",
    "key",
    "shield",
    "mail",
    "queue",
    "function",
    "gear",
    "file",
    "chart",
    "cart",
    "bell",
    "bolt",
    "cache",
    "api",
    "container",
];

impl ShapeKind {
    /// The size it's dropped in at with a click.
    pub fn default_size(self) -> (f64, f64) {
        match self {
            ShapeKind::Ellipse => (120.0, 80.0),
            ShapeKind::Diamond => (120.0, 90.0),
            ShapeKind::Cylinder => (90.0, 100.0),
            ShapeKind::Note => (140.0, 120.0),
            ShapeKind::Text => (120.0, 40.0),
            ShapeKind::Hexagon => (140.0, 80.0),
            ShapeKind::Triangle => (110.0, 90.0),
            ShapeKind::Document => (140.0, 80.0),
            ShapeKind::Cloud => (160.0, 100.0),
            ShapeKind::Actor => (40.0, 70.0),
            ShapeKind::Container => (360.0, 240.0),
            ShapeKind::Icon => (56.0, 56.0),
            ShapeKind::Image => (200.0, 140.0),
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
            ShapeKind::Container => Some('c'),
            _ => None,
        }
    }

    /// Whether its text goes under it rather than in it.
    pub fn text_below(self) -> bool {
        matches!(self, ShapeKind::Actor | ShapeKind::Icon)
    }

    /// Where its text sits when nothing's chosen: a note's and a
    /// container's at the top left, the rest in the middle.
    pub fn default_align(self) -> (Align, VAlign) {
        match self {
            ShapeKind::Note => (Align::Left, VAlign::Top),
            ShapeKind::Container => (Align::Left, VAlign::Top),
            _ => (Align::Center, VAlign::Middle),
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

slug_enum! {
    /// How thick a shape's outline or an arrow's line is.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum LineWidth {
        Thin = "thin" { label: "Thin" },
        #[default]
        Normal = "normal" { label: "Normal" },
        Thick = "thick" { label: "Thick" },
        Heavy = "heavy" { label: "Heavy" },
    }
}

impl LineWidth {
    pub fn px(self) -> f64 {
        match self {
            LineWidth::Thin => 1.0,
            LineWidth::Normal => 1.5,
            LineWidth::Thick => 2.5,
            LineWidth::Heavy => 4.0,
        }
    }
}

slug_enum! {
    /// Where a shape's text sits across it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Align {
        Left = "left" { label: "Left" },
        Center = "center" { label: "Centre" },
        Right = "right" { label: "Right" },
    }
}

slug_enum! {
    /// Where a shape's text sits up and down it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum VAlign {
        Top = "top" { label: "Top" },
        Middle = "middle" { label: "Middle" },
        Bottom = "bottom" { label: "Bottom" },
    }
}

slug_enum! {
    /// A side of a shape: where an arrow can be fixed to it (the middle of
    /// that side).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Side {
        Top = "top",
        Right = "right",
        Bottom = "bottom",
        Left = "left",
    }
}

impl Side {
    /// A unit step out of the shape from this side, before it's turned.
    pub fn unit(self) -> Pt {
        match self {
            Side::Top => (0.0, -1.0),
            Side::Right => (1.0, 0.0),
            Side::Bottom => (0.0, 1.0),
            Side::Left => (-1.0, 0.0),
        }
    }

    /// Where its middle is, as a fraction of the shape across and down.
    pub fn at(self) -> Pt {
        match self {
            Side::Top => (0.5, 0.0),
            Side::Right => (1.0, 0.5),
            Side::Bottom => (0.5, 1.0),
            Side::Left => (0.0, 0.5),
        }
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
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
    /// Turned clockwise about its middle, in degrees.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: f64,
    /// Where its text sits; `None` for the kind's way
    /// (`ShapeKind::default_align`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valign: Option<VAlign>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub width: LineWidth,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dashed: bool,
    /// Can't be moved, resized or deleted until it's unlocked; dragging it
    /// moves the screen, as if it were the background.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Where clicking its link goes: `item:<kind>/<id>` (`ItemRef`), or a
    /// web address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Shapes with the same group are picked, moved and copied together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Uuid>,
    /// An icon's name (`ICONS`), or a picture's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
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
            rotation: 0.0,
            align: None,
            valign: None,
            width: LineWidth::default(),
            dashed: false,
            locked: false,
            link: None,
            group: None,
            src: None,
        }
    }

    /// Where its text sits, chosen or the kind's way.
    pub fn text_align(&self) -> (Align, VAlign) {
        let (align, valign) = self.kind.default_align();
        (self.align.unwrap_or(align), self.valign.unwrap_or(valign))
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
    /// Fixed to the middle of this side of its shape, rather than wherever
    /// faces the other end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Side>,
}

impl End {
    pub fn at(x: f64, y: f64) -> End {
        End { shape: None, x, y, anchor: None }
    }

    pub fn on(shape: &Shape) -> End {
        let (x, y) = shape.center();
        End { shape: Some(shape.id), x, y, anchor: None }
    }

    /// On `shape`, fixed to `side`.
    pub fn fixed(shape: &Shape, side: Side) -> End {
        End { anchor: Some(side), ..End::on(shape) }
    }
}

slug_enum! {
    /// Which ends of an arrow have heads: how drawings said it before each
    /// end could have its own kind of head (`Head`). Still read and written
    /// (`EdgeWire`), so apps from before can draw them.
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
    /// What's drawn at one end of an arrow: arrowheads, UML's triangles and
    /// diamonds, and the crow's feet of database diagrams.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Head {
        #[default]
        None = "none" { label: "None" },
        Arrow = "arrow" { label: "Arrow" },
        Open = "open" { label: "Open arrow" },
        /// Hollow: UML's "is a kind of".
        Triangle = "triangle" { label: "Hollow triangle" },
        /// UML's "is made of".
        Diamond = "diamond" { label: "Diamond" },
        /// UML's "has".
        DiamondOpen = "diamond-open" { label: "Hollow diamond" },
        Circle = "circle" { label: "Dot" },
        OnlyOne = "only-one" { label: "One and only one" },
        ZeroOne = "zero-one" { label: "Zero or one" },
        Many = "many" { label: "Many" },
        OneMany = "one-many" { label: "One or many" },
        ZeroMany = "zero-many" { label: "Zero or many" },
    }
}

slug_enum! {
    /// How an arrow gets from one end to the other.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Routing {
        /// A straight line, or straight lines through its `points`.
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
#[serde(from = "EdgeWire", into = "EdgeWire")]
pub struct Edge {
    pub id: Uuid,
    pub from: End,
    pub to: End,
    pub label: String,
    pub stroke: Option<String>,
    pub dashed: bool,
    /// What's drawn where it starts, and where it ends.
    pub start_head: Head,
    pub end_head: Head,
    pub routing: Routing,
    /// How far the middle is pulled off its usual place, by dragging its
    /// handle: an elbow's middle run, across the way it runs (right or
    /// down when positive); a curve's middle, sideways (to the right,
    /// looking from start to end). Ignored when straight.
    pub bend: f64,
    pub width: LineWidth,
    /// Where a straight arrow bends on its way, in order. Ignored otherwise.
    pub points: Vec<Pt>,
}

/// An arrow as it's saved: with `arrow` as well as its heads, so apps from
/// before heads were chosen draw them as near as they can, and drawings
/// from then read right.
#[derive(Clone, Serialize, Deserialize)]
struct EdgeWire {
    id: Uuid,
    from: End,
    to: End,
    #[serde(default)]
    label: String,
    #[serde(default)]
    stroke: Option<String>,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    arrow: Arrow,
    /// Only when it isn't what `arrow` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_head: Option<Head>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_head: Option<Head>,
    #[serde(default)]
    routing: Routing,
    #[serde(default, skip_serializing_if = "is_zero")]
    bend: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    width: LineWidth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    points: Vec<Pt>,
}

/// The heads `arrow` stands for.
fn heads_of(arrow: Arrow) -> (Head, Head) {
    match arrow {
        Arrow::None => (Head::None, Head::None),
        Arrow::End => (Head::None, Head::Arrow),
        Arrow::Both => (Head::Arrow, Head::Arrow),
    }
}

impl From<EdgeWire> for Edge {
    fn from(wire: EdgeWire) -> Edge {
        let (start, end) = heads_of(wire.arrow);
        Edge {
            id: wire.id,
            from: wire.from,
            to: wire.to,
            label: wire.label,
            stroke: wire.stroke,
            dashed: wire.dashed,
            start_head: wire.start_head.unwrap_or(start),
            end_head: wire.end_head.unwrap_or(end),
            routing: wire.routing,
            bend: wire.bend,
            width: wire.width,
            points: wire.points,
        }
    }
}

impl From<Edge> for EdgeWire {
    fn from(edge: Edge) -> EdgeWire {
        let arrow = match (edge.start_head, edge.end_head) {
            (_, Head::None) => Arrow::None,
            (Head::None, _) => Arrow::End,
            _ => Arrow::Both,
        };
        let (start, end) = heads_of(arrow);
        EdgeWire {
            id: edge.id,
            from: edge.from,
            to: edge.to,
            label: edge.label,
            stroke: edge.stroke,
            dashed: edge.dashed,
            arrow,
            start_head: (edge.start_head != start).then_some(edge.start_head),
            end_head: (edge.end_head != end).then_some(edge.end_head),
            routing: edge.routing,
            bend: edge.bend,
            width: edge.width,
            points: edge.points,
        }
    }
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
            start_head: Head::None,
            end_head: Head::Arrow,
            routing: Routing::default(),
            bend: 0.0,
            width: LineWidth::default(),
            points: Vec::new(),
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
    pub fn shape_at(&self, point: Pt) -> Option<&Shape> {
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

    /// Every shape in `id`'s group, or just `id` if it's in none.
    pub fn group_of(&self, id: Uuid) -> Vec<Uuid> {
        match self.shape(id).and_then(|shape| shape.group) {
            Some(group) => {
                self.shapes.iter().filter(|shape| shape.group == Some(group)).map(|shape| shape.id).collect()
            }
            None => vec![id],
        }
    }

    /// What a container takes along when it moves: the shapes wholly
    /// inside it and drawn over it (after it in the list), but not one
    /// that's locked.
    pub fn contained(&self, container: Uuid) -> Vec<Uuid> {
        let Some(at) = self.shapes.iter().position(|shape| shape.id == container) else {
            return Vec::new();
        };
        let outer = &self.shapes[at];
        if outer.kind != ShapeKind::Container {
            return Vec::new();
        }
        let (x0, y0, w0, h0) = outer.aabb();
        self.shapes[at + 1..]
            .iter()
            .filter(|shape| {
                let (x, y, w, h) = shape.aabb();
                !shape.locked && x >= x0 && y >= y0 && x + w <= x0 + w0 && y + h <= y0 + h0
            })
            .map(|shape| shape.id)
            .collect()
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

    /// A copy with new ids throughout (groups too), its arrows stuck to the
    /// copied shapes, moved by `offset`: for pasting it beside the original.
    pub fn copied(&self, offset: Pt) -> DiagramDoc {
        let mut ids: HashMap<Uuid, Uuid> = HashMap::new();
        let mut groups: HashMap<Uuid, Uuid> = HashMap::new();
        let shapes: Vec<Shape> = self
            .shapes
            .iter()
            .map(|shape| {
                let id = Uuid::new_v4();
                ids.insert(shape.id, id);
                let group = shape.group.map(|group| *groups.entry(group).or_insert_with(Uuid::new_v4));
                Shape { id, x: shape.x + offset.0, y: shape.y + offset.1, group, ..shape.clone() }
            })
            .collect();
        let end = |end: &End| {
            let shape = end.shape.and_then(|id| ids.get(&id).copied());
            End { shape, x: end.x + offset.0, y: end.y + offset.1, anchor: shape.and(end.anchor) }
        };
        let edges: Vec<Edge> = self
            .edges
            .iter()
            .map(|edge| Edge {
                id: Uuid::new_v4(),
                from: end(&edge.from),
                to: end(&edge.to),
                points: edge.points.iter().map(|(x, y)| (x + offset.0, y + offset.1)).collect(),
                ..edge.clone()
            })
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
    /// and `b` (either way round): what a drag across them picks. Not
    /// locked shapes, which are part of the background until unlocked.
    pub fn within(&self, a: Pt, b: Pt) -> Vec<Uuid> {
        let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
        let (x1, y1) = (a.0.max(b.0), a.1.max(b.1));
        let inside = |p: Pt| p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1;
        let shapes = self.shapes.iter().filter(|shape| {
            let (x, y, w, h) = shape.aabb();
            !shape.locked && inside((x, y)) && inside((x + w, y + h))
        });
        let edges = self.edges.iter().filter(|edge| self.route(edge).iter().all(|p| inside(*p)));
        shapes.map(|shape| shape.id).chain(edges.map(|edge| edge.id)).collect()
    }

    /// What everything covers, or `None` for an empty diagram.
    pub fn bounds(&self) -> Option<Rect> {
        let mut points: Vec<Pt> = Vec::new();
        for shape in &self.shapes {
            let (x, y, w, h) = shape.aabb();
            points.push((x, y));
            // Room for text underneath.
            let below = if shape.kind.text_below() && !shape.text.is_empty() { 40.0 } else { 0.0 };
            points.push((x + w, y + h + below));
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
            if !shape.rotation.is_finite() || shape.rotation.abs() > 360.0 {
                return Err("a shape is turned too far".into());
            }
            if shape.text.chars().count() > MAX_TEXT {
                return Err(format!("a shape's text is at most {MAX_TEXT} characters"));
            }
            check_color(shape.fill.as_deref())?;
            check_color(shape.stroke.as_deref())?;
            if let Some(link) = &shape.link {
                check_link(link)?;
            }
            match (shape.kind, shape.src.as_deref()) {
                (_, None) => {}
                (ShapeKind::Icon, Some(name)) if ICONS.contains(&name) => {}
                (ShapeKind::Icon, Some(_)) => return Err("there's no icon by that name".into()),
                (ShapeKind::Image, Some(src)) => check_picture(src)?,
                (_, Some(_)) => return Err("only icons and pictures have a source".into()),
            }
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
            if edge.points.len() > MAX_POINTS {
                return Err(format!("an arrow bends at most {MAX_POINTS} times"));
            }
            if edge.points.iter().any(|(x, y)| !coord(*x) || !coord(*y)) {
                return Err("an arrow is out of bounds".into());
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

    /// The links in it, as Markdown links (`[](item:…)`, one per line),
    /// for what the database keeps of who links to what. Web addresses
    /// are left out.
    pub fn link_text(&self) -> String {
        self.shapes
            .iter()
            .filter_map(|shape| shape.link.as_deref().and_then(ItemRef::parse))
            .map(|item| format!("[]({})", item.href()))
            .collect::<Vec<_>>()
            .join("\n")
    }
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

/// A shape's link: to something on SandHouse (`item:…`), or a web page.
pub fn check_link(link: &str) -> Result<(), String> {
    if link.len() > MAX_ADDRESS {
        return Err("a link is too long".into());
    }
    if ItemRef::parse(link).is_some() || is_web_address(link) {
        Ok(())
    } else {
        Err("a link goes to something on SandHouse, or starts with https:// or http://".into())
    }
}

/// `http://` or `https://` and something after it: never `javascript:` or
/// the like, which a link would run.
pub fn is_web_address(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !link.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// A picture's address: one of the board's (`/api/…`), or a web address.
fn check_picture(src: &str) -> Result<(), String> {
    if src.len() > MAX_ADDRESS {
        return Err("a picture's address is too long".into());
    }
    let ours = src.starts_with("/api/") && !src.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"');
    if ours || src.starts_with("https://") { Ok(()) } else { Err("a picture's address isn't one we can show".into()) }
}

/// Where someone else's pointer is on a diagram, for showing it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    pub user: Uuid,
    pub x: f64,
    pub y: f64,
}

impl Cursor {
    /// A pointer anywhere on the canvas.
    pub fn validate(x: f64, y: f64) -> Result<(), String> {
        if x.is_finite() && y.is_finite() && x.abs() <= MAX_COORD && y.abs() <= MAX_COORD {
            Ok(())
        } else {
            Err("that's off the canvas".into())
        }
    }
}

/// How often the editor says where your pointer is, at most, while it
/// moves; and how long one counts as there after it last moved.
pub const CURSOR_EVERY_MS: u32 = 200;
pub const CURSOR_SECS: i64 = 30;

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
    /// The document's version (`space_doc::version`), which a save says
    /// it started from.
    pub version: String,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
    pub trashed_at: Option<DateTime<Utc>>,
}

/// What came of a save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Saved {
    /// It's saved, as this version, as sent.
    Saved { version: String },
    /// Others had changed it since the version the save started from: it's
    /// saved merged with theirs, as `doc`.
    Merged { version: String, doc: DiagramDoc },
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
mod tests;
