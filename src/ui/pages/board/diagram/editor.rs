//! The diagram editor: a canvas to pan and zoom, shapes to add from the
//! toolbar (a click drops one in the middle, a drag drops it where it's
//! let go), and arrows drawn from a shape's blue arrows or with the arrow
//! tool (one arrow, then it's back to Select). Double-click writes in a
//! shape or on an arrow.
//!
//! Every pointer press lands on the canvas itself, which takes the pointer
//! for the rest of the gesture (`setPointerCapture`), and works out what's
//! under it from the drawing (`Ed::hit`), so a drag that leaves the window
//! or crosses other shapes still ends properly.
//!
//! Changes save by themselves a moment after they're made, over the version
//! they started from. If someone else saved first, theirs comes back and is
//! merged in (`DiagramDoc::merge`); while nothing's waiting to save, the
//! editor checks for others' changes every few seconds and takes them in
//! the same way.

use std::collections::{HashMap, HashSet};

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::canvas::{EdgeLabel, EdgeLine, FILLS, Routed, STROKES, ShapeOutline, ShapeText};
use crate::{
    api,
    models::diagram::{Arrow, Diagram, DiagramDoc, Edge, End, Routing, Saved, Shape, ShapeKind, TextSize},
    ui::{
        components::icon::{self, Icon},
        error_text, sleep,
    },
};

/// How long after a change it's saved, and how often the editor looks
/// for one to save, in milliseconds.
const TICK_MS: u32 = 600;
/// How many ticks between checks for someone else's changes.
const POLL_TICKS: u32 = 6;
const GRID: f64 = 10.0;
const MIN_ZOOM: f64 = 0.1;
const MAX_ZOOM: f64 = 4.0;
/// How many steps Undo goes back.
const UNDO_DEPTH: usize = 100;
/// How far a shape's blue arrows sit outside it, in screen pixels.
const ARROW_GAP: f64 = 22.0;
/// The gap between a shape and the one its blue arrow adds.
const QUICK_GAP: f64 = 60.0;

type Pt = (f64, f64);

/// What's on screen: the canvas point at the top left, and how big things
/// are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    x: f64,
    y: f64,
    zoom: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    Select,
    /// Drawing arrows: from a shape or anywhere, to a shape or anywhere.
    Line,
}

/// Which handle resizes a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
    Nw,
}

impl Handle {
    const ALL: [Handle; 8] = [Handle::N, Handle::Ne, Handle::E, Handle::Se, Handle::S, Handle::Sw, Handle::W, Handle::Nw];

    /// Where it sits as a fraction of the shape across and down.
    fn at(self) -> (f64, f64) {
        match self {
            Handle::N => (0.5, 0.0),
            Handle::Ne => (1.0, 0.0),
            Handle::E => (1.0, 0.5),
            Handle::Se => (1.0, 1.0),
            Handle::S => (0.5, 1.0),
            Handle::Sw => (0.0, 1.0),
            Handle::W => (0.0, 0.5),
            Handle::Nw => (0.0, 0.0),
        }
    }

    fn cursor(self) -> &'static str {
        match self {
            Handle::N | Handle::S => "ns-resize",
            Handle::E | Handle::W => "ew-resize",
            Handle::Ne | Handle::Sw => "nesw-resize",
            Handle::Se | Handle::Nw => "nwse-resize",
        }
    }
}

/// A side of a shape, for its blue arrows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    fn unit(self) -> Pt {
        match self {
            Side::Top => (0.0, -1.0),
            Side::Right => (1.0, 0.0),
            Side::Bottom => (0.0, 1.0),
            Side::Left => (-1.0, 0.0),
        }
    }

    /// Where its arrow sits for `shape`, `gap` outside it.
    fn arrow_at(self, shape: &Shape, gap: f64) -> Pt {
        let (cx, cy) = shape.center();
        match self {
            Side::Top => (cx, shape.y - gap),
            Side::Right => (shape.x + shape.w + gap, cy),
            Side::Bottom => (cx, shape.y + shape.h + gap),
            Side::Left => (shape.x - gap, cy),
        }
    }

    /// The arrow's triangle, pointing out from the shape.
    fn triangle(self, at: Pt, size: f64) -> String {
        let (ux, uy) = self.unit();
        let tip = (at.0 + ux * size, at.1 + uy * size);
        let back = (at.0 - ux * size * 0.6, at.1 - uy * size * 0.6);
        let left = (back.0 - uy * size * 0.8, back.1 + ux * size * 0.8);
        let right = (back.0 + uy * size * 0.8, back.1 - ux * size * 0.8);
        format!("{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}", tip.0, tip.1, left.0, left.1, right.0, right.1)
    }
}

/// What a press landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    /// A selected shape's blue arrow.
    Arrow(Uuid, Side),
    /// A selected shape's resize handle.
    Resize(Uuid, Handle),
    /// One end of a selected arrow: its start if `true`.
    EdgeEnd(Uuid, bool),
    Edge(Uuid),
    Shape(Uuid),
    Nothing,
}

/// What a drag is doing.
#[derive(Clone, Debug, PartialEq)]
enum Gesture {
    Pan {
        from: Pt,
        view: View,
    },
    Move {
        from: Pt,
        /// Each shape moving, where it started.
        shapes: Vec<(Uuid, Pt)>,
        /// Loose ends of selected arrows, where they started.
        ends: Vec<(Uuid, bool, Pt)>,
        /// What was pressed, to select alone if it turns out to be a click.
        pressed: Uuid,
        moved: bool,
        before: DiagramDoc,
    },
    Resize {
        id: Uuid,
        handle: Handle,
        from: Pt,
        rect: (f64, f64, f64, f64),
        before: DiagramDoc,
    },
    Connect {
        from: End,
        /// The blue arrow it started from, if it did.
        side: Option<Side>,
        at: Pt,
        moved: bool,
    },
    Reconnect {
        edge: Uuid,
        start: bool,
        before: DiagramDoc,
    },
    Marquee {
        from: Pt,
        at: Pt,
        add: bool,
    },
}

/// Whether the drawing is saved.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    Saved,
    Saving,
    /// Someone else's changes came in.
    Merged,
    Failed(String),
}

/// A drawing being edited, as whoever holds it sees it: the drawing, its
/// undo steps, and whether a drag is under way (when it shouldn't be
/// saved). The diagram page saves it to the server (`DiagramEditor`); a
/// flash card keeps it until the card's saved.
#[derive(Clone, Copy, PartialEq)]
pub struct DiagramState {
    pub doc: Signal<DiagramDoc>,
    pub undo: Signal<Vec<DiagramDoc>>,
    pub redo: Signal<Vec<DiagramDoc>>,
    pub busy: Signal<bool>,
}

pub fn use_diagram_state(start: impl FnOnce() -> DiagramDoc) -> DiagramState {
    DiagramState { doc: use_signal(start), undo: use_signal(Vec::new), redo: use_signal(Vec::new), busy: use_signal(|| false) }
}

/// The editor's state, shared by its parts.
#[derive(Clone, Copy, PartialEq)]
struct Ed {
    /// Tells this canvas's elements apart from any other's on the page.
    uid: Uuid,
    can_edit: bool,
    doc: Signal<DiagramDoc>,
    busy: Signal<bool>,
    selected: Signal<Vec<Uuid>>,
    view: Signal<View>,
    tool: Signal<Tool>,
    gesture: Signal<Option<Gesture>>,
    undo: Signal<Vec<DiagramDoc>>,
    redo: Signal<Vec<DiagramDoc>>,
    /// The shape or arrow being written in, and what's typed so far.
    editing: Signal<Option<Uuid>>,
    draft: Signal<String>,
    clipboard: Signal<Option<DiagramDoc>>,
    /// The canvas's top left and size on screen.
    frame: Signal<(f64, f64, f64, f64)>,
    canvas: Signal<Option<std::rc::Rc<MountedData>>>,
    /// Where the pointer last was, on the canvas.
    pointer: Signal<Option<Pt>>,
    cursor: Signal<&'static str>,
    /// A shape being dragged in from the toolbar.
    dragging_in: Signal<Option<ShapeKind>>,
    /// Space held down: dragging pans.
    space_held: Signal<bool>,
}

impl Ed {
    fn to_canvas(self, client: Pt) -> Pt {
        let (left, top, _, _) = *self.frame.peek();
        let view = *self.view.peek();
        ((client.0 - left) / view.zoom + view.x, (client.1 - top) / view.zoom + view.y)
    }

