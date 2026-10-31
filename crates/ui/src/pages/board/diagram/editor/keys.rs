//! The keyboard shortcuts, with the canvas focused.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{Ed, GRID, Tool};
use models::diagram::ShapeKind;

impl Ed {
    pub(super) fn key(self, event: KeyboardEvent) {
        if self.editing.peek().is_some() {
            return;
        }
        let modifiers = event.modifiers();
        let command = modifiers.ctrl() || modifiers.meta();
        let key = event.key();
        // Shift+1, as in other drawing apps: the whole drawing on screen.
        // By where the key is, as Shift turns 1 into something else.
        if modifiers.shift() && !command && event.code() == Code::Digit1 {
            event.prevent_default();
            self.fit();
            return;
        }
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
}
