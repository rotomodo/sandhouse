//! Pressing and dragging on the canvas: what a press lands on (`Ed::hit`),
//! what the drag that follows does (`Gesture`), and how it ends.
//!
//! Dragging an empty spot moves the screen, as in Miro and on a map, and
//! as one finger does on a touch screen; with Shift, Ctrl or Cmd held it
//! draws a box to select what's inside instead.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{ARROW_GAP, Ed, Pt, Tool, View, capture, snap};
use models::diagram::{DiagramDoc, Edge, End, Routing, Shape, distance_to_route};

/// The gap between a shape and the one its blue arrow adds.
const QUICK_GAP: f64 = 60.0;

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

/// A side of a shape, for its blue arrows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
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
    pub(super) fn arrow_at(self, shape: &Shape, gap: f64) -> Pt {
        let (cx, cy) = shape.center();
        match self {
            Side::Top => (cx, shape.y - gap),
            Side::Right => (shape.x + shape.w + gap, cy),
            Side::Bottom => (cx, shape.y + shape.h + gap),
            Side::Left => (shape.x - gap, cy),
        }
    }

    /// The arrow's triangle, pointing out from the shape.
    pub(super) fn triangle(self, at: Pt, size: f64) -> String {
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
pub(super) enum Hit {
    /// A selected shape's blue arrow.
    Arrow(Uuid, Side),
    /// A selected shape's resize handle.
    Resize(Uuid, Handle),
    /// One end of a selected arrow: its start if `true`.
    EdgeEnd(Uuid, bool),
    /// The handle in the middle of a selected arrow that bends it.
    Bend(Uuid),
    Edge(Uuid),
    Shape(Uuid),
    Nothing,
}

/// What a drag is doing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Gesture {
    Pan {
        from: Pt,
        view: View,
        /// Started on an empty spot: if it turns out to be a click, it
        /// clears the selection.
        clear: bool,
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
    Bend {
        edge: Uuid,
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
                if doc.bend_point(edge).is_some_and(|p| near(p, 7.0)) {
                    return Hit::Bend(edge.id);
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

    pub(super) fn press(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = self.to_canvas((client.x, client.y));
        let modifiers = event.modifiers();
        let shift = modifiers.shift();
        // Shift, Ctrl or Cmd: add to the selection, or draw a box.
        let picking = shift || modifiers.ctrl() || modifiers.meta();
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
            gesture.set(Some(Gesture::Pan { from: (client.x, client.y), view: *self.view.peek(), clear: false }));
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
            Hit::Bend(edge) => {
                let before = self.doc.peek().clone();
                gesture.set(Some(Gesture::Bend { edge, before }));
            }
            Hit::Shape(id) | Hit::Edge(id) => {
                let mut selected = self.selected.peek().clone();
                if picking {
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
                let shapes: Vec<(Uuid, Pt)> = doc
                    .shapes
                    .iter()
                    .filter(|shape| selected.contains(&shape.id))
                    .map(|shape| (shape.id, (shape.x, shape.y)))
                    .collect();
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
            // Shift adds what the box takes in to the selection; Ctrl or
            // Cmd starts afresh.
            Hit::Nothing if picking => {
                if !shift {
                    self.select(Vec::new());
                }
                gesture.set(Some(Gesture::Marquee { from: at, at, add: shift }));
            }
            Hit::Nothing => {
                gesture.set(Some(Gesture::Pan { from: (client.x, client.y), view: *self.view.peek(), clear: true }));
            }
        }
    }

    pub(super) fn drag(self, event: PointerEvent) {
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
            Gesture::Pan { from, view, .. } => {
                let mut v = self.view;
                v.set(View {
                    x: view.x - (client.x - from.0) / view.zoom,
                    y: view.y - (client.y - from.1) / view.zoom,
                    ..view
                });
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
            Gesture::Bend { edge, .. } => {
                let bend = {
                    let doc = self.doc.peek();
                    doc.edge(edge).map(|e| doc.bend_toward(e, at))
                };
                if let Some(bend) = bend {
                    // Whole pixels, and none at all near the middle, so
                    // it's easy to put back straight.
                    let bend = if bend.abs() * self.view.peek().zoom < 4.0 { 0.0 } else { bend.round() };
                    if let Some(edge) = doc.write().edge_mut(edge) {
                        edge.bend = bend;
                    }
                }
            }
            Gesture::Marquee { from, add, .. } => {
                current.set(Some(Gesture::Marquee { from, at, add }));
            }
        }
    }

    pub(super) fn release(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = self.to_canvas((client.x, client.y));
        let mut current = self.gesture;
        let Some(gesture) = current.peek().clone() else {
            return;
        };
        current.set(None);
        match gesture {
            Gesture::Pan { from, clear, .. } => {
                let still = (client.x - from.0).abs() < 3.0 && (client.y - from.1).abs() < 3.0;
                if clear && still {
                    self.select(Vec::new());
                }
            }
            Gesture::Move { moved, pressed, before, .. } => {
                let modifiers = event.modifiers();
                if moved {
                    self.remember(before);
                } else if !(modifiers.shift() || modifiers.ctrl() || modifiers.meta()) {
                    self.select(vec![pressed]);
                }
            }
            Gesture::Resize { before, .. } | Gesture::Reconnect { before, .. } | Gesture::Bend { before, .. } => {
                self.remember(before)
            }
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
                for id in self.doc.peek().within(from, at) {
                    if !picked.contains(&id) {
                        picked.push(id);
                    }
                }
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
                Hit::Bend(_) => "grab",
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

/// The sides whose blue arrows `shape` shows: not one that would sit on
/// another shape, where a press should take that shape instead.
pub(super) fn quick_sides(doc: &DiagramDoc, shape: &Shape, zoom: f64) -> Vec<Side> {
    Side::ALL
        .into_iter()
        .filter(|side| {
            let at = side.arrow_at(shape, ARROW_GAP / zoom);
            doc.shape_at(at).is_none_or(|other| other.id == shape.id)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::diagram::ShapeKind;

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
}
