//! Pressing and dragging on the canvas: what a press lands on (`Ed::hit`),
//! what the drag that follows does (`Gesture`), and how it ends.
//!
//! Dragging an empty spot moves the screen, as in Miro and on a map, and
//! as one finger does on a touch screen (two pinch to zoom); with Shift,
//! Ctrl or Cmd held it draws a box to select what's inside instead. A
//! locked shape is part of the background: dragging it moves the screen
//! too.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    ARROW_GAP, Ed, MAX_ZOOM, MIN_ZOOM, Pt, ROTATE_GAP, Tool, View, capture,
    guides::{self, Guide},
    snap,
};
use crate::pages::board::diagram::canvas::on_text_below;
use models::diagram::{DiagramDoc, Edge, End, Rect, Routing, Shape, ShapeKind, Side, distance_to_route};

/// The gap between a shape and the one its blue arrow adds.
const QUICK_GAP: f64 = 60.0;
/// How close (in screen pixels) a shape's edge comes to another's before
/// it snaps to it, and an arrow's end to a side's middle before it's fixed
/// there.
const SNAP_REACH: f64 = 6.0;
const ANCHOR_REACH: f64 = 12.0;

/// Which handle resizes a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Handle {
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
    pub(super) const ALL: [Handle; 8] =
        [Handle::N, Handle::Ne, Handle::E, Handle::Se, Handle::S, Handle::Sw, Handle::W, Handle::Nw];

    /// Where it sits as a fraction of the shape across and down.
    pub(super) fn at(self) -> (f64, f64) {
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

/// `p` turned `degrees` clockwise about `about`.
fn turn(p: Pt, about: Pt, degrees: f64) -> Pt {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (dx, dy) = (p.0 - about.0, p.1 - about.1);
    (about.0 + dx * cos - dy * sin, about.1 + dx * sin + dy * cos)
}

/// Where `side`'s blue arrow sits for `shape`, `gap` outside it, and which
/// way it points.
pub(super) fn quick_arrow(shape: &Shape, side: Side, gap: f64) -> (Pt, Pt) {
    let (fx, fy) = side.at();
    let (ux, uy) = side.unit();
    let local = (shape.x + shape.w * fx + ux * gap, shape.y + shape.h * fy + uy * gap);
    (shape.to_world(local), turn((ux, uy), (0.0, 0.0), shape.rotation))
}

/// A blue arrow's triangle at `at`, pointing `dir`.
pub(super) fn triangle(at: Pt, dir: Pt, size: f64) -> String {
    let (ux, uy) = dir;
    let tip = (at.0 + ux * size, at.1 + uy * size);
    let back = (at.0 - ux * size * 0.6, at.1 - uy * size * 0.6);
    let left = (back.0 - uy * size * 0.8, back.1 + ux * size * 0.8);
    let right = (back.0 + uy * size * 0.8, back.1 - ux * size * 0.8);
    format!("{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}", tip.0, tip.1, left.0, left.1, right.0, right.1)
}

/// Where a shape's turning handle is: out from its top right corner.
pub(super) fn rotate_handle(shape: &Shape, zoom: f64) -> Pt {
    let gap = ROTATE_GAP / zoom;
    shape.to_world((shape.x + shape.w + gap, shape.y - gap))
}

/// The turn that puts a shape's turning handle on the line from its middle
/// to `at`, in degrees.
fn rotation_toward(shape: &Shape, at: Pt, zoom: f64) -> f64 {
    let gap = ROTATE_GAP / zoom;
    let (cx, cy) = shape.center();
    // Where the handle is from the middle with no turn.
    let upright = (-(shape.h / 2.0 + gap)).atan2(shape.w / 2.0 + gap);
    ((at.1 - cy).atan2(at.0 - cx) - upright).to_degrees()
}

/// Where a shape's resize handle is.
pub(super) fn handle_at(shape: &Shape, handle: Handle) -> Pt {
    let (fx, fy) = handle.at();
    shape.to_world((shape.x + shape.w * fx, shape.y + shape.h * fy))
}

/// The side of `shape` whose middle `at` is near enough to fix an arrow
/// to.
pub(super) fn anchor_near(shape: &Shape, at: Pt, zoom: f64) -> Option<Side> {
    Side::ALL.into_iter().find(|side| {
        let p = shape.anchor_point(*side);
        (p.0 - at.0).abs() <= ANCHOR_REACH / zoom && (p.1 - at.1).abs() <= ANCHOR_REACH / zoom
    })
}

/// The end an arrow dropped at `at` gets: on the shape there (fixed to a
/// side if it's at its middle), or loose. Never on `not`.
pub(super) fn end_at(doc: &DiagramDoc, at: Pt, zoom: f64, not: Option<Uuid>) -> End {
    match doc.shape_at(at).filter(|shape| Some(shape.id) != not) {
        Some(shape) => match anchor_near(shape, at, zoom) {
            Some(side) => End::fixed(shape, side),
            None => End::on(shape),
        },
        None => End::at(snap(at.0), snap(at.1)),
    }
}

/// What a press landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    /// A selected shape's blue arrow.
    Arrow(Uuid, Side),
    /// A selected shape's resize handle.
    Resize(Uuid, Handle),
    /// A selected shape's turning handle.
    Rotate(Uuid),
    /// One end of a selected arrow: its start if `true`.
    EdgeEnd(Uuid, bool),
    /// The handle in the middle of a selected arrow that bends it.
    Bend(Uuid),
    /// A bend of a selected straight arrow, by its place in `points`.
    Waypoint(Uuid, usize),
    /// The middle of a run of a selected straight arrow, where dragging
    /// adds a bend: the run after its `index`th point.
    Midpoint(Uuid, usize),
    Edge(Uuid),
    Shape(Uuid),
    Nothing,
}

