//! What's the same for every canvas you can pan and zoom (diagrams,
//! sketches): what's on screen (`View`), fitting a drawing on it, telling
//! when you've wandered off it, and the way back (`BackToContent`).

use dioxus::prelude::*;

/// A rectangle: x, y, width, height.
pub type Rect = (f64, f64, f64, f64);

/// What's on screen: the canvas point at the top left, and how big things
/// are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

/// What's on screen, on the canvas, from the view and the canvas's frame
/// on screen (left, top, width, height); `None` before it's been measured.
pub fn seen(view: View, frame: Rect) -> Option<Rect> {
    let (_, _, width, height) = frame;
    (width > 0.0 && height > 0.0).then(|| (view.x, view.y, width / view.zoom, height / view.zoom))
}

/// Whether two rectangles share any of their area.
pub fn overlaps(a: Rect, b: Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Whether something's drawn (`drawn`, the box around it) but none of it
/// is on screen.
pub fn wandered_off(drawn: Option<Rect>, view: View, frame: Rect) -> bool {
    match (drawn, seen(view, frame)) {
        (Some(drawn), Some(seen)) => !overlaps(drawn, seen),
        _ => false,
    }
}

/// The view that shows all of `bounds` in `frame`, `pad` pixels from its
/// edges, zoomed no further in than 100% and no further out than
/// `min_zoom`. `None` before the frame's been measured.
pub fn fit(bounds: Rect, frame: Rect, pad: f64, min_zoom: f64) -> Option<View> {
    let (_, _, width, height) = frame;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let (x, y, w, h) = bounds;
    let zoom = ((width - pad * 2.0) / w.max(1.0)).min((height - pad * 2.0) / h.max(1.0)).clamp(min_zoom, 1.0);
    Some(View { x: x + w / 2.0 - width / 2.0 / zoom, y: y + h / 2.0 - height / 2.0 / zoom, zoom })
}

/// Has element `id` keep getting `pointer`'s moves until it's let go,
/// wherever it goes.
pub fn capture_pointer(id: &str, pointer: i32) {
    let _ = document::eval(
        "const [id, pointer] = await dioxus.recv();
         try { document.getElementById(id)?.setPointerCapture(pointer); } catch (_) {}",
    )
    .send((id, pointer));
}

/// The way back when nothing drawn is on screen: a button in the middle of
/// the canvas (its parent), which `onclick` should answer by fitting the
/// drawing on screen. `title` says how else to (a shortcut).
#[component]
pub fn BackToContent(#[props(into)] title: String, onclick: EventHandler<()>) -> Element {
    rsx! {
        button {
            class: "canvas-back",
            r#type: "button",
            title,
            // Not a press on the canvas, which would start a pan or a stroke.
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| onclick.call(()),
            "Back to content"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn wandering_off_is_seeing_none_of_it() {
        let view = View { x: 0.0, y: 0.0, zoom: 1.0 };
        let frame = (0.0, 0.0, 100.0, 100.0);
        assert!(!wandered_off(Some((50.0, 50.0, 10.0, 10.0)), view, frame));
        assert!(wandered_off(Some((500.0, 50.0, 10.0, 10.0)), view, frame));
        assert!(!wandered_off(None, view, frame), "nothing drawn, nothing to go back to");
    }

    #[test]
    fn fitting_centres_and_never_zooms_past_100() {
        let frame = (0.0, 0.0, 400.0, 300.0);
        let small = fit((0.0, 0.0, 10.0, 10.0), frame, 20.0, 0.1).unwrap();
        assert_eq!(small.zoom, 1.0);
        assert_eq!((small.x, small.y), (5.0 - 200.0, 5.0 - 150.0));
        let wide = fit((0.0, 0.0, 3600.0, 100.0), frame, 20.0, 0.1).unwrap();
        assert!((wide.zoom - 0.1).abs() < 1e-9);
        assert_eq!(fit((0.0, 0.0, 10.0, 10.0), (0.0, 0.0, 0.0, 0.0), 20.0, 0.1), None);
    }
}
