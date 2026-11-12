//! Dragging the side panel's right edge to make it wider or narrower, on
//! wide screens (on phones it's a drawer the width of the screen). The
//! arrow keys move it too, and a double click puts it back. The width is
//! kept on this device (`stored`), the same for every board.

use dioxus::prelude::*;

use crate::stored;

const KEY: &str = "sandhouse.board-side-width";
/// The width until it's dragged, in px. `board.css` falls back to the same.
const DEFAULT: f64 = 280.0;
const MIN: f64 = 200.0;
const MAX: f64 = 520.0;
/// How far an arrow key moves it.
const STEP: f64 = 16.0;

/// The width, once read from this device: one for the whole session, so
/// moving between boards (each a new side panel) doesn't jump.
static WIDTH: GlobalSignal<Option<f64>> = Signal::global(|| None);

fn clamp(width: f64) -> f64 {
    width.round().clamp(MIN, MAX)
}

/// The side panel's width, in px: the default until what's kept has been
/// read (in an effect, so the server's render and the first one in the
/// browser agree).
pub(super) fn use_side_width() -> f64 {
    use_effect(|| {
        if WIDTH.peek().is_none() {
            spawn(async {
                let kept = stored::load(KEY).await.and_then(|text| text.parse::<f64>().ok());
                // Dragged meanwhile: that wins.
                if WIDTH.peek().is_none() {
                    *WIDTH.write() = Some(kept.map_or(DEFAULT, clamp));
                }
            });
        }
    });
    WIDTH().unwrap_or(DEFAULT)
}

fn set(width: f64) {
    *WIDTH.write() = Some(clamp(width));
}

fn keep() {
    let width = WIDTH.peek().unwrap_or(DEFAULT);
    stored::save(KEY, (width != DEFAULT).then(|| width.to_string()).as_deref());
}

/// The handle along the side panel's right edge (`board.css` shows it on
/// wide screens only).
#[component]
pub(super) fn SideResizer(width: f64) -> Element {
    // Where the drag started: the pointer's x and the width then.
    let mut drag = use_signal(|| None::<(f64, f64)>);
    let mut end = move || {
        if drag.peek().is_some() {
            drag.set(None);
            keep();
        }
    };

    rsx! {
        div {
            class: "bw-side-resize",
            role: "separator",
            tabindex: "0",
            title: "Drag to resize. Double-click to reset.",
            "aria-label": "Side panel width",
            "aria-orientation": "vertical",
            "aria-valuemin": "{MIN}",
            "aria-valuemax": "{MAX}",
            "aria-valuenow": "{width}",
            onpointerdown: move |event| {
                if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
                    event.prevent_default();
                    drag.set(Some((event.client_coordinates().x, width)));
                }
            },
            ondoubleclick: move |_| {
                set(DEFAULT);
                keep();
            },
            onkeydown: move |event| {
                let by = match event.key() {
                    Key::Named(NamedKey::ArrowLeft) => -STEP,
                    Key::Named(NamedKey::ArrowRight) => STEP,
                    _ => return,
                };
                event.prevent_default();
                set(width + by);
                keep();
            },
        }
        // Over everything while dragging, so the pointer is followed
        // wherever it goes (over an editor or an embedded app too) and
        // nothing under it gets selected.
        if let Some((from, start)) = drag() {
            div {
                class: "bw-side-resizing",
                onpointermove: move |event| set(start + event.client_coordinates().x - from),
                onpointerup: move |_| end(),
                onpointercancel: move |_| end(),
                onpointerleave: move |_| end(),
            }
        }
    }
}