/// How far, in screen pixels, a finger can move during a tap on an empty
/// spot and still have it count as a tap (clearing the selection).
const TAP_SLACK: f64 = 12.0;

/// What a click without a drag does when the screen was being moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Click {
    Nothing,
    /// Pressed on an empty spot: clears the selection.
    Clear,
    /// Pressed on a locked shape (or anything, for a viewer): selects it.
    Select(Uuid),
}

/// What a drag is doing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Gesture {
    Pan {
        from: Pt,
        view: View,
        click: Click,
    },
    /// Two fingers: zooming about the point between them, and moving with
    /// it.
    Pinch {
        distance: f64,
        middle: Pt,
        view: View,
    },
    Move {
        from: Pt,
        /// Each shape moving, where it started.
        shapes: Vec<(Uuid, Pt)>,
        /// Loose ends of selected arrows, where they started.
        ends: Vec<(Uuid, bool, Pt)>,
        /// Bends of arrows moving with them, where they started.
        points: Vec<(Uuid, Vec<Pt>)>,
        /// The box around the shapes moving, where it started, and those
        /// staying put, to line up with.
        around: Option<Rect>,
        others: Vec<Rect>,
        /// What was pressed, to select alone if it turns out to be a click.
        pressed: Uuid,
        moved: bool,
        before: DiagramDoc,
    },
    Resize {
        id: Uuid,
        handle: Handle,
        from: Pt,
        rect: Rect,
        others: Vec<Rect>,
        before: DiagramDoc,
    },
    Rotate {
        id: Uuid,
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
    Bend {
        edge: Uuid,
        before: DiagramDoc,
    },
    Waypoint {
        edge: Uuid,
        index: usize,
        before: DiagramDoc,
    },
    Marquee {
        from: Pt,
        at: Pt,
        add: bool,
    },
}

