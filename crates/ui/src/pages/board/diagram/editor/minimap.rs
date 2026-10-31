//! The minimap, bottom right: the whole drawing small, with a box for
//! what's on screen. Clicking it, or dragging across it, moves the screen
//! there. It takes in both the drawing and the screen, so however far
//! you've wandered, the way back is on it.

use dioxus::prelude::*;

use super::{Ed, View, focus_canvas};
use crate::pages::board::diagram::canvas::fill_of;
use models::diagram::{Rect, ShapeKind};

/// The minimap's size on screen, in pixels.
const MAP_W: f64 = 180.0;
const MAP_H: f64 = 120.0;

#[component]
pub(super) fn Minimap(ed: Ed) -> Element {
    // What it shows, kept still while dragging across it, so the spot under
    // the pointer doesn't move as the screen does.
    let mut held = use_signal(|| None::<Rect>);
    let doc = ed.doc.read().clone();
    let Some(content) = doc.bounds() else {
        return rsx! {};
    };
    let view = *ed.view.read();
    let Some(seen) = seen(view, *ed.frame.read()) else {
        return rsx! {};
    };
    let area = held().unwrap_or_else(|| map_area(union(content, seen)));
    let scale = MAP_W / area.2;
    let id = format!("dg-minimap-{}", ed.uid.simple());

    // Puts the middle of the screen at the minimap's `at` (pixels from its
    // top left).
    let go = move |at: (f64, f64), area: Rect| {
        let (_, _, width, height) = *ed.frame.peek();
        let mut view = ed.view;
        let now = *view.peek();
        let (cx, cy) = (area.0 + at.0 / scale, area.1 + at.1 / scale);
        view.set(View { x: cx - width / 2.0 / now.zoom, y: cy - height / 2.0 / now.zoom, ..now });
    };

    rsx! {
        svg {
            id: "{id}",
            class: "dg-minimap",
            width: "{MAP_W}",
            height: "{MAP_H}",
            view_box: "{area.0} {area.1} {area.2} {area.3}",
            role: "img",
            "aria-label": "Map of the whole diagram; click to go there",
            onpointerdown: move |event| {
                event.prevent_default();
                event.stop_propagation();
                held.set(Some(area));
                document::eval(&format!("document.getElementById('{id}')?.setPointerCapture({})", event.pointer_id()));
                let at = event.element_coordinates();
                go((at.x, at.y), area);
            },
            onpointermove: move |event| {
                if let Some(area) = *held.peek() {
                    let at = event.element_coordinates();
                    go((at.x, at.y), area);
                }
            },
            onpointerup: move |_| {
                held.set(None);
                focus_canvas(ed.uid);
            },
            onpointercancel: move |_| held.set(None),
            for shape in doc.shapes.iter() {
                if shape.kind == ShapeKind::Ellipse {
                    ellipse {
                        key: "{shape.id}",
                        cx: shape.x + shape.w / 2.0,
                        cy: shape.y + shape.h / 2.0,
                        rx: shape.w / 2.0,
                        ry: shape.h / 2.0,
                        fill: fill_of(shape),
                    }
                } else {
                    rect { key: "{shape.id}", x: shape.x, y: shape.y, width: shape.w, height: shape.h, fill: fill_of(shape) }
                }
            }
            for edge in doc.edges.iter() {
                polyline {
                    key: "{edge.id}",
                    class: "dg-minimap-edge",
                    points: doc.route(edge).iter().map(|(x, y)| format!("{x},{y}")).collect::<Vec<_>>().join(" "),
                }
            }
            rect { class: "dg-minimap-seen", x: seen.0, y: seen.1, width: seen.2, height: seen.3 }
        }
    }
}

/// What's on screen, on the canvas, from the view and the canvas's frame
/// (`Ed::frame`); `None` before it's been measured.
pub(super) fn seen(view: View, frame: (f64, f64, f64, f64)) -> Option<Rect> {
    let (_, _, width, height) = frame;
    (width > 0.0 && height > 0.0).then(|| (view.x, view.y, width / view.zoom, height / view.zoom))
}

/// Whether two rectangles share any of their area.
pub(super) fn overlaps(a: Rect, b: Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
    let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
    (x0, y0, x1 - x0, y1 - y0)
}

/// `around` with a margin, widened or heightened about its middle to the
/// minimap's shape, so it fills the minimap without stretching.
fn map_area(around: Rect) -> Rect {
    let margin = around.2.max(around.3).max(1.0) * 0.08;
    let (mut w, mut h) = (around.2 + margin * 2.0, around.3 + margin * 2.0);
    if w / h > MAP_W / MAP_H {
        h = w * MAP_H / MAP_W;
    } else {
        w = h * MAP_W / MAP_H;
    }
    let (cx, cy) = (around.0 + around.2 / 2.0, around.1 + around.3 / 2.0);
    (cx - w / 2.0, cy - h / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_takes_in_the_drawing_and_the_screen_at_its_own_shape() {
        let area = map_area(union((0.0, 0.0, 100.0, 100.0), (900.0, 0.0, 100.0, 50.0)));
        assert!((area.2 / area.3 - MAP_W / MAP_H).abs() < 1e-9);
        assert!(area.0 < 0.0 && area.0 + area.2 > 1000.0, "both ends, with a margin");
        assert!(area.1 < 0.0 && area.1 + area.3 > 100.0);
        // A tall drawing widens instead.
        let tall = map_area((0.0, 0.0, 10.0, 500.0));
        assert!((tall.2 / tall.3 - MAP_W / MAP_H).abs() < 1e-9);
        assert!((tall.0 + tall.2 / 2.0 - 5.0).abs() < 1e-9, "about its middle");
    }

    #[test]
    fn only_shared_area_overlaps() {
        assert!(overlaps((0.0, 0.0, 10.0, 10.0), (5.0, 5.0, 10.0, 10.0)));
        assert!(!overlaps((0.0, 0.0, 10.0, 10.0), (10.0, 0.0, 10.0, 10.0)), "touching edges don't");
        assert!(!overlaps((0.0, 0.0, 10.0, 10.0), (0.0, 50.0, 10.0, 10.0)));
    }

    #[test]
    fn nothing_is_seen_before_the_canvas_is_measured() {
        let view = View { x: 10.0, y: 20.0, zoom: 2.0 };
        assert_eq!(seen(view, (0.0, 0.0, 0.0, 0.0)), None);
        assert_eq!(seen(view, (5.0, 5.0, 400.0, 300.0)), Some((10.0, 20.0, 200.0, 150.0)));
    }
}
