//! Changing the drawing, so Undo can take it back: selecting, deleting,
//! copying and pasting, adding shapes, writing in them, restyling, lining
//! them up, grouping, locking, and bringing drawings in.

use std::collections::HashSet;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{Ed, GRID, Pt, focus_canvas, snap};
use crate::{pages::board::diagram::icons, stored};
use models::diagram::{DiagramDoc, Edge, End, Flow, Head, LineWidth, MAX_TEXT, Routing, Shape, ShapeKind, arrange};

/// How many steps Undo goes back.
const UNDO_DEPTH: usize = 100;

/// Lining shapes up, by their edges or middles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Line {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// Where this device keeps the last arrow style.
const ARROW_STYLE_KEY: &str = "sandhouse.diagram-arrow";
/// Where this device keeps the page of icons last turned to.
const ICON_GROUP_KEY: &str = "sandhouse.diagram-icons";

/// How an arrow looks, apart from its color and label: the last one
/// restyled sets it for the arrows drawn after, kept on this device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ArrowStyle {
    start_head: Head,
    end_head: Head,
    routing: Routing,
    width: LineWidth,
    dashed: bool,
}

impl ArrowStyle {
    fn of(edge: &Edge) -> ArrowStyle {
        ArrowStyle {
            start_head: edge.start_head,
            end_head: edge.end_head,
            routing: edge.routing,
            width: edge.width,
            dashed: edge.dashed,
        }
    }

    fn apply(self, edge: &mut Edge) {
        (edge.start_head, edge.end_head, edge.routing, edge.width, edge.dashed) =
            (self.start_head, self.end_head, self.routing, self.width, self.dashed);
    }

    /// As kept: `start end routing width dashed`, slugs and `0` or `1`.
    fn to_text(self) -> String {
        let dashed = if self.dashed { "1" } else { "0" };
        format!(
            "{} {} {} {} {dashed}",
            self.start_head.slug(),
            self.end_head.slug(),
            self.routing.slug(),
            self.width.slug()
        )
    }

    fn parse(text: &str) -> Option<ArrowStyle> {
        let mut parts = text.split(' ');
        let style = ArrowStyle {
            start_head: Head::from_slug(parts.next()?)?,
            end_head: Head::from_slug(parts.next()?)?,
            routing: Routing::from_slug(parts.next()?)?,
            width: LineWidth::from_slug(parts.next()?)?,
            dashed: parts.next()? == "1",
        };
        parts.next().is_none().then_some(style)
    }
}

impl Ed {
    /// Picks up the arrow style kept from a visit before.
    pub(super) fn load_arrow_style(self) {
        let mut style = self.arrow_style;
        spawn(async move {
            if let Some(kept) = stored::load(ARROW_STYLE_KEY).await.as_deref().and_then(ArrowStyle::parse) {
                style.set(Some(kept));
            }
        });
    }

    /// Opens the shapes flyout's icons on the page last turned to here.
    pub(super) fn load_icon_group(self) {
        let mut group = self.icon_group;
        spawn(async move {
            let kept = stored::load(ICON_GROUP_KEY).await;
            group.set(icons::group_at(kept.as_deref()));
        });
    }

    /// Turns the flyout's icons a page on (`1`) or back (`-1`), round to
    /// the other end, and keeps it for next time.
    pub(super) fn turn_icons(self, by: isize) {
        let count = icons::GROUPS.len() as isize;
        let mut group = self.icon_group;
        let at = (*group.peek() as isize + by).rem_euclid(count) as usize;
        group.set(at);
        stored::save(ICON_GROUP_KEY, Some(icons::GROUPS[at].key));
    }

    /// A new arrow from `from` to `to`, styled like the last one restyled;
    /// `loose`, with no style kept, straight (it has no shape to go round).
    pub(super) fn new_edge(self, from: End, to: End, loose: bool) -> Edge {
        let mut edge = Edge::new(from, to);
        match *self.arrow_style.peek() {
            Some(style) => style.apply(&mut edge),
            None if loose => edge.routing = Routing::Straight,
            None => {}
        }
        edge
    }

    /// Makes a change that Undo can take back.
    pub(super) fn change(self, apply: impl FnOnce(&mut DiagramDoc)) {
        if !self.can_edit {
            return;
        }
        let before = self.doc.peek().clone();
        let mut doc = self.doc;
        apply(&mut doc.write());
        self.remember(before);
    }