impl Ed {
    /// What's under `at`, handles first.
    pub(super) fn hit(self, at: Pt) -> Hit {
        let doc = self.doc.peek();
        let zoom = self.view.peek().zoom;
        let near = |p: Pt, r: f64| (p.0 - at.0).abs() <= r / zoom && (p.1 - at.1).abs() <= r / zoom;
        let selected = self.selected.peek();
        if self.can_edit
            && let [only] = selected.as_slice()
        {
            if let Some(shape) = doc.shape(*only).filter(|shape| !shape.locked) {
                if near(rotate_handle(shape, zoom), 7.0) {
                    return Hit::Rotate(shape.id);
                }
                for handle in Handle::ALL {
                    if near(handle_at(shape, handle), 6.0) {
                        return Hit::Resize(shape.id, handle);
                    }
                }
                for side in quick_sides(&doc, shape, zoom) {
                    if near(quick_arrow(shape, side, ARROW_GAP / zoom).0, 9.0) {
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
                if doc.bend_point(edge).is_some_and(|p| near(p, 7.0)) {
                    return Hit::Bend(edge.id);
                }
                if edge.routing == Routing::Straight {
                    for (i, point) in edge.points.iter().enumerate() {
                        if near(*point, 7.0) {
                            return Hit::Waypoint(edge.id, i);
                        }
                    }
                    for (i, pair) in route.windows(2).enumerate() {
                        let mid = ((pair[0].0 + pair[1].0) / 2.0, (pair[0].1 + pair[1].1) / 2.0);
                        if near(mid, 7.0) {
                            return Hit::Midpoint(edge.id, i);
                        }
                    }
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
            None => match doc.shapes.iter().rev().find(|shape| on_text_below(shape, at)) {
                Some(shape) => Hit::Shape(shape.id),
                None => Hit::Nothing,
            },
        }
    }

    /// Stops what a drag was doing, putting the drawing back as it was
    /// before it: for a second finger, or a long press that opens the menu.
    pub(super) fn cancel_gesture(self) {
        let mut gesture = self.gesture;
        let Some(current) = gesture.peek().clone() else {
            return;
        };
        gesture.set(None);
        let before = match current {
            Gesture::Move { before, .. }
            | Gesture::Resize { before, .. }
            | Gesture::Rotate { before, .. }
            | Gesture::Reconnect { before, .. }
            | Gesture::Bend { before, .. }
            | Gesture::Waypoint { before, .. } => Some(before),
            _ => None,
        };
        if let Some(before) = before {
            let mut doc = self.doc;
            doc.set(before);
        }
        self.clear_guides();
    }

    fn clear_guides(self) {
        let mut guides = self.guides;
        if !guides.peek().is_empty() {
            guides.set(Vec::new());
        }
    }

    fn show_guides(self, shown: Vec<Guide>) {
        let mut guides = self.guides;
        if *guides.peek() != shown {
            guides.set(shown);
        }
    }

    pub(super) fn press(self, event: PointerEvent) {
        use dioxus::html::input_data::MouseButton;
        let client = event.client_coordinates();
        let client = (client.x, client.y);
        let at = self.to_canvas(client);
        let modifiers = event.modifiers();
        let shift = modifiers.shift();
        // Shift, Ctrl or Cmd: add to the selection, or draw a box.
        let picking = shift || modifiers.ctrl() || modifiers.meta();
        let button = event.trigger_button();
        // The right button opens the menu (`oncontextmenu`).
        if matches!(button, Some(MouseButton::Secondary)) {
            return;
        }
        let middle = matches!(button, Some(MouseButton::Auxiliary));
        if self.overlay.peek().is_some() {
            self.open(None);
        }
        if self.editing.peek().is_some() {
            self.finish_text();
        }
        self.measure();
        capture(self.uid, event.pointer_id());
        let mut gesture = self.gesture;

        if event.pointer_type() == "touch" {
            let mut touches = self.touches;
            touches.write().push((event.pointer_id(), client));
            let fingers = touches.peek().clone();
            if fingers.len() >= 2 {
                self.cancel_gesture();
                let (a, b) = (fingers[0].1, fingers[1].1);
                let distance = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt().max(1.0);
                let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                gesture.set(Some(Gesture::Pinch { distance, middle, view: *self.view.peek() }));
                return;
            }
        }

        let hit = self.hit(at);
        if middle || *self.space_held.peek() || !self.can_edit {
            // Viewers can still select, to see what's what.
            let click = if !self.can_edit && !middle && !*self.space_held.peek() {
                match hit {
                    Hit::Shape(id) | Hit::Edge(id) => Click::Select(id),
                    _ => Click::Clear,
                }
            } else {
                Click::Nothing
            };
            gesture.set(Some(Gesture::Pan { from: client, view: *self.view.peek(), click }));
            return;
        }

        let zoom = self.view.peek().zoom;
        if *self.tool.peek() == Tool::Line {
            let from = end_at(&self.doc.peek(), at, zoom, None);
            gesture.set(Some(Gesture::Connect { from, side: None, at, moved: false }));
            return;
        }

        let doc = self.doc.peek().clone();
        match hit {
            Hit::Arrow(id, side) => {
                if let Some(from) = doc.shape(id).map(End::on) {
                    gesture.set(Some(Gesture::Connect { from, side: Some(side), at, moved: false }));
                }
            }
            Hit::Resize(id, handle) => {
                if let Some(shape) = doc.shape(id) {
                    let rect = (shape.x, shape.y, shape.w, shape.h);
                    let others = doc.shapes.iter().filter(|s| s.id != id).map(Shape::aabb).collect();
                    gesture.set(Some(Gesture::Resize { id, handle, from: at, rect, others, before: doc }));
                }
            }
            Hit::Rotate(id) => gesture.set(Some(Gesture::Rotate { id, before: doc })),
            Hit::EdgeEnd(edge, start) => gesture.set(Some(Gesture::Reconnect { edge, start, before: doc })),
            Hit::Bend(edge) => gesture.set(Some(Gesture::Bend { edge, before: doc })),
            Hit::Waypoint(edge, index) => gesture.set(Some(Gesture::Waypoint { edge, index, before: doc })),
            Hit::Midpoint(edge, index) => {
                // A new bend where it was pressed, dragged from there.
                let mut doc_now = self.doc;
                if let Some(e) = doc_now.write().edge_mut(edge) {
                    let index = index.min(e.points.len());
                    e.points.insert(index, at);
                }
                gesture.set(Some(Gesture::Waypoint { edge, index, before: doc }));
            }
            Hit::Shape(id) if doc.shape(id).is_some_and(|s| s.locked) => {
                gesture.set(Some(Gesture::Pan { from: client, view: *self.view.peek(), click: Click::Select(id) }));
            }
            Hit::Shape(id) | Hit::Edge(id) => {
                let picked = self.picking(id);
                let mut selected = self.selected.peek().clone();
                if picking {
                    if selected.contains(&id) {
                        selected.retain(|other| !picked.contains(other));
                        self.select(selected);
                        return;
                    }
                    for id in picked {
                        if !selected.contains(&id) {
                            selected.push(id);
                        }
                    }
                } else if !selected.contains(&id) {
                    selected = picked;
                }
                self.select(selected.clone());
                self.start_move(at, id, &selected, doc);
            }
            Hit::Nothing if picking => {
                // Shift adds what the box takes in to the selection; Ctrl
                // or Cmd starts afresh.
                if !shift {
                    self.select(Vec::new());
                }
                gesture.set(Some(Gesture::Marquee { from: at, at, add: shift }));
            }
            Hit::Nothing => {
                gesture.set(Some(Gesture::Pan { from: client, view: *self.view.peek(), click: Click::Clear }));
            }
        }
    }

    /// Starts moving what's selected: its unlocked shapes, what's inside
    /// any container among them, loose ends of its arrows, and the bends
    /// of arrows going wholly with them.
    fn start_move(self, at: Pt, pressed: Uuid, selected: &[Uuid], doc: DiagramDoc) {
        let mut moving: Vec<Uuid> =
            doc.shapes.iter().filter(|s| selected.contains(&s.id) && !s.locked).map(|s| s.id).collect();
        for id in moving.clone() {
            for inside in doc.contained(id) {
                if !moving.contains(&inside) {
                    moving.push(inside);
                }
            }
        }
        let shapes: Vec<(Uuid, Pt)> =
            doc.shapes.iter().filter(|s| moving.contains(&s.id)).map(|s| (s.id, (s.x, s.y))).collect();
        let mut ends = Vec::new();
        let mut points = Vec::new();
        for edge in &doc.edges {
            let picked = selected.contains(&edge.id);
            if picked {
                if edge.from.shape.is_none() {
                    ends.push((edge.id, true, (edge.from.x, edge.from.y)));
                }
                if edge.to.shape.is_none() {
                    ends.push((edge.id, false, (edge.to.x, edge.to.y)));
                }
            }
            let goes = |end: &End| end.shape.is_none_or(|id| moving.contains(&id));
            let carried = goes(&edge.from) && goes(&edge.to) && (edge.from.shape.is_some() || edge.to.shape.is_some());
            if !edge.points.is_empty() && (picked || carried) {
                points.push((edge.id, edge.points.clone()));
            }
        }
        let around = doc.shapes.iter().filter(|s| moving.contains(&s.id)).map(Shape::aabb).reduce(|a, b| {
            let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
            let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
            (x0, y0, x1 - x0, y1 - y0)
        });
        let others: Vec<Rect> = doc.shapes.iter().filter(|s| !moving.contains(&s.id)).map(Shape::aabb).collect();
        let mut gesture = self.gesture;
        gesture.set(Some(Gesture::Move {
            from: at,
            shapes,
            ends,
            points,
            around,
            others,
            pressed,
            moved: false,
            before: doc,
        }));
    }

    pub(super) fn drag(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let client = (client.x, client.y);
        let at = self.to_canvas(client);
        let mut pointer = self.pointer;
        pointer.set(Some(at));
        if event.pointer_type() == "touch" {
            let mut touches = self.touches;
            if let Some(finger) = touches.write().iter_mut().find(|(id, _)| *id == event.pointer_id()) {
                finger.1 = client;
            }
        }
        let free = event.modifiers().alt();
        let gesture = self.gesture.peek().clone();
        let Some(gesture) = gesture else {
            self.hover(at);
            return;
        };
        let mut current = self.gesture;
        let mut doc = self.doc;
        let zoom = self.view.peek().zoom;
        match gesture {
            Gesture::Pan { from, view, .. } => {
                let mut v = self.view;
                v.set(View {
                    x: view.x - (client.0 - from.0) / view.zoom,
                    y: view.y - (client.1 - from.1) / view.zoom,
                    ..view
                });
            }
            Gesture::Pinch { distance, middle, view } => {
                let fingers = self.touches.peek().clone();
                if fingers.len() < 2 {
                    return;
                }
                let (a, b) = (fingers[0].1, fingers[1].1);
                let now = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt().max(1.0);
                let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let zoom = (view.zoom * now / distance).clamp(MIN_ZOOM, MAX_ZOOM);
                let (left, top, _, _) = *self.frame.peek();
                // The canvas point under where the fingers started, kept
                // under where they are now.
                let held = ((middle.0 - left) / view.zoom + view.x, (middle.1 - top) / view.zoom + view.y);
                let mut v = self.view;
                v.set(View { x: held.0 - (mid.0 - left) / zoom, y: held.1 - (mid.1 - top) / zoom, zoom });
            }
            Gesture::Move { from, shapes, ends, points, around, others, pressed, moved, before } => {
                let (mut dx, mut dy) = (at.0 - from.0, at.1 - from.1);
                // Not moving until it's past a tap's wobble: tapping a
                // shape mustn't nudge it.
                let slack = if event.pointer_type() == "touch" { TAP_SLACK } else { 3.0 };
                if !moved && dx.abs() * zoom < slack && dy.abs() * zoom < slack {
                    return;
                }
                let mut shown = Vec::new();
                if !free {
                    // Lines up with others nearby; otherwise the first
                    // shape lands on the grid and the rest keep their
                    // places around it.
                    let (sx, sy) = match around {
                        Some(r) => {
                            let (sx, sy, _) =
                                guides::snap_box((r.0 + dx, r.1 + dy, r.2, r.3), &others, SNAP_REACH / zoom);
                            (sx, sy)
                        }
                        None => (None, None),
                    };
                    let first = shapes.first().map(|(_, p)| *p);
                    dx = match (sx, first) {
                        (Some(s), _) => dx + s,
                        (None, Some((x, _))) => snap(x + dx) - x,
                        (None, None) => snap(dx),
                    };
                    dy = match (sy, first) {
                        (Some(s), _) => dy + s,
                        (None, Some((_, y))) => snap(y + dy) - y,
                        (None, None) => snap(dy),
                    };
                    if let Some(r) = around {
                        shown = guides::guides_for((r.0 + dx, r.1 + dy, r.2, r.3), &others, sx.is_some(), sy.is_some());
                    }
                }
                self.show_guides(shown);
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
                    for (id, was) in &points {
                        if let Some(edge) = doc.edge_mut(*id) {
                            edge.points = was.iter().map(|(x, y)| (x + dx, y + dy)).collect();
                        }
                    }
                }
                current.set(Some(Gesture::Move {
                    from,
                    shapes,
                    ends,
                    points,
                    around,
                    others,
                    pressed,
                    moved: true,
                    before,
                }));
            }
            Gesture::Resize { id, handle, from, rect, others, .. } => {
                let Some(rotation) = self.doc.peek().shape(id).map(|s| s.rotation) else {
                    return;
                };
                let (rect, shown) =
                    resized(rect, rotation, handle, from, at, &others, if free { 0.0 } else { SNAP_REACH / zoom });
                self.show_guides(shown);
                if let Some(shape) = doc.write().shape_mut(id) {
                    (shape.x, shape.y, shape.w, shape.h) = rect;
                }
            }
            Gesture::Rotate { id, .. } => {
                let Some(angle) = self.doc.peek().shape(id).map(|shape| rotation_toward(shape, at, zoom)) else {
                    return;
                };
                let angle = if free { angle } else { (angle / 15.0).round() * 15.0 };
                if let Some(shape) = doc.write().shape_mut(id) {
                    shape.rotation = angle.rem_euclid(360.0);
                }
            }
            Gesture::Connect { from, side, moved, .. } => {
                let start = (from.x, from.y);
                let far = moved || ((at.0 - start.0).abs() + (at.1 - start.1).abs()) * zoom > 6.0;
                current.set(Some(Gesture::Connect { from, side, at, moved: far }));
            }
            Gesture::Reconnect { edge, start, .. } => {
                let end = {
                    let doc = self.doc.peek();
                    let other = doc.edge(edge).and_then(|e| if start { e.to.shape } else { e.from.shape });
                    match end_at(&doc, at, zoom, other) {
                        End { shape: None, .. } => End::at(at.0, at.1),
                        end => end,
                    }
                };
                if let Some(edge) = doc.write().edge_mut(edge) {
                    *(if start { &mut edge.from } else { &mut edge.to }) = end;
                }
            }
            Gesture::Bend { edge, .. } => {
                let bend = {
                    let doc = self.doc.peek();
                    doc.edge(edge).map(|e| doc.bend_toward(e, at))
                };
                if let Some(bend) = bend {
                    // Whole pixels, and none at all near the middle, so
                    // it's easy to put back straight.
                    let bend = if bend.abs() * zoom < 4.0 { 0.0 } else { bend.round() };
                    if let Some(edge) = doc.write().edge_mut(edge) {
                        edge.bend = bend;
                    }
                }
            }
            Gesture::Waypoint { edge, index, .. } => {
                let point = if free { at } else { (snap(at.0), snap(at.1)) };
                if let Some(edge) = doc.write().edge_mut(edge)
                    && let Some(p) = edge.points.get_mut(index)
                {
                    *p = point;
                }
            }
            Gesture::Marquee { from, add, .. } => {
                current.set(Some(Gesture::Marquee { from, at, add }));
            }
        }
    }

    pub(super) fn release(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let client = (client.x, client.y);
        let at = self.to_canvas(client);
        let touch = event.pointer_type() == "touch";
        if touch {
            let mut touches = self.touches;
            touches.write().retain(|(id, _)| *id != event.pointer_id());
        }
        let mut current = self.gesture;
        let Some(gesture) = current.peek().clone() else {
            return;
        };
        // One finger lifted from a pinch: the other goes on moving the
        // view, from where it is now.
        if matches!(gesture, Gesture::Pinch { .. }) {
            let left = self.touches.peek().first().map(|(_, at)| *at);
            current.set(left.map(|from| Gesture::Pan { from, view: *self.view.peek(), click: Click::Nothing }));
            return;
        }
        current.set(None);
        self.clear_guides();
        let modifiers = event.modifiers();
        match gesture {
            Gesture::Pan { from, click, .. } => {
                // A finger wobbles more than a mouse: a tap that moves a
                // little is still a tap.
                let slack = if touch { TAP_SLACK } else { 3.0 };
                let still = (client.0 - from.0).abs() < slack && (client.1 - from.1).abs() < slack;
                match click {
                    Click::Clear if still => self.select(Vec::new()),
                    Click::Select(id) if still => {
                        let picked = self.picking(id);
                        self.select(picked);
                    }
                    _ => {}
                }
            }
            Gesture::Pinch { .. } => {}
            Gesture::Move { moved, pressed, before, .. } => {
                if moved {
                    self.remember(before);
                } else if !(modifiers.shift() || modifiers.ctrl() || modifiers.meta()) {
                    let picked = self.picking(pressed);
                    self.select(picked);
                }
            }
            Gesture::Waypoint { edge, index, before } => {
                // Dragged back into line: no bend there after all.
                let straightened = {
                    let doc = self.doc.peek();
                    let zoom = self.view.peek().zoom;
                    doc.edge(edge).is_some_and(|e| {
                        let route = doc.route(e);
                        let i = index + 1;
                        i + 1 < route.len() && distance_to_route(&[route[i - 1], route[i + 1]], route[i]) * zoom < 4.0
                    })
                };
                let mut doc_now = self.doc;
                if straightened && let Some(e) = doc_now.write().edge_mut(edge) {
                    e.points.remove(index);
                }
                self.remember(before);
            }
            Gesture::Resize { before, .. }
            | Gesture::Reconnect { before, .. }
            | Gesture::Bend { before, .. }
            | Gesture::Rotate { before, .. } => self.remember(before),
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
                let mut picked: Vec<Uuid> = if add { self.selected.peek().clone() } else { Vec::new() };
                let found = self.doc.peek().within(from, at);
                for id in found {
                    for id in self.picking(id) {
                        if !picked.contains(&id) {
                            picked.push(id);
                        }
                    }
                }
                self.select(picked);
            }
        }
    }

    /// A double-click on a bend takes it out.
    pub(super) fn drop_waypoint(self, edge: Uuid, index: usize) {
        self.change(|doc| {
            if let Some(e) = doc.edge_mut(edge)
                && index < e.points.len()
            {
                e.points.remove(index);
            }
        });
    }

    /// Ends drawing an arrow from `from` at `at`: to the shape there (fixed
    /// to a side if it's let go on its middle), or, from a blue arrow, to a
    /// new shape like the first (beside it on a click, where it's let go on
    /// a drag), or to a loose end.
    fn connect(self, from: End, side: Option<Side>, at: Pt, moved: bool) {
        let doc = self.doc.peek().clone();
        let zoom = self.view.peek().zoom;
        let source = from.shape.and_then(|id| doc.shape(id)).cloned();
        let mut target = end_at(&doc, at, zoom, from.shape);
        // From a blue arrow, a click adds a shape, and a container it's let
        // go over gets a new shape in it rather than the arrow.
        let quick = side.is_some();
        if quick
            && (!moved || target.shape.and_then(|id| doc.shape(id)).is_some_and(|s| s.kind == ShapeKind::Container))
        {
            target = End::at(snap(at.0), snap(at.1));
        }
        if target.shape.is_some() {
            let edge = Edge::new(from, target);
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
                    let (_, (ux, uy)) = quick_arrow(&source, side, 0.0);
                    let (sx, sy) = source.center();
                    (sx + ux * (source.w + QUICK_GAP), sy + uy * (source.h + QUICK_GAP))
                };
                // Not another container, nor another of the same picture.
                let kind = match source.kind {
                    ShapeKind::Container | ShapeKind::Image => ShapeKind::Rounded,
                    kind => kind,
                };
                let (w, h) = if kind == source.kind { (source.w, source.h) } else { kind.default_size() };
                let mut shape = Shape {
                    text: String::new(),
                    locked: false,
                    link: None,
                    group: None,
                    rotation: 0.0,
                    src: if kind == source.kind { source.src.clone() } else { None },
                    ..source.clone()
                };
                (shape.id, shape.kind, shape.x, shape.y, shape.w, shape.h) =
                    (Uuid::new_v4(), kind, snap(cx - w / 2.0), snap(cy - h / 2.0), w, h);
                let edge = Edge::new(from, End::on(&shape));
                let id = shape.id;
                self.change(|doc| {
                    doc.shapes.push(shape);
                    doc.edges.push(edge);
                });
                self.select(vec![id]);
            }
            _ if moved => {
                let edge = Edge { routing: Routing::Straight, ..Edge::new(from, target) };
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
                Hit::Arrow(..) | Hit::EdgeEnd(..) | Hit::Midpoint(..) => "crosshair",
                Hit::Bend(_) | Hit::Rotate(_) => "grab",
                Hit::Waypoint(..) => "move",
                Hit::Shape(id) if self.doc.peek().shape(id).is_some_and(|s| s.locked) => "default",
                Hit::Shape(_) | Hit::Edge(_) => "move",
                Hit::Nothing => "default",
            }
        };
        let mut current = self.cursor;
        if *current.peek() != cursor {
            current.set(cursor);
        }
    }
}

