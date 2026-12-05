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
//! Changes are kept on the device a moment after they're made, and go up
//! from there (`device_docs`); others' changes come in as the device store
//! gets them, merged in (`DiagramDoc::merge`). The gateway says where
//! everyone's pointer is.
//!
//! Its parts, all working on one `Ed` (here, with what's on screen):
//!
//! - `save.rs`: `DiagramEditor`, the page's editor, keeping the drawing on
//!   the device as it goes, and others' pointers.
//! - `view.rs`: `DiagramCanvas`, the canvas and its bars.
//! - `overlays.rs`: what's drawn over the canvas: the right-click menu, the
//!   shortcuts, a shape's link, others' pointers, bringing a drawing in.
//! - `panels.rs`: the toolbar, style panel and zoom bar.
//! - `minimap.rs`: the whole drawing small, to move around by; and what
//!   tells when nothing drawn is on screen (`Back to content`, `view.rs`).
//! - `ed.rs`: changing the drawing: undo, selecting, copying, writing in,
//!   lining up, grouping, locking.
//! - `gesture.rs`: what a press lands on, and dragging; `guides.rs`, what
//!   a moving shape lines up with.
//! - `keys.rs`: the keyboard shortcuts.

use std::collections::HashMap;

use dioxus::prelude::*;
use uuid::Uuid;

use crate::components::Person;
use models::{
    diagram::{DiagramDoc, ShapeKind},
    item::{ItemRef, LinkTarget},
};

mod ed;
mod gesture;
mod guides;
mod keys;
mod minimap;
mod overlays;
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
/// How far out from a shape's top right corner its turning handle sits,
/// across and up, in screen pixels: clear of the blue arrows.
const ROTATE_GAP: f64 = 16.0;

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

/// Someone else on the diagram: where their pointer is, and who.
#[derive(Clone, Debug, PartialEq)]
pub struct Presence {
    pub x: f64,
    pub y: f64,
    pub person: Person,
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
    /// Where the pointer last was, on the canvas.
    pub pointer: Signal<Option<(f64, f64)>>,
    /// Others drawing here, from `DiagramEditor`.
    pub others: Signal<Vec<Presence>>,
}

pub fn use_diagram_state(start: impl FnOnce() -> DiagramDoc) -> DiagramState {
    DiagramState {
        doc: use_signal(start),
        undo: use_signal(Vec::new),
        redo: use_signal(Vec::new),
        busy: use_signal(|| false),
        pointer: use_signal(|| None),
        others: use_signal(Vec::new),
    }
}

/// A diagram on a board, for what only a saved diagram can have: links to
/// look up, pictures to upload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub board: Uuid,
    pub diagram: Uuid,
}

impl Home {
    pub fn source(self) -> ItemRef {
        ItemRef::new(models::item::ItemKind::Diagram, self.diagram)
    }
}

/// What's open over the canvas, one at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Overlay {
    /// The right-click menu, at this point in the stage (pixels).
    Menu(Pt),
    /// The keyboard shortcuts.
    Help,
    /// More shapes, icons and pictures, from the toolbar.
    Shapes,
    /// Bringing in Mermaid or a draw.io file.
    Import,
    /// Choosing where the selected shape's link goes.
    Link,
}

/// The editor's state, shared by its parts.
#[derive(Clone, Copy, PartialEq)]
struct Ed {
    /// Tells this canvas's elements apart from any other's on the page.
    uid: Uuid,
    can_edit: bool,
    home: Option<Home>,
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
    /// Fingers on a touch screen, by pointer id, where they are on screen:
    /// two make a pinch.
    touches: Signal<Vec<(i32, Pt)>>,
    /// The lines a moving shape is lining up with (`guides.rs`).
    guides: Signal<Vec<guides::Guide>>,
    overlay: Signal<Option<Overlay>>,
    /// Where the shapes' links to things on the board go, looked up.
    links: Signal<HashMap<ItemRef, Option<LinkTarget>>>,
    others: Signal<Vec<Presence>>,
    /// What went wrong that the canvas should say (an import, an upload).
    notice: Signal<Option<String>>,
    /// On phones, whether the style panel is open over the selection's
    /// action bar (`panels::SelectionBar`); closed again with the selection.
    styling: Signal<bool>,
    /// How the last arrow restyled looked, for new ones (`ed::ArrowStyle`).
    arrow_style: Signal<Option<ed::ArrowStyle>>,
    /// The page of icons the shapes flyout shows (`icons::GROUPS`): the
    /// last one turned to, kept on this device.
    icon_group: Signal<usize>,
}

