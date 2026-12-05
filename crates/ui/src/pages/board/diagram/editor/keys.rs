//! The keyboard shortcuts, with the canvas focused. `SHORTCUTS` lists
//! them for the help sheet (`?`), so a new one goes in both places.

use dioxus::prelude::*;

use super::{Ed, GRID, Overlay, Tool, ed::Line};
use models::diagram::ShapeKind;

/// What the help sheet shows: the keys, and what they do. "Ctrl" is Cmd
/// on a Mac.
pub(super) const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Moving around",
        &[
            ("Drag an empty spot", "Move around"),
            ("Scroll", "Move around"),
            ("Ctrl + scroll, or pinch", "Zoom"),
            ("Space + drag", "Move around, even over shapes"),
            ("Shift + 1", "Fit the whole diagram"),
            ("Shift + 2", "Fit what's selected"),
            ("Ctrl + 0", "Back to 100%"),
            ("Ctrl + plus / minus", "Zoom in / out"),
        ],
    ),
    (
        "Selecting",
        &[
            ("Shift + drag", "Select an area"),
            ("Shift + click", "Add or take out"),
            ("Ctrl + A", "Select everything"),
            ("Esc", "Select nothing"),
        ],
    ),
    (
        "Drawing",
        &[
            ("V", "Select tool"),
            ("L or A", "Arrow tool"),
            ("R, O, D, N, T, C", "Rectangle, ellipse, decision, note, text, container"),
            ("Double-click", "Write in a shape, or add a box"),
            ("Enter or F2", "Write in what's selected"),
            ("Esc or Ctrl + Enter", "Finish writing"),
            ("Alt + drag", "Don't snap to the grid or other shapes"),
        ],
    ),
    (
        "Changing",
        &[
            ("Ctrl + Z / Ctrl + Shift + Z", "Undo / redo"),
            ("Ctrl + C, X, V", "Copy, cut, paste"),
            ("Ctrl + D", "Duplicate"),
            ("Delete", "Delete"),
            ("Arrow keys", "Nudge (Shift: by 10)"),
            ("Ctrl + G / Ctrl + Shift + G", "Group / ungroup"),
            ("Ctrl + Shift + L", "Lock or unlock"),
            ("Ctrl + ] / Ctrl + [", "Bring to front / send to back"),
            ("?", "These shortcuts"),
        ],
    ),
];

impl Ed {
    pub(super) fn key(self, event: KeyboardEvent) {
        if self.editing.peek().is_some() {
            return;
        }
        let modifiers = event.modifiers();
        let command = modifiers.ctrl() || modifiers.meta();
        let key = event.key();
        // Shift+1 and Shift+2, as in other drawing apps: the whole drawing
        // or what's selected on screen. By where the key is, as Shift turns
        // 1 into something else.
        if modifiers.shift() && !command && matches!(event.code(), Code::Digit1 | Code::Digit2) {
            event.prevent_default();
            if event.code() == Code::Digit1 {
                self.fit();
            } else {
                self.fit_selection();
            }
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
            (true, Some("a"), _) => self.select_all(),
            (true, Some("d"), _) => self.duplicate(),
            (true, Some("c"), _) => self.copy(),
            (true, Some("x"), _) => {
                self.copy();
                self.delete_selected();
            }
            (true, Some("v"), _) => self.paste(),
            (true, Some("g"), _) if modifiers.shift() => self.ungroup(),
            (true, Some("g"), _) => self.group(),
            (true, Some("l"), _) if modifiers.shift() => self.toggle_lock(),
            (true, Some("]"), _) => self.reorder(true),
            (true, Some("["), _) => self.reorder(false),
            (true, Some("=" | "+"), _) => self.zoom_step(1.25),
            (true, Some("-"), _) => self.zoom_step(0.8),
            (true, Some("0"), _) => self.zoom_at(1.0, self.view_center()),
            (false, Some("?"), _) => self.open(Some(Overlay::Help)),
            (false, Some(" "), _) => {
                let mut held = self.space_held;
                held.set(true);
                let mut cursor = self.cursor;
                cursor.set("grab");
            }
            (false, _, Key::Named(NamedKey::Delete) | Key::Named(NamedKey::Backspace)) => self.delete_selected(),
            (false, _, Key::Named(NamedKey::Escape)) => {
                if self.overlay.peek().is_some() {
                    self.open(None);
                } else {
                    self.select(Vec::new());
                    let mut tool = self.tool;
                    tool.set(Tool::Select);
                }
            }
            (false, _, Key::Named(NamedKey::Enter) | Key::Named(NamedKey::F2)) => {
                if let [only] = self.selected.peek().as_slice() {
                    self.edit_text(*only);
                }
            }
            (false, _, Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::ArrowDown)) => {
                let step = if modifiers.shift() { GRID } else { 1.0 };
                let (dx, dy) = match key {
                    Key::Named(NamedKey::ArrowLeft) => (-step, 0.0),
                    Key::Named(NamedKey::ArrowRight) => (step, 0.0),
                    Key::Named(NamedKey::ArrowUp) => (0.0, -step),
                    _ => (0.0, step),
                };
                let ids = self.movable();
                if ids.is_empty() {
                    handled = false;
                } else {
                    self.change(|doc| {
                        let mut moving = ids.clone();
                        for id in &ids {
                            moving.extend(doc.contained(*id));
                        }
                        moving.sort();
                        moving.dedup();
                        for id in &moving {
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
            (false, Some(c), _) => {
                match ShapeKind::ALL.into_iter().find(|kind| kind.key().map(String::from).as_deref() == Some(c)) {
                    Some(kind) => {
                        let at = *self.pointer.peek();
                        let on_screen = at.is_some_and(|p| self.on_screen(p));
                        self.insert(kind, if on_screen { at } else { None });
                    }
                    None => handled = false,
                }
            }
            _ => handled = false,
        }
        if handled {
            event.prevent_default();
        }
    }
}

/// The ways to line shapes up, for the panel and the menu: what, its
/// name, and a small drawing of it.
pub(super) const LINES: [(Line, &str); 6] = [
    (Line::Left, "Align left edges"),
    (Line::Center, "Align centres"),
    (Line::Right, "Align right edges"),
    (Line::Top, "Align tops"),
    (Line::Middle, "Align middles"),
    (Line::Bottom, "Align bottoms"),
];