/// A shape's box after dragging `handle` from `from` to `at`: worked out
/// as if it weren't turned, lining its moving edges up with `others`
/// (within `reach`; none at all for `0`) or the grid when it's upright,
/// and keeping the side or corner across from the handle where it was.
/// With the guides to show.
fn resized(
    rect: Rect,
    rotation: f64,
    handle: Handle,
    from: Pt,
    at: Pt,
    others: &[Rect],
    reach: f64,
) -> (Rect, Vec<Guide>) {
    let (x0, y0, w0, h0) = rect;
    let center = (x0 + w0 / 2.0, y0 + h0 / 2.0);
    let p = turn(at, center, -rotation);
    let start = turn(from, center, -rotation);
    let (fx, fy) = handle.at();
    let (dx, dy) = (p.0 - start.0, p.1 - start.1);
    let min = 10.0;
    let upright = rotation == 0.0;
    let mut lined: Vec<(bool, f64)> = Vec::new();
    // An edge's new place: lined up with another shape's, or on the grid.
    let mut place = |value: f64, vertical: bool| -> f64 {
        if reach == 0.0 || !upright {
            return value;
        }
        match guides::snap_line(value, others, vertical, reach) {
            Some(d) => {
                lined.push((vertical, value + d));
                value + d
            }
            None => snap(value),
        }
    };
    let (mut x, mut y, mut w, mut h) = (x0, y0, w0, h0);
    if fx == 0.0 {
        x = place(x0 + dx, true).min(x0 + w0 - min);
        w = x0 + w0 - x;
    } else if fx == 1.0 {
        w = (place(x0 + w0 + dx, true) - x0).max(min);
    }
    if fy == 0.0 {
        y = place(y0 + dy, false).min(y0 + h0 - min);
        h = y0 + h0 - y;
    } else if fy == 1.0 {
        h = (place(y0 + h0 + dy, false) - y0).max(min);
    }
    // A turned shape turns about its own middle, which moved.
    if !upright {
        let opposite = (x0 + w0 * (1.0 - fx), y0 + h0 * (1.0 - fy));
        let was = turn(opposite, center, rotation);
        let now = turn(opposite, (x + w / 2.0, y + h / 2.0), rotation);
        x += was.0 - now.0;
        y += was.1 - now.1;
    }
    let placed = (x, y, w, h);
    let across = lined.iter().any(|(vertical, _)| *vertical);
    let down = lined.iter().any(|(vertical, _)| !*vertical);
    let shown = guides::guides_for(placed, others, across, down)
        .into_iter()
        .filter(|g| lined.iter().any(|(vertical, at)| *vertical == g.vertical && (at - g.at).abs() < 0.5))
        .collect();
    (placed, shown)
}