    /// Rereads where the canvas is on screen, in case the page moved.
    fn measure(self) {
        let Some(canvas) = self.canvas.peek().clone() else {
            return;
        };
        let mut frame = self.frame;
        spawn(async move {
            if let Ok(rect) = canvas.get_client_rect().await {
                let next = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
                if *frame.peek() != next {
                    frame.set(next);
                }
            }
        });
    }

    /// Makes a change that Undo can take back.
    fn change(self, apply: impl FnOnce(&mut DiagramDoc)) {
        if !self.can_edit {
            return;
        }
        let before = self.doc.peek().clone();
        let mut doc = self.doc;
        apply(&mut doc.write());
        self.remember(before);
    }

    /// Puts `before` on the undo stack, if the drawing has changed since.
    fn remember(self, before: DiagramDoc) {
        if *self.doc.peek() == before {
            return;
        }
        let (mut undo, mut redo) = (self.undo, self.redo);
        let mut stack = undo.write();
        stack.push(before);
        if stack.len() > UNDO_DEPTH {
            stack.remove(0);
        }
        redo.write().clear();
    }

    fn undo(self) {
        let (mut undo, mut redo, mut doc) = (self.undo, self.redo, self.doc);
        let Some(previous) = undo.write().pop() else {
            return;
        };
        redo.write().push(doc.peek().clone());
        doc.set(previous);
        self.forget_missing();
    }

    fn redo(self) {
        let (mut undo, mut redo, mut doc) = (self.undo, self.redo, self.doc);
        let Some(next) = redo.write().pop() else {
            return;
        };
        undo.write().push(doc.peek().clone());
        doc.set(next);
        self.forget_missing();
    }

    /// Drops what's selected, or being written in, but no longer there.
    fn forget_missing(self) {
        let doc = self.doc.peek();
        let there = |id: Uuid| doc.shape(id).is_some() || doc.edge(id).is_some();
        let mut editing = self.editing;
        if editing.peek().is_some_and(|id| !there(id)) {
            editing.set(None);
        }
        let mut selected = self.selected;
        let kept: Vec<Uuid> = selected.peek().iter().copied().filter(|id| there(*id)).collect();
        if kept != *selected.peek() {
            selected.set(kept);
        }
    }

    fn select(self, ids: Vec<Uuid>) {
        let mut selected = self.selected;
        if *selected.peek() != ids {
            selected.set(ids);
        }
    }

    fn selected_shapes(self) -> Vec<Uuid> {
        let doc = self.doc.peek();
        self.selected.peek().iter().copied().filter(|id| doc.shape(*id).is_some()).collect()
    }

