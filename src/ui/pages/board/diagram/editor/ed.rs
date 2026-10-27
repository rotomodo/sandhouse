//! Changing the drawing, so Undo can take it back: selecting, deleting,
//! copying and pasting, adding shapes, writing in them, restyling.

use std::collections::HashSet;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{Ed, GRID, Pt, focus_canvas, snap};
use crate::models::diagram::{DiagramDoc, Edge, MAX_TEXT, Shape, ShapeKind};

/// How many steps Undo goes back.
const UNDO_DEPTH: usize = 100;

impl Ed {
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
            selected.set(kept);
        }
    }

    pub(super) fn select(self, ids: Vec<Uuid>) {
        let mut selected = self.selected;
        if *selected.peek() != ids {
            selected.set(ids);
        }
    }

    pub(super) fn selected_shapes(self) -> Vec<Uuid> {
        let doc = self.doc.peek();
        self.selected.peek().iter().copied().filter(|id| doc.shape(*id).is_some()).collect()
    }

    pub(super) fn delete_selected(self) {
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
            doc.shapes.extend(shapes);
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

    /// Adds a shape centred on `at` (or the middle of the screen, nudged
    /// clear of any shape already there), selects it, and returns it.
    pub(super) fn insert(self, kind: ShapeKind, at: Option<Pt>) -> Option<Uuid> {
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
    pub(super) fn edit_text(self, id: Uuid) {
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
    pub(super) fn reorder(self, to_front: bool) {
        let ids: HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        self.change(|doc| doc.restack(&ids, to_front));
    }
}
