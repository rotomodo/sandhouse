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
//!
//! Its parts, all working on one `Ed` (here, with what's on screen):
//!
//! - `save.rs`: `DiagramEditor`, the page's editor, saving as it goes.
//! - `view.rs`: `DiagramCanvas`, the canvas and its bars.
//! - `panels.rs`: the toolbar, style panel and zoom bar.
//! - `minimap.rs`: the whole drawing small, to move around by; and what
//!   tells when nothing drawn is on screen (`Back to content`, `view.rs`).
//! - `ed.rs`: changing the drawing: undo, selecting, copying, writing in.
//! - `gesture.rs`: what a press lands on, and dragging.
//! - `keys.rs`: the keyboard shortcuts.

use dioxus::prelude::*;
use uuid::Uuid;

use models::diagram::{DiagramDoc, ShapeKind};

mod ed;
mod gesture;
mod keys;
mod minimap;
mod panels;
mod save;
mod view;

use gesture::Gesture;
pub use save::DiagramEditor;
pub use view::DiagramCanvas;

const GRID: f64 = 10.0;
const MIN_ZOOM: f64 = 0.1;
const MAX_ZOOM: f64 = 4.0;
/// How far a shape's blue arrows sit outside it, in screen pixels.
const ARROW_GAP: f64 = 22.0;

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

/// Where things are on screen.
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

    /// The middle of what's on screen.
    fn view_center(self) -> Pt {
        let (_, _, width, height) = *self.frame.peek();
        let view = *self.view.peek();
        (view.x + width / 2.0 / view.zoom, view.y + height / 2.0 / view.zoom)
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

    fn on_screen(self, at: Pt) -> bool {
        let (_, _, width, height) = *self.frame.peek();
        let view = *self.view.peek();
        let (sx, sy) = ((at.0 - view.x) * view.zoom, (at.1 - view.y) * view.zoom);
        sx >= 0.0 && sy >= 0.0 && sx <= width && sy <= height
    }
}

/// To the nearest grid line.
fn snap(v: f64) -> f64 {
    (v / GRID).round() * GRID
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_rounds_to_the_grid() {
        assert_eq!(snap(14.0), 10.0);
        assert_eq!(snap(15.0), 20.0);
        assert_eq!(snap(-14.0), -10.0);
    }
}