    fn delete_selected(self) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        if ids.is_empty() {
            return;
        }
        self.change(|doc| doc.remove(&ids));
        self.select(Vec::new());
    }

    /// The selected shapes, with the arrows among them and the selected
    /// arrows, as a drawing of their own.
    fn selection_doc(self) -> DiagramDoc {
        let doc = self.doc.peek();
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        let shapes: Vec<Shape> = doc.shapes.iter().filter(|shape| ids.contains(&shape.id)).cloned().collect();
        let inside: HashSet<Uuid> = shapes.iter().map(|shape| shape.id).collect();
        let ok = |end: &End| end.shape.is_none_or(|id| inside.contains(&id));
        let edges = doc
            .edges
            .iter()
            .filter(|edge| {
                let between = edge.from.shape.is_some_and(|id| inside.contains(&id)) && edge.to.shape.is_some_and(|id| inside.contains(&id));
                (ids.contains(&edge.id) || between) && ok(&edge.from) && ok(&edge.to)
            })
            .cloned()
            .collect();
        DiagramDoc { shapes, edges }
    }

    /// Adds a copy of `part`, with new ids, moved by `offset`, and selects
    /// it.
    fn add_copy(self, part: &DiagramDoc, offset: Pt) {
        if part.shapes.is_empty() && part.edges.is_empty() {
            return;
        }
        let mut ids: HashMap<Uuid, Uuid> = HashMap::new();
        let shapes: Vec<Shape> = part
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
        let edges: Vec<Edge> =
            part.edges.iter().map(|edge| Edge { id: Uuid::new_v4(), from: end(&edge.from), to: end(&edge.to), ..edge.clone() }).collect();
        let fresh: Vec<Uuid> = shapes.iter().map(|shape| shape.id).chain(edges.iter().map(|edge| edge.id)).collect();
        self.change(|doc| {
            doc.shapes.extend(shapes);
            doc.edges.extend(edges);
        });
        self.select(fresh);
    }

    fn duplicate(self) {
        let part = self.selection_doc();
        self.add_copy(&part, (GRID * 2.0, GRID * 2.0));
    }

    fn copy(self) {
        let part = self.selection_doc();
        if !part.shapes.is_empty() || !part.edges.is_empty() {
            let mut clipboard = self.clipboard;
            clipboard.set(Some(part));
        }
    }

    fn paste(self) {
        let Some(part) = self.clipboard.peek().clone() else {
            return;
        };
        self.add_copy(&part, (GRID * 2.0, GRID * 2.0));
        // Paste again, and the next lands further along.
        let mut clipboard = self.clipboard;
        clipboard.set(Some(self.selection_doc()));
    }

    /// The middle of what's on screen.
    fn view_center(self) -> Pt {
        let (_, _, width, height) = *self.frame.peek();
        let view = *self.view.peek();
        (view.x + width / 2.0 / view.zoom, view.y + height / 2.0 / view.zoom)
    }

    /// Adds a shape centred on `at` (or the middle of the screen, nudged
    /// clear of any shape already there), selects it, and returns it.
    fn insert(self, kind: ShapeKind, at: Option<Pt>) -> Option<Uuid> {
        if !self.can_edit {
            return None;
        }
        let (w, h) = kind.default_size();
        let (mut cx, mut cy) = at.unwrap_or_else(|| self.view_center());
        if at.is_none() {
            let doc = self.doc.peek();
            while doc.shapes.iter().any(|shape| (shape.center().0 - cx).abs() < 1.0 && (shape.center().1 - cy).abs() < 1.0) {
                cx += GRID * 2.0;
                cy += GRID * 2.0;
            }
        }
        let shape = Shape::new(kind, snap(cx - w / 2.0), snap(cy - h / 2.0), w, h);
        let id = shape.id;
        self.change(|doc| doc.shapes.push(shape));
        self.select(vec![id]);
        Some(id)
    }

    /// Starts writing in a shape or on an arrow.
    fn edit_text(self, id: Uuid) {
        if !self.can_edit {
            return;
        }
        let doc = self.doc.peek();
        let text = match (doc.shape(id), doc.edge(id)) {
            (Some(shape), _) => shape.text.clone(),
            (_, Some(edge)) => edge.label.clone(),
            _ => return,
        };
        drop(doc);
        let (mut editing, mut draft) = (self.editing, self.draft);
        draft.set(text);
        editing.set(Some(id));
        self.select(vec![id]);
    }

    /// Puts what was typed in place, and stops writing.
    fn finish_text(self) {
        let Some(id) = *self.editing.peek() else {
            return;
        };
        let text = self.draft.peek().trim_end().to_owned();
        let text: String = text.chars().take(crate::models::diagram::MAX_TEXT).collect();
        self.change(|doc| {
            if let Some(shape) = doc.shape_mut(id) {
                shape.text = text;
            } else if let Some(edge) = doc.edge_mut(id) {
                edge.label = text;
            }
        });
        let mut editing = self.editing;
        editing.set(None);
        focus_canvas(self.uid);
    }

    /// What's under `at`, handles first.
    fn hit(self, at: Pt) -> Hit {
        let doc = self.doc.peek();
        let zoom = self.view.peek().zoom;
        let near = |p: Pt, r: f64| (p.0 - at.0).abs() <= r / zoom && (p.1 - at.1).abs() <= r / zoom;
        let selected = self.selected.peek();
        if self.can_edit
            && let [only] = selected.as_slice()
        {
            if let Some(shape) = doc.shape(*only) {
                for handle in Handle::ALL {
                    let (fx, fy) = handle.at();
                    if near((shape.x + shape.w * fx, shape.y + shape.h * fy), 6.0) {
                        return Hit::Resize(shape.id, handle);
                    }
                }
                for side in quick_sides(&doc, shape, zoom) {
                    if near(side.arrow_at(shape, ARROW_GAP / zoom), 9.0) {
                        return Hit::Arrow(shape.id, side);
                    }
                }
            }
            if let Some(edge) = doc.edge(*only) {
                let route = doc.route(edge);
                if near(route[0], 7.0) {
                    return Hit::EdgeEnd(edge.id, true);
                }
                if near(route[route.len() - 1], 7.0) {
                    return Hit::EdgeEnd(edge.id, false);
                }
            }
        }
        for edge in doc.edges.iter().rev() {
            if distance_to_route(&doc.route(edge), at) <= 5.0 / zoom {
                return Hit::Edge(edge.id);
            }
            if !edge.label.is_empty() {
                let (lx, ly) = doc.label_point(edge);
                if (lx - at.0).abs() <= 30.0 && (ly - at.1).abs() <= 10.0 {
                    return Hit::Edge(edge.id);
                }
            }
        }
        match doc.shape_at(at) {
            Some(shape) => Hit::Shape(shape.id),
            None => Hit::Nothing,
        }
    }

    /// Zooms to `zoom`, keeping canvas point `at` where it is on screen.
    fn zoom_at(self, zoom: f64, at: Pt) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let mut view = self.view;
        let old = *view.peek();
        // Where `at` is on screen now, relative to the canvas.
        let (sx, sy) = ((at.0 - old.x) * old.zoom, (at.1 - old.y) * old.zoom);
        view.set(View { x: at.0 - sx / zoom, y: at.1 - sy / zoom, zoom });
    }

    /// Zooms in or out by a step, about the middle of the screen.
    fn zoom_step(self, factor: f64) {
        let zoom = self.view.peek().zoom * factor;
        self.zoom_at(zoom, self.view_center());
    }

    /// Fits the whole drawing on screen, at most at 100%.
    fn fit(self) {
        let (_, _, width, height) = *self.frame.peek();
        let mut view = self.view;
        let Some((x, y, w, h)) = self.doc.peek().bounds() else {
            view.set(View { x: -width / 2.0, y: -height / 2.0, zoom: 1.0 });
            return;
        };
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let pad = 60.0;
        let zoom = ((width - pad * 2.0) / w.max(1.0)).min((height - pad * 2.0) / h.max(1.0)).clamp(MIN_ZOOM, 1.0);
        view.set(View { x: x + w / 2.0 - width / 2.0 / zoom, y: y + h / 2.0 - height / 2.0 / zoom, zoom });
    }

    fn press(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = self.to_canvas((client.x, client.y));
        let modifiers = event.modifiers();
        let shift = modifiers.shift();
        let middle = matches!(event.trigger_button(), Some(dioxus::html::input_data::MouseButton::Auxiliary));
        if self.editing.peek().is_some() {
            self.finish_text();
        }
        self.measure();
        capture(self.uid, event.pointer_id());
        let mut gesture = self.gesture;

        if middle || *self.space_held.peek() || !self.can_edit {
            // Viewers can still select, to see what's what; only pan.
            if !self.can_edit && !middle && !*self.space_held.peek() {
                match self.hit(at) {
                    Hit::Shape(id) | Hit::Edge(id) => {
                        self.select(vec![id]);
                        return;
                    }
                    _ => self.select(Vec::new()),
                }
            }
            gesture.set(Some(Gesture::Pan { from: (client.x, client.y), view: *self.view.peek() }));
            return;
        }

        let hit = self.hit(at);
        if *self.tool.peek() == Tool::Line {
            let from = match hit {
                Hit::Shape(id) => self.doc.peek().shape(id).map(End::on).unwrap_or_else(|| End::at(at.0, at.1)),
                _ => End::at(snap(at.0), snap(at.1)),
            };
            gesture.set(Some(Gesture::Connect { from, side: None, at, moved: false }));
            return;
        }

        match hit {
            Hit::Arrow(id, side) => {
                let from = self.doc.peek().shape(id).map(End::on);
                if let Some(from) = from {
                    gesture.set(Some(Gesture::Connect { from, side: Some(side), at, moved: false }));
                }
            }
            Hit::Resize(id, handle) => {
                let doc = self.doc.peek().clone();
                if let Some(shape) = doc.shape(id) {
                    let rect = (shape.x, shape.y, shape.w, shape.h);
                    gesture.set(Some(Gesture::Resize { id, handle, from: at, rect, before: doc }));
                }
            }
            Hit::EdgeEnd(edge, start) => {
                let before = self.doc.peek().clone();
                gesture.set(Some(Gesture::Reconnect { edge, start, before }));
            }
            Hit::Shape(id) | Hit::Edge(id) => {
                let mut selected = self.selected.peek().clone();
                if shift {
                    if let Some(i) = selected.iter().position(|other| *other == id) {
                        selected.remove(i);
                        self.select(selected);
                        return;
                    }
                    selected.push(id);
                } else if !selected.contains(&id) {
                    selected = vec![id];
                }
                self.select(selected.clone());
                let doc = self.doc.peek().clone();
                let shapes: Vec<(Uuid, Pt)> =
                    doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).map(|shape| (shape.id, (shape.x, shape.y))).collect();
                let mut ends = Vec::new();
                for edge in doc.edges.iter().filter(|edge| selected.contains(&edge.id)) {
                    if edge.from.shape.is_none() {
                        ends.push((edge.id, true, (edge.from.x, edge.from.y)));
                    }
                    if edge.to.shape.is_none() {
                        ends.push((edge.id, false, (edge.to.x, edge.to.y)));
                    }
                }
                gesture.set(Some(Gesture::Move { from: at, shapes, ends, pressed: id, moved: false, before: doc }));
            }
            Hit::Nothing => {
                if !shift {
                    self.select(Vec::new());
                }
                gesture.set(Some(Gesture::Marquee { from: at, at, add: shift }));
            }
        }
    }

    fn drag(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = self.to_canvas((client.x, client.y));
        let mut pointer = self.pointer;
        pointer.set(Some(at));
        let free = event.modifiers().alt();
        let gesture = self.gesture.peek().clone();
        let Some(gesture) = gesture else {
            self.hover(at);
            return;
        };
        let mut current = self.gesture;
        let mut doc = self.doc;
        match gesture {
            Gesture::Pan { from, view } => {
                let mut v = self.view;
                v.set(View { x: view.x - (client.x - from.0) / view.zoom, y: view.y - (client.y - from.1) / view.zoom, ..view });
            }
            Gesture::Move { from, shapes, ends, pressed, moved, before } => {
                let (mut dx, mut dy) = (at.0 - from.0, at.1 - from.1);
                let zoom = self.view.peek().zoom;
                if !moved && dx.abs() * zoom < 3.0 && dy.abs() * zoom < 3.0 {
                    return;
                }
                // The first shape lands on the grid; the rest keep their
                // places around it.
                if let Some((_, (x, y))) = shapes.first()
                    && !free
                {
                    dx = snap(x + dx) - x;
                    dy = snap(y + dy) - y;
                }
                {
                    let mut doc = doc.write();
                    for (id, (x, y)) in &shapes {
                        if let Some(shape) = doc.shape_mut(*id) {
                            shape.x = x + dx;
                            shape.y = y + dy;
                        }
                    }
                    for (id, start, (x, y)) in &ends {
                        if let Some(edge) = doc.edge_mut(*id) {
                            let end = if *start { &mut edge.from } else { &mut edge.to };
                            end.x = x + dx;
                            end.y = y + dy;
                        }
                    }
                }
                current.set(Some(Gesture::Move { from, shapes, ends, pressed, moved: true, before }));
            }
            Gesture::Resize { id, handle, from, rect, .. } => {
                let (x0, y0, w0, h0) = rect;
                let (fx, fy) = handle.at();
                let (dx, dy) = (at.0 - from.0, at.1 - from.1);
                let min = 10.0;
                let (mut x, mut y, mut w, mut h) = (x0, y0, w0, h0);
                if fx == 0.0 {
                    let left = if free { x0 + dx } else { snap(x0 + dx) };
                    x = left.min(x0 + w0 - min);
                    w = x0 + w0 - x;
                } else if fx == 1.0 {
                    let right = if free { x0 + w0 + dx } else { snap(x0 + w0 + dx) };
                    w = (right - x0).max(min);
                }
                if fy == 0.0 {
                    let top = if free { y0 + dy } else { snap(y0 + dy) };
                    y = top.min(y0 + h0 - min);
                    h = y0 + h0 - y;
                } else if fy == 1.0 {
                    let bottom = if free { y0 + h0 + dy } else { snap(y0 + h0 + dy) };
                    h = (bottom - y0).max(min);
                }
                if let Some(shape) = doc.write().shape_mut(id) {
                    (shape.x, shape.y, shape.w, shape.h) = (x, y, w, h);
                }
            }
            Gesture::Connect { from, side, moved, .. } => {
                let zoom = self.view.peek().zoom;
                let start = (from.x, from.y);
                let far = moved || ((at.0 - start.0).abs() + (at.1 - start.1).abs()) * zoom > 6.0;
                current.set(Some(Gesture::Connect { from, side, at, moved: far }));
            }
            Gesture::Reconnect { edge, start, .. } => {
                let target = self.doc.peek().shape_at(at).map(|shape| shape.id);
                let other = self.doc.peek().edge(edge).and_then(|e| if start { e.to.shape } else { e.from.shape });
                let target = target.filter(|id| Some(*id) != other);
                if let Some(edge) = doc.write().edge_mut(edge) {
                    let end = if start { &mut edge.from } else { &mut edge.to };
                    *end = End { shape: target, x: at.0, y: at.1 };
                }
            }
            Gesture::Marquee { from, add, .. } => {
                current.set(Some(Gesture::Marquee { from, at, add }));
            }
        }
    }

    fn release(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = self.to_canvas((client.x, client.y));
        let mut current = self.gesture;
        let Some(gesture) = current.peek().clone() else {
            return;
        };
        current.set(None);
        match gesture {
            Gesture::Pan { .. } => {}
            Gesture::Move { moved, pressed, before, .. } => {
                if moved {
                    self.remember(before);
                } else if !event.modifiers().shift() {
                    self.select(vec![pressed]);
                }
            }
            Gesture::Resize { before, .. } | Gesture::Reconnect { before, .. } => self.remember(before),
            Gesture::Connect { from, side, moved, .. } => {
                self.connect(from, side, at, moved);
                // The arrow tool draws one arrow, then it's back to moving
                // things; a click with it selects what's there.
                let mut tool = self.tool;
                if *tool.peek() == Tool::Line {
                    tool.set(Tool::Select);
                    if !moved {
                        match self.hit(at) {
                            Hit::Shape(id) | Hit::Edge(id) => self.select(vec![id]),
                            _ => self.select(Vec::new()),
                        }
                    }
                }
            }
            Gesture::Marquee { from, add, .. } => {
                let (x0, y0) = (from.0.min(at.0), from.1.min(at.1));
                let (x1, y1) = (from.0.max(at.0), from.1.max(at.1));
                if (x1 - x0) * self.view.peek().zoom < 3.0 && (y1 - y0) * self.view.peek().zoom < 3.0 {
                    return;
                }
                let inside = |p: Pt| p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1;
                let doc = self.doc.peek();
                let mut picked: Vec<Uuid> = if add { self.selected.peek().clone() } else { Vec::new() };
                for shape in &doc.shapes {
                    if inside((shape.x, shape.y)) && inside((shape.x + shape.w, shape.y + shape.h)) && !picked.contains(&shape.id) {
                        picked.push(shape.id);
                    }
                }
                for edge in &doc.edges {
                    if doc.route(edge).iter().all(|p| inside(*p)) && !picked.contains(&edge.id) {
                        picked.push(edge.id);
                    }
                }
                drop(doc);
                self.select(picked);
            }
        }
    }

    /// Ends drawing an arrow from `from` at `at`: to the shape there, or,
    /// from a blue arrow, to a new shape like the first (beside it on a
    /// click, where it's let go on a drag), or to a loose end.
    fn connect(self, from: End, side: Option<Side>, at: Pt, moved: bool) {
        let doc = self.doc.peek().clone();
        let source = from.shape.and_then(|id| doc.shape(id)).cloned();
        let target = doc.shape_at(at).filter(|shape| Some(shape.id) != from.shape).cloned();
        if let Some(target) = target {
            let edge = Edge::new(from, End::on(&target));
            let id = edge.id;
            self.change(|doc| doc.edges.push(edge));
            self.select(vec![id]);
            return;
        }
        match (side, source) {
            (Some(side), Some(source)) => {
                let (cx, cy) = if moved {
                    at
                } else {
                    let (ux, uy) = side.unit();
                    let (sx, sy) = source.center();
                    (sx + ux * (source.w + QUICK_GAP), sy + uy * (source.h + QUICK_GAP))
                };
                let shape = Shape {
                    id: Uuid::new_v4(),
                    x: snap(cx - source.w / 2.0),
                    y: snap(cy - source.h / 2.0),
                    text: String::new(),
                    ..source.clone()
                };
                let edge = Edge::new(from, End::on(&shape));
                let id = shape.id;
                self.change(|doc| {
                    doc.shapes.push(shape);
                    doc.edges.push(edge);
                });
                self.select(vec![id]);
            }
            _ if moved => {
                let edge = Edge { routing: Routing::Straight, ..Edge::new(from, End::at(snap(at.0), snap(at.1))) };
                let id = edge.id;
                self.change(|doc| doc.edges.push(edge));
                self.select(vec![id]);
            }
            _ => {}
        }
    }

    /// Sets the cursor for what's under the pointer.
    fn hover(self, at: Pt) {
        let cursor = if *self.space_held.peek() {
            "grab"
        } else if !self.can_edit {
            "default"
        } else if *self.tool.peek() == Tool::Line {
            "crosshair"
        } else {
            match self.hit(at) {
                Hit::Resize(_, handle) => handle.cursor(),
                Hit::Arrow(..) | Hit::EdgeEnd(..) => "crosshair",
                Hit::Shape(_) | Hit::Edge(_) => "move",
                Hit::Nothing => "default",
            }
        };
        let mut current = self.cursor;
        if *current.peek() != cursor {
            current.set(cursor);
        }
    }

    fn key(self, event: KeyboardEvent) {
        if self.editing.peek().is_some() {
            return;
        }
        let modifiers = event.modifiers();
        let command = modifiers.ctrl() || modifiers.meta();
        let key = event.key();
        let character = match &key {
            Key::Character(c) => Some(c.to_lowercase()),
            _ => None,
        };
        let mut handled = true;
        match (command, character.as_deref(), &key) {
            (true, Some("z"), _) if modifiers.shift() => self.redo(),
            (true, Some("z"), _) => self.undo(),
            (true, Some("y"), _) => self.redo(),
            (true, Some("a"), _) => {
                let doc = self.doc.peek();
                let all: Vec<Uuid> = doc.shapes.iter().map(|s| s.id).chain(doc.edges.iter().map(|e| e.id)).collect();
                drop(doc);
                self.select(all);
            }
            (true, Some("d"), _) => self.duplicate(),
            (true, Some("c"), _) => self.copy(),
            (true, Some("x"), _) => {
                self.copy();
                self.delete_selected();
            }
            (true, Some("v"), _) => self.paste(),
            (true, Some("=" | "+"), _) => self.zoom_step(1.25),
            (true, Some("-"), _) => self.zoom_step(0.8),
            (true, Some("0"), _) => self.zoom_at(1.0, self.view_center()),
            (false, Some(" "), _) => {
                let mut held = self.space_held;
                held.set(true);
                let mut cursor = self.cursor;
                cursor.set("grab");
            }
            (false, _, Key::Delete | Key::Backspace) => self.delete_selected(),
            (false, _, Key::Escape) => {
                self.select(Vec::new());
                let mut tool = self.tool;
                tool.set(Tool::Select);
            }
            (false, _, Key::Enter | Key::F2) => {
                if let [only] = self.selected.peek().as_slice() {
                    self.edit_text(*only);
                }
            }
            (false, _, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown) => {
                let step = if modifiers.shift() { GRID } else { 1.0 };
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-step, 0.0),
                    Key::ArrowRight => (step, 0.0),
                    Key::ArrowUp => (0.0, -step),
                    _ => (0.0, step),
                };
                let ids = self.selected_shapes();
                if ids.is_empty() {
                    handled = false;
                } else {
                    self.change(|doc| {
                        for id in &ids {
                            if let Some(shape) = doc.shape_mut(*id) {
                                shape.x += dx;
                                shape.y += dy;
                            }
                        }
                    });
                }
            }
            (false, Some("v"), _) => {
                let mut tool = self.tool;
                tool.set(Tool::Select);
            }
            (false, Some("l" | "a"), _) => {
                let mut tool = self.tool;
                tool.set(Tool::Line);
            }
            (false, Some(c), _) => match ShapeKind::ALL.into_iter().find(|kind| kind.key().map(String::from).as_deref() == Some(c)) {
                Some(kind) => {
                    let at = *self.pointer.peek();
                    let on_screen = at.is_some_and(|p| self.on_screen(p));
                    self.insert(kind, if on_screen { at } else { None });
                }
                None => handled = false,
            },
            _ => handled = false,
        }
        if handled {
            event.prevent_default();
        }
    }

    fn on_screen(self, at: Pt) -> bool {
        let (_, _, width, height) = *self.frame.peek();
        let view = *self.view.peek();
        let (sx, sy) = ((at.0 - view.x) * view.zoom, (at.1 - view.y) * view.zoom);
        sx >= 0.0 && sy >= 0.0 && sx <= width && sy <= height
    }

    /// Applies a style change to every selected shape and arrow.
    fn restyle(self, shapes: impl Fn(&mut Shape), edges: impl Fn(&mut Edge)) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        self.change(|doc| {
            for shape in doc.shapes.iter_mut().filter(|shape| ids.contains(&shape.id)) {
                shapes(shape);
            }
            for edge in doc.edges.iter_mut().filter(|edge| ids.contains(&edge.id)) {
                edges(edge);
            }
        });
    }

    /// Moves the selected shapes to the top of the pile, or the bottom.
    fn reorder(self, to_front: bool) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        self.change(|doc| {
            let (picked, rest): (Vec<Shape>, Vec<Shape>) = doc.shapes.drain(..).partition(|shape| ids.contains(&shape.id));
            doc.shapes = if to_front { rest.into_iter().chain(picked).collect() } else { picked.into_iter().chain(rest).collect() };
        });
    }
}