/// The sides whose blue arrows `shape` shows: not one that would sit on
/// another shape, where a press should take that shape instead.
pub(super) fn quick_sides(doc: &DiagramDoc, shape: &Shape, zoom: f64) -> Vec<Side> {
    Side::ALL
        .into_iter()
        .filter(|side| {
            let (at, _) = quick_arrow(shape, *side, ARROW_GAP / zoom);
            // A container it's in doesn't count.
            doc.shape_at(at).is_none_or(|other| other.id == shape.id || other.kind == ShapeKind::Container)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn arrows_dropped_on_a_sides_middle_are_fixed_there() {
        let shape = Shape::new(ShapeKind::Rect, 0.0, 0.0, 100.0, 60.0);
        let doc = DiagramDoc { shapes: vec![shape.clone()], edges: Vec::new() };
        assert_eq!(end_at(&doc, (52.0, 3.0), 1.0, None).anchor, Some(Side::Top));
        assert_eq!(end_at(&doc, (50.0, 30.0), 1.0, None), End::on(&shape));
        assert_eq!(end_at(&doc, (300.0, 300.0), 1.0, None).shape, None);
        // Not onto the shape it starts from.
        assert_eq!(end_at(&doc, (50.0, 30.0), 1.0, Some(shape.id)).shape, None);
    }

    #[test]
    fn handles_turn_with_their_shape() {
        let shape = Shape { rotation: 90.0, ..Shape::new(ShapeKind::Rect, 0.0, 0.0, 100.0, 60.0) };
        // The top middle, turned a quarter about (50, 30): on the right.
        let (x, y) = handle_at(&shape, Handle::N);
        assert!((x - 80.0).abs() < 1e-9 && (y - 30.0).abs() < 1e-9);
    }

    #[test]
    fn resizing_lines_up_and_keeps_the_far_side() {
        let others = [(0.0, 200.0, 133.0, 40.0)];
        // Dragging the right edge from 100 to 131: snaps to 133.
        let (rect, shown) =
            resized((0.0, 0.0, 100.0, 50.0), 0.0, Handle::E, (100.0, 25.0), (131.0, 25.0), &others, 6.0);
        assert_eq!(rect, (0.0, 0.0, 133.0, 50.0));
        assert_eq!(shown.len(), 1);
        // Turned a quarter, dragging what's now its bottom (its right side)
        // down keeps its left side (now its top) where it was.
        let (rect, _) = resized((0.0, 0.0, 100.0, 50.0), 90.0, Handle::E, (50.0, 75.0), (50.0, 95.0), &[], 6.0);
        let shape = Shape { rotation: 90.0, ..Shape::new(ShapeKind::Rect, rect.0, rect.1, rect.2, rect.3) };
        let top = shape.anchor_point(Side::Left);
        assert!((rect.2 - 120.0).abs() < 1e-9, "{rect:?}");
        assert!((top.0 - 50.0).abs() < 1e-9 && (top.1 - -25.0).abs() < 1e-9, "{top:?}");
    }

    #[test]
    fn turning_follows_the_handle() {
        let shape = Shape::new(ShapeKind::Rect, 0.0, 0.0, 100.0, 60.0);
        // Where the handle is now: no turn.
        assert!(rotation_toward(&shape, rotate_handle(&shape, 1.0), 1.0).abs() < 1e-9);
        // Where it'd be turned a quarter.
        let turned = Shape { rotation: 90.0, ..shape.clone() };
        assert!((rotation_toward(&shape, rotate_handle(&turned, 1.0), 1.0) - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_container_doesnt_hide_the_blue_arrows_of_whats_in_it() {
        let lane = Shape::new(ShapeKind::Container, 0.0, 0.0, 400.0, 300.0);
        let inside = Shape::new(ShapeKind::Rect, 100.0, 100.0, 100.0, 60.0);
        let doc = DiagramDoc { shapes: vec![lane, inside.clone()], edges: Vec::new() };
        assert_eq!(quick_sides(&doc, &inside, 1.0), Side::ALL.to_vec());
    }
}