/// Where things are on screen.
impl Ed {
    fn to_canvas(self, client: Pt) -> Pt {
        let (left, top, _, _) = *self.frame.peek();
        let view = *self.view.peek();
        ((client.0 - left) / view.zoom + view.x, (client.1 - top) / view.zoom + view.y)
    }

    /// A canvas point, in pixels from the stage's top left.
    fn to_stage(self, at: Pt) -> Pt {
        let view = *self.view.peek();
        ((at.0 - view.x) * view.zoom, (at.1 - view.y) * view.zoom)
    }

    /// Rereads where the canvas is on screen, in case the page moved. When
    /// it's changed size (a phone turned, a window resized), what was in
    /// the middle stays there, rather than everything hanging from the top
    /// left corner.
    fn measure(self) {
        let Some(canvas) = self.canvas.peek().clone() else {
            return;
        };
        let mut frame = self.frame;
        let mut view = self.view;
        spawn(async move {
            if let Ok(rect) = canvas.get_client_rect().await {
                let next = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
                let (_, _, width, height) = *frame.peek();
                if *frame.peek() != next {
                    // Not on the first measure, when there's no middle yet.
                    if width > 0.0 && height > 0.0 && (width, height) != (next.2, next.3) {
                        let old = *view.peek();
                        view.set(View {
                            x: old.x + (width - next.2) / 2.0 / old.zoom,
                            y: old.y + (height - next.3) / 2.0 / old.zoom,
                            ..old
                        });
                    }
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
        let bounds = self.doc.peek().bounds();
        self.fit_to(bounds);
    }

    /// Fits what's selected on screen, or the whole drawing if nothing is.
    fn fit_selection(self) {
        let ids: std::collections::HashSet<Uuid> = self.selected.peek().iter().copied().collect();
        if ids.is_empty() {
            return self.fit();
        }
        let part = self.doc.peek().part(&ids);
        let bounds = part.bounds().or_else(|| {
            let doc = self.doc.peek();
            let routes: Vec<Pt> =
                doc.edges.iter().filter(|edge| ids.contains(&edge.id)).flat_map(|edge| doc.route(edge)).collect();
            let first = routes.first()?;
            let (x0, y0, x1, y1) = routes.iter().fold((first.0, first.1, first.0, first.1), |(a, b, c, d), p| {
                (a.min(p.0), b.min(p.1), c.max(p.0), d.max(p.1))
            });
            Some((x0, y0, x1 - x0, y1 - y0))
        });
        self.fit_to(bounds);
    }

    fn fit_to(self, bounds: Option<models::diagram::Rect>) {
        let (_, _, width, height) = *self.frame.peek();
        let mut view = self.view;
        let Some((x, y, w, h)) = bounds else {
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

    fn open(self, overlay: Option<Overlay>) {
        let mut current = self.overlay;
        if *current.peek() != overlay {
            current.set(overlay);
        }
    }

    fn say(self, notice: impl Into<String>) {
        let mut current = self.notice;
        current.set(Some(notice.into()));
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
    capture_in(&canvas_id(uid), pointer);
}

/// Has element `id` keep getting `pointer`'s moves until it's let go.
fn capture_in(id: &str, pointer: i32) {
    let _ = document::eval(
        "const [id, pointer] = await dioxus.recv(); document.getElementById(id)?.setPointerCapture(pointer);",
    )
    .send((id, pointer));
}

fn focus_canvas(uid: Uuid) {
    let _ = document::eval(
        "const id = await dioxus.recv();
         requestAnimationFrame(() => document.getElementById(id)?.focus({ preventScroll: true }));",
    )
    .send(stage_id(uid));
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