/// The sides whose blue arrows `shape` shows: not one that would sit on
/// another shape, where a press should take that shape instead.
fn quick_sides(doc: &DiagramDoc, shape: &Shape, zoom: f64) -> Vec<Side> {
    Side::ALL
        .into_iter()
        .filter(|side| {
            let at = side.arrow_at(shape, ARROW_GAP / zoom);
            doc.shape_at(at).is_none_or(|other| other.id == shape.id)
        })
        .collect()
}

/// To the nearest grid line.
fn snap(v: f64) -> f64 {
    (v / GRID).round() * GRID
}

/// How far `at` is from the nearest part of a line through `route`.
fn distance_to_route(route: &[Pt], at: Pt) -> f64 {
    route
        .windows(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = dx * dx + dy * dy;
            let t = if length == 0.0 { 0.0 } else { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / length).clamp(0.0, 1.0) };
            let (px, py) = (a.0 + dx * t, a.1 + dy * t);
            ((at.0 - px).powi(2) + (at.1 - py).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The canvas's `id`, for a canvas `uid`.
pub fn canvas_id(uid: Uuid) -> String {
    format!("dg-canvas-{}", uid.simple())
}

fn stage_id(uid: Uuid) -> String {
    format!("dg-stage-{}", uid.simple())
}

/// Keeps getting the pointer's moves until it's let go, wherever it goes.
fn capture(uid: Uuid, pointer: i32) {
    document::eval(&format!("document.getElementById('{}')?.setPointerCapture({pointer})", canvas_id(uid)));
}

fn focus_canvas(uid: Uuid) {
    document::eval(&format!(
        "requestAnimationFrame(() => document.getElementById('{}')?.focus({{ preventScroll: true }}))",
        stage_id(uid)
    ));
}

/// The editor, for a diagram that's been loaded, saving it as it goes.
/// `can_edit` is false for viewers and diagrams in the trash: they can
/// look around, not change.
#[component]
pub fn DiagramEditor(board: Uuid, diagram: Diagram, can_edit: bool, status_out: Signal<String>) -> Element {
    let id = diagram.id;
    let state = use_diagram_state(|| diagram.doc.clone());
    // The version last saved, or loaded, and the drawing as it was then:
    // what merges start from.
    let saved = use_signal(|| (diagram.version, diagram.doc.clone()));
    let status = use_signal(|| Status::Saved);
    let sync = Sync { state, saved, status };

    // Saving, and taking in others' changes.
    use_future(move || async move {
        let mut ticks = 0u32;
        loop {
            sleep(TICK_MS).await;
            ticks += 1;
            if *state.busy.peek() {
                continue;
            }
            let (version, base) = saved.peek().clone();
            let mine = state.doc.peek().clone();
            if can_edit && mine != base {
                if let Err(err) = mine.validate() {
                    sync.set_status(Status::Failed(err));
                    continue;
                }
                sync.set_status(Status::Saving);
                match api::diagrams::save_diagram(board, id, version, mine.clone()).await {
                    Ok(Saved::Saved { version }) => {
                        let mut saved = saved;
                        saved.set((version, mine));
                        sync.set_status(Status::Saved);
                    }
                    Ok(Saved::Behind { latest }) => sync.take_in(latest.version, latest.doc),
                    Err(err) => {
                        sync.set_status(Status::Failed(error_text(&err)));
                        // Not straight away again.
                        sleep(TICK_MS * 4).await;
                    }
                }
                continue;
            }
            if !ticks.is_multiple_of(POLL_TICKS) {
                continue;
            }
            let Ok(latest) = api::diagrams::diagram_version(board, id).await else {
                continue;
            };
            if latest != saved.peek().0
                && let Ok(fresh) = api::diagrams::get_diagram(board, id).await
            {
                sync.take_in(fresh.version, fresh.doc);
            }
        }
    });

    // Save what's left when leaving.
    use_drop(move || {
        let (version, base) = saved.peek().clone();
        let mine = state.doc.peek().clone();
        if can_edit && mine != base && mine.validate().is_ok() {
            spawn_forever(async move {
                let _ = api::diagrams::save_diagram(board, id, version, mine).await;
            });
        }
    });

    // The header shows how saving's going.
    use_effect(move || {
        let text = match &*status.read() {
            Status::Saved => if can_edit { "Saved" } else { "" }.to_owned(),
            Status::Saving => "Saving…".to_owned(),
            Status::Merged => "Updated with others' changes".to_owned(),
            Status::Failed(err) => format!("Couldn't save: {err}"),
        };
        if *status_out.peek() != text {
            status_out.set(text);
        }
    });

    rsx! { DiagramCanvas { uid: id, state, can_edit } }
}

/// The canvas and its bars, editing `state`'s drawing. `uid` keeps its
/// elements apart from any other canvas's on the page; `compact` fits it
/// in a smaller box (a flash card), with the shapes along the top.
#[component]
pub fn DiagramCanvas(uid: Uuid, state: DiagramState, can_edit: bool, #[props(default)] compact: bool) -> Element {
    let ed = Ed {
        uid,
        can_edit,
        doc: state.doc,
        busy: state.busy,
        selected: use_signal(Vec::new),
        view: use_signal(|| View { x: -40.0, y: -40.0, zoom: 1.0 }),
        tool: use_signal(|| Tool::Select),
        gesture: use_signal(|| None),
        undo: state.undo,
        redo: state.redo,
        editing: use_signal(|| None),
        draft: use_signal(String::new),
        clipboard: use_signal(|| None),
        frame: use_signal(|| (0.0, 0.0, 0.0, 0.0)),
        canvas: use_signal(|| None),
        pointer: use_signal(|| None),
        cursor: use_signal(|| "default"),
        dragging_in: use_signal(|| None),
        space_held: use_signal(|| false),
    };
    let mut fitted = use_signal(|| false);

    // Whoever holds the drawing waits for drags to end before saving it.
    use_effect(move || {
        let dragging = ed.gesture.read().is_some();
        let mut busy = ed.busy;
        if *busy.peek() != dragging {
            busy.set(dragging);
        }
    });
    // What's selected or being written in may have gone, with an undo or
    // someone else's change.
    use_effect(move || {
        let _ = ed.doc.read();
        ed.forget_missing();
    });

    let view = *ed.view.read();
    let doc = ed.doc.read().clone();
    let selected = ed.selected.read().clone();
    let gesture = ed.gesture.read().clone();
    let editing = *ed.editing.read();
    let tool = *ed.tool.read();
    let zoom = view.zoom;
    let transform = format!("scale({zoom}) translate({} {})", -view.x, -view.y);
    let grid = GRID * 2.0 * zoom;
    let grid_style = format!(
        "background-size: {grid}px {grid}px; background-position: {}px {}px; cursor: {};",
        -view.x * zoom,
        -view.y * zoom,
        match (&gesture, tool) {
            (Some(Gesture::Pan { .. }), _) => "grabbing",
            (Some(Gesture::Move { .. }), _) => "move",
            (Some(Gesture::Connect { .. } | Gesture::Reconnect { .. }), _) => "crosshair",
            _ => *ed.cursor.read(),
        }
    );

    // Arrows with where they go, worked out once.
    let edges: Vec<Routed> = doc.edges.iter().map(|edge| (edge.clone(), doc.route(edge), doc.label_point(edge))).collect();
    let single_shape = match selected.as_slice() {
        [only] => doc.shape(*only).cloned(),
        _ => None,
    };
    let selected_shapes: Vec<Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).cloned().collect();
    let selected_edges: Vec<(Edge, Vec<Pt>)> =
        edges.iter().filter(|(edge, ..)| selected.contains(&edge.id)).map(|(edge, route, _)| (edge.clone(), route.clone())).collect();

    // While drawing an arrow: from where to where, and the shape it'd end
    // on.
    let preview = match &gesture {
        Some(Gesture::Connect { from, at, moved: true, .. }) => {
            let target = doc.shape_at(*at).filter(|shape| Some(shape.id) != from.shape).cloned();
            let source = from.shape.and_then(|id| doc.shape(id));
            let end = target.as_ref().map_or(*at, |shape| shape.boundary_point(source.map_or((from.x, from.y), Shape::center)));
            let start = source.map_or((from.x, from.y), |shape| shape.boundary_point(end));
            Some((start, end, target))
        }
        _ => None,
    };
    let reconnect_target = match &gesture {
        Some(Gesture::Reconnect { edge, start, .. }) => {
            doc.edge(*edge).and_then(|edge| if *start { edge.from.shape } else { edge.to.shape }).and_then(|id| doc.shape(id).cloned())
        }
        _ => None,
    };
    let marquee = match &gesture {
        Some(Gesture::Marquee { from, at, .. }) => {
            Some((from.0.min(at.0), from.1.min(at.1), (from.0 - at.0).abs(), (from.1 - at.1).abs()))
        }
        _ => None,
    };
    let empty = doc.shapes.is_empty() && doc.edges.is_empty();
    let handle = 8.0 / zoom;

    // The box to type in, over what's being written in.
    let text_box = editing.and_then(|id| {
        if let Some(shape) = doc.shape(id) {
            Some((
                (shape.x - view.x) * zoom,
                (shape.y - view.y) * zoom,
                shape.w * zoom,
                shape.h * zoom,
                shape.text_size.px() as f64 * zoom,
            ))
        } else {
            doc.edge(id).map(|edge| {
                let (x, y) = doc.label_point(edge);
                let (w, h) = (180.0 * zoom, 60.0 * zoom);
                ((x - view.x) * zoom - w / 2.0, (y - view.y) * zoom - h / 2.0, w, h, TextSize::Small.px() as f64 * zoom)
            })
        }
    });

    rsx! {
        div { class: if compact { "dg-editor dg-compact" } else { "dg-editor" },
            // Keys only count with the canvas focused, not the toolbar's
            // buttons or the header's fields.
            div {
                id: stage_id(uid),
                class: "dg-stage",
                style: grid_style,
                tabindex: "0",
                "aria-label": "Diagram canvas",
                onkeydown: move |event| ed.key(event),
                // A Space let go elsewhere is never heard here.
                onblur: move |_| {
                    let mut held = ed.space_held;
                    if *held.peek() {
                        held.set(false);
                    }
                },
                onkeyup: move |event| {
                    if event.key() == Key::Character(" ".into()) {
                        let mut held = ed.space_held;
                        held.set(false);
                        let mut cursor = ed.cursor;
                        cursor.set("default");
                    }
                },
                onmounted: move |event| async move {
                    let data = event.data();
                    let mut canvas = ed.canvas;
                    canvas.set(Some(data.clone()));
                    if let Ok(rect) = data.get_client_rect().await {
                        let mut frame = ed.frame;
                        frame.set((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));
                        if !*fitted.peek() {
                            fitted.set(true);
                            ed.fit();
                        }
                    }
                },
                onresize: move |_| ed.measure(),
                onwheel: move |event| {
                    event.prevent_default();
                    let delta = event.delta().strip_units();
                    let modifiers = event.modifiers();
                    if modifiers.ctrl() || modifiers.meta() {
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        // A mouse wheel's click is about 100, a trackpad
                        // pinch's steps a few each: about a quarter per
                        // click, smooth for a pinch.
                        let zoom = ed.view.peek().zoom * (-delta.y.clamp(-60.0, 60.0) * 0.004).exp();
                        ed.zoom_at(zoom, at);
                    } else {
                        let mut v = ed.view;
                        let now = *v.peek();
                        let (dx, dy) = if modifiers.shift() && delta.x == 0.0 { (delta.y, 0.0) } else { (delta.x, delta.y) };
                        v.set(View { x: now.x + dx / now.zoom, y: now.y + dy / now.zoom, ..now });
                    }
                },
                ondragover: move |event| {
                    if ed.dragging_in.peek().is_some() {
                        event.prevent_default();
                    }
                },
                ondrop: move |event| {
                    event.prevent_default();
                    let mut dragging = ed.dragging_in;
                    let kind = dragging.peek().to_owned();
                    if let Some(kind) = kind {
                        dragging.set(None);
                        let client = event.client_coordinates();
                        ed.measure();
                        ed.insert(kind, Some(ed.to_canvas((client.x, client.y))));
                        focus_canvas(ed.uid);
                    }
                },
                svg {
                    id: canvas_id(uid),
                    class: "dg-canvas",
                    onpointerdown: move |event| ed.press(event),
                    onpointermove: move |event| ed.drag(event),
                    onpointerup: move |event| ed.release(event),
                    onpointercancel: move |event| ed.release(event),
                    ondoubleclick: move |event| {
                        if !ed.can_edit {
                            return;
                        }
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        match ed.hit(at) {
                            Hit::Shape(id) | Hit::Edge(id) => ed.edit_text(id),
                            Hit::Nothing if *ed.tool.peek() == Tool::Select => {
                                if let Some(id) = ed.insert(ShapeKind::Rounded, Some(at)) {
                                    ed.edit_text(id);
                                }
                            }
                            _ => {}
                        }
                    },
                    g { transform,
                        for shape in doc.shapes.iter().cloned() {
                            g { key: "{shape.id}", class: "dg-shape",
                                ShapeOutline { shape: shape.clone() }
                                if editing != Some(shape.id) {
                                    ShapeText { shape }
                                }
                            }
                        }
                        for (edge, route, at) in edges.iter().cloned() {
                            g { key: "{edge.id}", class: "dg-edge",
                                EdgeLine { route, edge: edge.clone() }
                                if editing != Some(edge.id) {
                                    EdgeLabel { at, edge }
                                }
                            }
                        }

                        // What's selected, and its handles.
                        for shape in selected_shapes {
                            rect {
                                key: "sel-{shape.id}",
                                class: "dg-selection",
                                x: shape.x - 3.0 / zoom,
                                y: shape.y - 3.0 / zoom,
                                width: shape.w + 6.0 / zoom,
                                height: shape.h + 6.0 / zoom,
                                stroke_width: 1.5 / zoom,
                                stroke_dasharray: "{4.0 / zoom} {3.0 / zoom}",
                            }
                        }
                        for (edge, route) in selected_edges {
                            g { key: "sel-{edge.id}",
                                EdgeLine { route: route.clone(), edge: edge.clone(), highlight: true }
                                if can_edit {
                                    circle { class: "dg-handle", cx: route[0].0, cy: route[0].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                                    circle { class: "dg-handle", cx: route[route.len() - 1].0, cy: route[route.len() - 1].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                                }
                            }
                        }
                        if let Some(shape) = single_shape.filter(|_| can_edit && gesture.is_none() && editing.is_none()) {
                            for side in quick_sides(&doc, &shape, zoom) {
                                polygon {
                                    key: "arrow-{side:?}",
                                    class: "dg-quick",
                                    points: side.triangle(side.arrow_at(&shape, ARROW_GAP / zoom), 7.0 / zoom),
                                }
                            }
                            for h in Handle::ALL {
                                rect {
                                    key: "handle-{h:?}",
                                    class: "dg-handle",
                                    x: shape.x + shape.w * h.at().0 - handle / 2.0,
                                    y: shape.y + shape.h * h.at().1 - handle / 2.0,
                                    width: handle,
                                    height: handle,
                                    stroke_width: 1.5 / zoom,
                                }
                            }
                        }
                        if let Some((start, end, target)) = preview {
                            if let Some(target) = target {
                                rect {
                                    class: "dg-target",
                                    x: target.x - 4.0 / zoom,
                                    y: target.y - 4.0 / zoom,
                                    width: target.w + 8.0 / zoom,
                                    height: target.h + 8.0 / zoom,
                                    stroke_width: 2.0 / zoom,
                                }
                            }
                            line {
                                class: "dg-preview",
                                x1: start.0,
                                y1: start.1,
                                x2: end.0,
                                y2: end.1,
                                stroke_width: 1.5 / zoom,
                                stroke_dasharray: "{5.0 / zoom} {4.0 / zoom}",
                            }
                        }
                        if let Some(target) = reconnect_target {
                            rect {
                                class: "dg-target",
                                x: target.x - 4.0 / zoom,
                                y: target.y - 4.0 / zoom,
                                width: target.w + 8.0 / zoom,
                                height: target.h + 8.0 / zoom,
                                stroke_width: 2.0 / zoom,
                            }
                        }
                        if let Some((x, y, w, h)) = marquee {
                            rect { class: "dg-marquee", x, y, width: w, height: h, stroke_width: 1.0 / zoom }
                        }
                    }
                }
                if let Some((left, top, width, height, size)) = text_box {
                    textarea {
                        class: "dg-text-input",
                        style: "left: {left}px; top: {top}px; width: {width}px; height: {height}px; font-size: {size}px;",
                        "aria-label": "Text",
                        value: "{ed.draft}",
                        oninput: move |event| {
                            let mut draft = ed.draft;
                            draft.set(event.value());
                        },
                        onkeydown: move |event| {
                            event.stop_propagation();
                            let modifiers = event.modifiers();
                            if event.key() == Key::Escape || (event.key() == Key::Enter && (modifiers.ctrl() || modifiers.meta())) {
                                event.prevent_default();
                                ed.finish_text();
                            }
                        },
                        onblur: move |_| ed.finish_text(),
                        onmounted: move |event| async move {
                            let _ = event.data().set_focus(true).await;
                            document::eval("document.querySelector('.dg-text-input')?.select()");
                        },
                    }
                }
                if empty && can_edit {
                    div { class: "dg-hint",
                        p {
                            if compact { "Pick a shape above, " } else { "Pick a shape on the left, " }
                            "or double-click anywhere to add a box."
                        }
                        p { "Select a shape and drag one of its blue arrows to connect it to another." }
                    }
                }
                if empty && !can_edit {
                    div { class: "dg-hint", p { "Nothing's been drawn here yet." } }
                }
            }

            if can_edit {
                Toolbar { ed }
            }
            if can_edit && !selected.is_empty() && editing.is_none() {
                StylePanel { ed }
            }
            ZoomBar { ed }
        }
    }
}

/// What `DiagramEditor` keeps in step with the server.
#[derive(Clone, Copy)]
struct Sync {
    state: DiagramState,
    saved: Signal<(i32, DiagramDoc)>,
    status: Signal<Status>,
}

impl Sync {
    fn set_status(self, next: Status) {
        let mut status = self.status;
        if *status.peek() != next {
            status.set(next);
        }
    }

    /// Takes in a newer version someone else saved, keeping what's not yet
    /// saved here on top, and the undo steps working on top of theirs.
    fn take_in(self, version: i32, theirs: DiagramDoc) {
        let (_, base) = self.saved.peek().clone();
        let mine = self.state.doc.peek().clone();
        let merged = DiagramDoc::merge(&base, &mine, &theirs);
        let (mut saved, mut doc, mut undo, mut redo) = (self.saved, self.state.doc, self.state.undo, self.state.redo);
        for stack in [&mut undo, &mut redo] {
            let rebased: Vec<DiagramDoc> = stack.peek().iter().map(|step| DiagramDoc::merge(&base, step, &theirs)).collect();
            stack.set(rebased);
        }
        saved.set((version, theirs));
        if *doc.peek() != merged {
            doc.set(merged);
        }
        self.set_status(if mine == base { Status::Saved } else { Status::Merged });
    }
}

/// The shapes to add, and the select and arrow tools, down the left.
#[component]
fn Toolbar(ed: Ed) -> Element {
    let tool = *ed.tool.read();
    rsx! {
        div { class: "dg-toolbar", role: "toolbar", "aria-label": "Shapes",
            button {
                class: if tool == Tool::Select { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "Select (V)",
                "aria-label": "Select",
                "aria-pressed": tool == Tool::Select,
                onclick: move |_| {
                    let mut t = ed.tool;
                    t.set(Tool::Select);
                    focus_canvas(ed.uid);
                },
                Icon { paths: icon::POINTER, size: 18 }
            }
            button {
                class: if tool == Tool::Line { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "Arrow (L): drag from one shape to another, for one arrow",
                "aria-label": "Arrow",
                "aria-pressed": tool == Tool::Line,
                onclick: move |_| {
                    let mut t = ed.tool;
                    t.set(if *t.peek() == Tool::Line { Tool::Select } else { Tool::Line });
                    focus_canvas(ed.uid);
                },
                Icon { paths: icon::ARROW_LINE, size: 18 }
            }
            span { class: "dg-tool-gap" }
            for kind in ShapeKind::ALL {
                button {
                    key: "{kind:?}",
                    class: "dg-tool",
                    r#type: "button",
                    draggable: "true",
                    title: match kind.key() {
                        Some(key) => format!("{} ({}): click, or drag onto the canvas", kind.label(), key.to_ascii_uppercase()),
                        None => format!("{}: click, or drag onto the canvas", kind.label()),
                    },
                    "aria-label": "Add {kind.label()}",
                    onclick: move |_| {
                        ed.insert(kind, None);
                        let mut t = ed.tool;
                        t.set(Tool::Select);
                        focus_canvas(ed.uid);
                    },
                    ondragstart: move |event| {
                        let _ = event.data_transfer().set_data("text/plain", kind.label());
                        event.data_transfer().set_effect_allowed("copy");
                        let mut dragging = ed.dragging_in;
                        dragging.set(Some(kind));
                    },
                    ondragend: move |_| {
                        let mut dragging = ed.dragging_in;
                        dragging.set(None);
                    },
                    ShapeIcon { kind }
                }
            }
        }
    }
}

/// A small drawing of a kind of shape, for the toolbar.
#[component]
fn ShapeIcon(kind: ShapeKind) -> Element {
    let shape = Shape { fill: None, ..Shape::new(kind, 3.0, 5.0, 18.0, 14.0) };
    let shape = if kind == ShapeKind::Text { Shape { text: "T".into(), ..shape } } else { shape };
    rsx! {
        svg { class: "dg-tool-shape", width: "24", height: "24", view_box: "0 0 24 24", "aria-hidden": "true",
            if kind == ShapeKind::Text {
                text { x: "12", y: "17", text_anchor: "middle", font_size: "15", font_weight: "600", fill: "currentColor", "T" }
            } else {
                ShapeOutline { shape }
            }
        }
    }
}

/// Colors, text and arrow styles for what's selected, and arranging it.
#[component]
fn StylePanel(ed: Ed) -> Element {
    let doc = ed.doc.read();
    let selected = ed.selected.read();
    let shapes: Vec<Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).cloned().collect();
    let edges: Vec<Edge> = doc.edges.iter().filter(|edge| selected.contains(&edge.id)).cloned().collect();
    drop(doc);
    drop(selected);
    let first_shape = shapes.first().cloned();
    let first_edge = edges.first().cloned();
    let stroke_now = first_shape.as_ref().map(|s| s.stroke.clone()).or_else(|| first_edge.as_ref().map(|e| e.stroke.clone())).flatten();
    let fill_now = first_shape.as_ref().and_then(|s| s.fill.clone());
    let size_now = first_shape.as_ref().map(|s| s.text_size);
    let bold_now = first_shape.as_ref().is_some_and(|s| s.bold);

    rsx! {
        aside { class: "dg-panel", "aria-label": "Style",
            if !shapes.is_empty() {
                p { class: "dg-panel-label", "Fill" }
                div { class: "dg-swatches",
                    button {
                        class: if fill_now.is_none() { "dg-swatch dg-swatch-none dg-swatch-on" } else { "dg-swatch dg-swatch-none" },
                        r#type: "button",
                        title: "Default",
                        "aria-label": "Default fill",
                        onclick: move |_| ed.restyle(|shape| shape.fill = None, |_| {}),
                    }
                    for color in FILLS.iter().copied() {
                        button {
                            key: "{color}",
                            class: if fill_now.as_deref() == Some(color) { "dg-swatch dg-swatch-on" } else { "dg-swatch" },
                            style: "background: {color};",
                            r#type: "button",
                            title: "{color}",
                            "aria-label": "Fill {color}",
                            onclick: move |_| ed.restyle(|shape| shape.fill = Some(color.to_owned()), |_| {}),
                        }
                    }
                }
            }
            p { class: "dg-panel-label", if shapes.is_empty() { "Line" } else { "Line and text" } }
            div { class: "dg-swatches",
                button {
                    class: if stroke_now.is_none() { "dg-swatch dg-swatch-none dg-swatch-on" } else { "dg-swatch dg-swatch-none" },
                    r#type: "button",
                    title: "Default",
                    "aria-label": "Default line color",
                    onclick: move |_| ed.restyle(|shape| shape.stroke = None, |edge| edge.stroke = None),
                }
                for color in STROKES.iter().copied() {
                    button {
                        key: "{color}",
                        class: if stroke_now.as_deref() == Some(color) { "dg-swatch dg-swatch-on" } else { "dg-swatch" },
                        style: "background: {color};",
                        r#type: "button",
                        title: "{color}",
                        "aria-label": "Line {color}",
                        onclick: move |_| ed.restyle(|shape| shape.stroke = Some(color.to_owned()), |edge| edge.stroke = Some(color.to_owned())),
                    }
                }
            }
            if !shapes.is_empty() {
                p { class: "dg-panel-label", "Text" }
                div { class: "dg-segmented",
                    for size in TextSize::ALL {
                        button {
                            key: "{size:?}",
                            class: if size_now == Some(size) { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: "Text size {size.label()}",
                            onclick: move |_| ed.restyle(|shape| shape.text_size = size, |_| {}),
                            "{size.label()}"
                        }
                    }
                    button {
                        class: if bold_now { "dg-seg dg-seg-on dg-bold" } else { "dg-seg dg-bold" },
                        r#type: "button",
                        title: "Bold",
                        onclick: move |_| ed.restyle(move |shape| shape.bold = !bold_now, |_| {}),
                        "B"
                    }
                }
            }
            if let Some(edge) = first_edge {
                p { class: "dg-panel-label", "Arrow" }
                div { class: "dg-segmented",
                    for arrow in Arrow::ALL {
                        button {
                            key: "{arrow:?}",
                            class: if edge.arrow == arrow { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: arrow.label(),
                            "aria-label": arrow.label(),
                            onclick: move |_| ed.restyle(|_| {}, |e| e.arrow = arrow),
                            match arrow {
                                Arrow::None => "—",
                                Arrow::End => "→",
                                Arrow::Both => "↔",
                            }
                        }
                    }
                }
                div { class: "dg-segmented",
                    button {
                        class: if edge.routing == Routing::Elbow { "dg-seg dg-seg-on" } else { "dg-seg" },
                        r#type: "button",
                        title: "Right angles",
                        onclick: move |_| ed.restyle(|_| {}, |e| e.routing = Routing::Elbow),
                        "Elbow"
                    }
                    button {
                        class: if edge.routing == Routing::Straight { "dg-seg dg-seg-on" } else { "dg-seg" },
                        r#type: "button",
                        title: "Straight line",
                        onclick: move |_| ed.restyle(|_| {}, |e| e.routing = Routing::Straight),
                        "Straight"
                    }
                    button {
                        class: if edge.dashed { "dg-seg dg-seg-on" } else { "dg-seg" },
                        r#type: "button",
                        title: "Dashed",
                        onclick: move |_| {
                            let dashed = !edge.dashed;
                            ed.restyle(|_| {}, move |e| e.dashed = dashed)
                        },
                        "Dashed"
                    }
                }
            }
            div { class: "dg-panel-actions",
                if !shapes.is_empty() {
                    button { class: "dg-icon-button", r#type: "button", title: "Bring to front", "aria-label": "Bring to front",
                        onclick: move |_| ed.reorder(true),
                        Icon { paths: icon::TO_FRONT, size: 16 }
                    }
                    button { class: "dg-icon-button", r#type: "button", title: "Send to back", "aria-label": "Send to back",
                        onclick: move |_| ed.reorder(false),
                        Icon { paths: icon::TO_BACK, size: 16 }
                    }
                }
                button { class: "dg-icon-button", r#type: "button", title: "Duplicate (Ctrl+D)", "aria-label": "Duplicate",
                    onclick: move |_| ed.duplicate(),
                    Icon { paths: icon::COPY, size: 16 }
                }
                button { class: "dg-icon-button dg-danger", r#type: "button", title: "Delete (Del)", "aria-label": "Delete",
                    onclick: move |_| ed.delete_selected(),
                    Icon { paths: icon::TRASH, size: 16 }
                }
            }
        }
    }
}

/// Undo, redo and zoom, bottom right.
#[component]
fn ZoomBar(ed: Ed) -> Element {
    let percent = (ed.view.read().zoom * 100.0).round();
    let can_undo = !ed.undo.read().is_empty();
    let can_redo = !ed.redo.read().is_empty();
    rsx! {
        div { class: "dg-zoombar",
            if ed.can_edit {
                button { class: "dg-icon-button", r#type: "button", title: "Undo (Ctrl+Z)", "aria-label": "Undo", disabled: !can_undo,
                    onclick: move |_| ed.undo(),
                    Icon { paths: icon::UNDO, size: 16 }
                }
                button { class: "dg-icon-button", r#type: "button", title: "Redo (Ctrl+Shift+Z)", "aria-label": "Redo", disabled: !can_redo,
                    onclick: move |_| ed.redo(),
                    Icon { paths: icon::REDO, size: 16 }
                }
                span { class: "dg-zoombar-gap" }
            }
            button { class: "dg-icon-button", r#type: "button", title: "Zoom out (Ctrl −)", "aria-label": "Zoom out",
                onclick: move |_| ed.zoom_step(0.8),
                "−"
            }
            button { class: "dg-zoom-label", r#type: "button", title: "Back to 100%", onclick: move |_| ed.zoom_at(1.0, ed.view_center()),
                "{percent}%"
            }
            button { class: "dg-icon-button", r#type: "button", title: "Zoom in (Ctrl +)", "aria-label": "Zoom in",
                onclick: move |_| ed.zoom_step(1.25),
                "+"
            }
            button { class: "dg-icon-button", r#type: "button", title: "Fit the whole diagram", "aria-label": "Fit to screen",
                onclick: move |_| ed.fit(),
                Icon { paths: icon::FIT, size: 16 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_rounds_to_the_grid() {
        assert_eq!(snap(14.0), 10.0);
        assert_eq!(snap(15.0), 20.0);
        assert_eq!(snap(-14.0), -10.0);
    }

    #[test]
    fn blue_arrows_give_way_to_shapes_beside() {
        let shape = Shape::new(ShapeKind::Rect, 0.0, 0.0, 100.0, 60.0);
        // 20 below: the bottom arrow, 22 out, would sit on it.
        let below = Shape::new(ShapeKind::Rect, 0.0, 80.0, 100.0, 60.0);
        let doc = DiagramDoc { shapes: vec![shape.clone(), below], edges: Vec::new() };
        assert_eq!(quick_sides(&doc, &shape, 1.0), vec![Side::Top, Side::Right, Side::Left]);
        // Zoomed in, the arrow's closer in canvas terms and clear of it.
        assert_eq!(quick_sides(&doc, &shape, 2.0), Side::ALL.to_vec());
    }

    #[test]
    fn distance_to_a_bent_line() {
        let route = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(distance_to_route(&route, (5.0, 3.0)), 3.0);
        assert_eq!(distance_to_route(&route, (12.0, 5.0)), 2.0);
        assert_eq!(distance_to_route(&route, (-4.0, 3.0)), 5.0);
    }
}