    /// Puts `before` on the undo stack, if the drawing has changed since.
    pub(super) fn remember(self, before: DiagramDoc) {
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

    pub(super) fn undo(self) {
        let (mut undo, mut redo, mut doc) = (self.undo, self.redo, self.doc);
        let Some(previous) = undo.write().pop() else {
            return;
        };
        redo.write().push(doc.peek().clone());
        doc.set(previous);
        self.forget_missing();
    }

    pub(super) fn redo(self) {
        let (mut undo, mut redo, mut doc) = (self.undo, self.redo, self.doc);
        let Some(next) = redo.write().pop() else {
            return;
        };
        undo.write().push(doc.peek().clone());
        doc.set(next);
        self.forget_missing();
    }

    /// Drops what's selected, or being written in, but no longer there.
    pub(super) fn forget_missing(self) {
        let doc = self.doc.peek();
        let there = |id: Uuid| doc.shape(id).is_some() || doc.edge(id).is_some();
        let mut editing = self.editing;
        if editing.peek().is_some_and(|id| !there(id)) {
            editing.set(None);
        }
        let mut selected = self.selected;
        let kept: Vec<Uuid> = selected.peek().iter().copied().filter(|id| there(*id)).collect();
        if kept != *selected.peek() {
            if kept.is_empty() {
                let mut styling = self.styling;
                styling.set(false);
            }
            selected.set(kept);
        }
    }

    pub(super) fn select(self, ids: Vec<Uuid>) {
        let mut selected = self.selected;
        if ids.is_empty() && *self.styling.peek() {
            let mut styling = self.styling;
            styling.set(false);
        }
        if *selected.peek() != ids {
            selected.set(ids);
        }
        if matches!(*self.overlay.peek(), Some(super::Overlay::Link)) {
            self.open(None);
        }
    }

    pub(super) fn select_all(self) {
        let doc = self.doc.peek();
        let all: Vec<Uuid> =
            doc.shapes.iter().filter(|s| !s.locked).map(|s| s.id).chain(doc.edges.iter().map(|e| e.id)).collect();
        drop(doc);
        self.select(all);
    }

    pub(super) fn selected_shapes(self) -> Vec<Uuid> {
        let doc = self.doc.peek();
        self.selected.peek().iter().copied().filter(|id| doc.shape(*id).is_some()).collect()
    }

    /// The selected shapes that can be moved: not locked.
    pub(super) fn movable(self) -> Vec<Uuid> {
        let doc = self.doc.peek();
        self.selected.peek().iter().copied().filter(|id| doc.shape(*id).is_some_and(|s| !s.locked)).collect()
    }

    /// Deletes what's selected, but not locked shapes.
    pub(super) fn delete_selected(self) {
        let doc = self.doc.peek();
        let ids: HashSet<Uuid> =
            self.selected.peek().iter().copied().filter(|id| doc.shape(*id).is_none_or(|s| !s.locked)).collect();
        drop(doc);
        if ids.is_empty() {
            return;
        }
        self.change(|doc| doc.remove(&ids));
        self.select(Vec::new());
    }

    /// The selected shapes, with the arrows among them and the selected
    /// arrows, as a drawing of their own.
    fn selection_doc(self) -> DiagramDoc {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        self.doc.peek().part(&ids)
    }

    /// Adds a copy of `part`, with new ids, moved by `offset`, and selects
    /// it.
    fn add_copy(self, part: &DiagramDoc, offset: Pt) {
        if part.shapes.is_empty() && part.edges.is_empty() {
            return;
        }
        let DiagramDoc { shapes, edges } = part.copied(offset);
        let fresh: Vec<Uuid> = shapes.iter().map(|shape| shape.id).chain(edges.iter().map(|edge| edge.id)).collect();
        self.change(|doc| {
            // Containers go under everything, so what's in them shows.
            let (under, over): (Vec<Shape>, Vec<Shape>) =
                shapes.into_iter().partition(|s| s.kind == ShapeKind::Container);
            doc.shapes.splice(0..0, under);
            doc.shapes.extend(over);
            doc.edges.extend(edges);
        });
        self.select(fresh);
    }

    pub(super) fn duplicate(self) {
        let part = self.selection_doc();
        self.add_copy(&part, (GRID * 2.0, GRID * 2.0));
    }

    pub(super) fn copy(self) {
        let part = self.selection_doc();
        if !part.shapes.is_empty() || !part.edges.is_empty() {
            let mut clipboard = self.clipboard;
            clipboard.set(Some(part));
        }
    }

    pub(super) fn paste(self) {
        let Some(part) = self.clipboard.peek().clone() else {
            return;
        };
        self.add_copy(&part, (GRID * 2.0, GRID * 2.0));
        // Paste again, and the next lands further along.
        let mut clipboard = self.clipboard;
        clipboard.set(Some(self.selection_doc()));
    }

    /// Brings in a drawing made elsewhere (Mermaid, draw.io): beside
    /// what's there, or in the middle of the screen on an empty canvas,
    /// selected, and on screen.
    pub(super) fn bring_in(self, part: DiagramDoc) {
        let Some((x, y, _, h)) = part.bounds() else {
            return;
        };
        let to = match self.doc.peek().bounds() {
            Some((bx, by, bw, _)) => (snap(bx + bw + 80.0), snap(by)),
            None => {
                let (cx, cy) = self.view_center();
                (snap(cx - 100.0), snap(cy - h / 2.0))
            }
        };
        self.add_copy(&part, (to.0 - x, to.1 - y));
        self.fit_selection();
    }

    /// Adds a shape centred on `at` (or the middle of the screen, nudged
    /// clear of any shape already there), selects it, and returns it.
    pub(super) fn insert(self, kind: ShapeKind, at: Option<Pt>) -> Option<Uuid> {
        self.insert_shape(Shape::new(kind, 0.0, 0.0, 1.0, 1.0), at)
    }

    /// `insert`, for a shape set up already (an icon, a picture): its
    /// size is the kind's.
    pub(super) fn insert_shape(self, mut shape: Shape, at: Option<Pt>) -> Option<Uuid> {
        if !self.can_edit {
            return None;
        }
        let (w, h) = shape.kind.default_size();
        let (mut cx, mut cy) = at.unwrap_or_else(|| self.view_center());
        if at.is_none() {
            let doc = self.doc.peek();
            while doc
                .shapes
                .iter()
                .any(|shape| (shape.center().0 - cx).abs() < 1.0 && (shape.center().1 - cy).abs() < 1.0)
            {
                cx += GRID * 2.0;
                cy += GRID * 2.0;
            }
        }
        (shape.x, shape.y, shape.w, shape.h) = (snap(cx - w / 2.0), snap(cy - h / 2.0), w, h);
        let id = shape.id;
        self.change(|doc| {
            // A container goes under what's there, to hold it.
            if shape.kind == ShapeKind::Container {
                doc.shapes.insert(0, shape);
            } else {
                doc.shapes.push(shape);
            }
        });
        self.select(vec![id]);
        Some(id)
    }

    /// Starts writing in a shape or on an arrow.
    pub(super) fn edit_text(self, id: Uuid) {
        if !self.can_edit {
            return;
        }
        let doc = self.doc.peek();
        let text = match (doc.shape(id), doc.edge(id)) {
            (Some(shape), _) if shape.locked => return,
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
    pub(super) fn finish_text(self) {
        let Some(id) = *self.editing.peek() else {
            return;
        };
        let text = self.draft.peek().trim_end().to_owned();
        let text: String = text.chars().take(MAX_TEXT).collect();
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

    /// Applies a style change to every selected shape and arrow.
    pub(super) fn restyle(self, shapes: impl Fn(&mut Shape), edges: impl Fn(&mut Edge)) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        let mut restyled = None;
        self.change(|doc| {
            for shape in doc.shapes.iter_mut().filter(|shape| ids.contains(&shape.id)) {
                shapes(shape);
            }
            for edge in doc.edges.iter_mut().filter(|edge| ids.contains(&edge.id)) {
                let before = ArrowStyle::of(edge);
                edges(edge);
                let after = ArrowStyle::of(edge);
                if after != before && restyled.is_none() {
                    restyled = Some(after);
                }
            }
        });
        if let Some(style) = restyled.filter(|_| self.can_edit) {
            let mut kept = self.arrow_style;
            kept.set(Some(style));
            stored::save(ARROW_STYLE_KEY, Some(&style.to_text()));
        }
    }

    /// Moves the selected shapes to the top of the pile, or the bottom.
    pub(super) fn reorder(self, to_front: bool) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        self.change(|doc| doc.restack(&ids, to_front));
    }

    /// Lines the selected shapes up by `line`, with the box around them all.
    pub(super) fn align(self, line: Line) {
        let ids: HashSet<Uuid> = self.movable().into_iter().collect();
        if ids.len() < 2 {
            return;
        }
        self.change(|doc| {
            let boxes: Vec<_> = doc.shapes.iter().filter(|s| ids.contains(&s.id)).map(|s| s.aabb()).collect();
            let x0 = boxes.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
            let y0 = boxes.iter().map(|b| b.1).fold(f64::INFINITY, f64::min);
            let x1 = boxes.iter().map(|b| b.0 + b.2).fold(f64::NEG_INFINITY, f64::max);
            let y1 = boxes.iter().map(|b| b.1 + b.3).fold(f64::NEG_INFINITY, f64::max);
            for shape in doc.shapes.iter_mut().filter(|s| ids.contains(&s.id)) {
                let (bx, by, bw, bh) = shape.aabb();
                let (dx, dy) = match line {
                    Line::Left => (x0 - bx, 0.0),
                    Line::Center => ((x0 + x1) / 2.0 - (bx + bw / 2.0), 0.0),
                    Line::Right => (x1 - (bx + bw), 0.0),
                    Line::Top => (0.0, y0 - by),
                    Line::Middle => (0.0, (y0 + y1) / 2.0 - (by + bh / 2.0)),
                    Line::Bottom => (0.0, y1 - (by + bh)),
                };
                shape.x += dx;
                shape.y += dy;
            }
        });
    }

    /// Spaces the selected shapes evenly between the outermost two, across
    /// (`across`) or down.
    pub(super) fn distribute(self, across: bool) {
        let ids: HashSet<Uuid> = self.movable().into_iter().collect();
        if ids.len() < 3 {
            return;
        }
        self.change(|doc| {
            let mut boxes: Vec<(Uuid, f64, f64)> = doc
                .shapes
                .iter()
                .filter(|s| ids.contains(&s.id))
                .map(|s| {
                    let (x, y, w, h) = s.aabb();
                    if across { (s.id, x, w) } else { (s.id, y, h) }
                })
                .collect();
            boxes.sort_by(|a, b| a.1.total_cmp(&b.1));
            let start = boxes[0].1;
            let end = boxes.iter().map(|b| b.1 + b.2).fold(f64::NEG_INFINITY, f64::max);
            let used: f64 = boxes.iter().map(|b| b.2).sum();
            let gap = (end - start - used) / (boxes.len() - 1) as f64;
            let mut at = start;
            for (id, was, size) in boxes {
                if let Some(shape) = doc.shape_mut(id) {
                    if across {
                        shape.x += at - was;
                    } else {
                        shape.y += at - was;
                    }
                }
                at += size + gap;
            }
        });
    }

    /// Lays the selected shapes out by their arrows (all of them, with
    /// nothing selected).
    pub(super) fn tidy(self, flow: Flow) {
        let ids: HashSet<Uuid> = self.selected_shapes().into_iter().collect();
        self.change(|doc| arrange(doc, &ids, flow));
    }

    /// Groups the selected shapes, so they're picked and moved together.
    pub(super) fn group(self) {
        if self.selected_shapes().len() < 2 {
            return;
        }
        let group = Uuid::new_v4();
        self.restyle(|shape| shape.group = Some(group), |_| {});
    }

    pub(super) fn ungroup(self) {
        self.restyle(|shape| shape.group = None, |_| {});
    }

    /// Locks the selected shapes, or unlocks them if they all are.
    pub(super) fn toggle_lock(self) {
        let doc = self.doc.peek();
        let shapes: Vec<&Shape> = self.selected.peek().iter().filter_map(|id| doc.shape(*id)).collect();
        if shapes.is_empty() {
            return;
        }
        let lock = !shapes.iter().all(|s| s.locked);
        drop(shapes);
        drop(doc);
        self.restyle(|shape| shape.locked = lock, |_| {});
    }

    /// Turns the selected shapes a quarter clockwise.
    pub(super) fn rotate_quarter(self) {
        self.restyle(
            |shape| {
                if !shape.locked {
                    shape.rotation = (shape.rotation + 90.0).rem_euclid(360.0)
                }
            },
            |_| {},
        );
    }

    /// Whether the selection holds shapes in a group.
    pub(super) fn grouped(self) -> bool {
        let doc = self.doc.peek();
        self.selected.peek().iter().any(|id| doc.shape(*id).is_some_and(|s| s.group.is_some()))
    }

    /// Picks `id` as a press on it would: its whole group, and if it's a
    /// container being dragged, that's handled by the drag.
    pub(super) fn picking(self, id: Uuid) -> Vec<Uuid> {
        let doc = self.doc.peek();
        if doc.shape(id).is_some() { doc.group_of(id) } else { vec![id] }
    }
}

/// A flow for laying out, by name: for the menus.
pub(super) const FLOWS: [(Flow, &str); 2] =
    [(Flow::Down, "Tidy up, top to bottom"), (Flow::Right, "Tidy up, left to right")];
