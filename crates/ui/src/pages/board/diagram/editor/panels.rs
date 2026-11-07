//! The bars around the canvas: the toolbar of shapes down the left, the
//! style panel for what's selected, and undo and zoom.

use dioxus::prelude::*;

use super::{Ed, Tool, focus_canvas};
use crate::{
    components::icon::{self, Icon},
    pages::board::diagram::canvas::{FILLS, STROKES, ShapeOutline},
};
use models::diagram::{Arrow, Edge, Routing, Shape, ShapeKind, TextSize};

/// The shapes to add, and the select and arrow tools, down the left.
#[component]
pub(super) fn Toolbar(ed: Ed) -> Element {
    let tool = *ed.tool.read();
    rsx! {
        div { class: "dg-toolbar", role: "toolbar", "aria-label": "Shapes",
            button {
                class: if tool == Tool::Select { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "Select (V): drag an empty spot to move around, Shift-drag to select an area",
                "aria-label": "Select",
                "aria-pressed": tool == Tool::Select,
                onclick: move |_| {
                    let mut t = ed.tool;
                    t.set(Tool::Select);
                    focus_canvas(ed.uid);
                },
                Icon { paths: icon::POINTER, size: 18 }
            }
            button {
                class: if tool == Tool::Line { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "Arrow (L): drag from one shape to another, for one arrow",
                "aria-label": "Arrow",
                "aria-pressed": tool == Tool::Line,
                onclick: move |_| {
                    let mut t = ed.tool;
                    t.set(if *t.peek() == Tool::Line { Tool::Select } else { Tool::Line });
                    focus_canvas(ed.uid);
                },
                Icon { paths: icon::ARROW_LINE, size: 18 }
            }
            span { class: "dg-tool-gap" }
            for kind in ShapeKind::ALL {
                button {
                    key: "{kind:?}",
                    class: "dg-tool",
                    r#type: "button",
                    draggable: "true",
                    title: match kind.key() {
                        Some(key) => format!("{} ({}): click, or drag onto the canvas", kind.label(), key.to_ascii_uppercase()),
                        None => format!("{}: click, or drag onto the canvas", kind.label()),
                    },
                    "aria-label": "Add {kind.label()}",
                    onclick: move |_| {
                        ed.insert(kind, None);
                        let mut t = ed.tool;
                        t.set(Tool::Select);
                        focus_canvas(ed.uid);
                    },
                    ondragstart: move |event| {
                        let _ = event.data_transfer().set_data("text/plain", kind.label());
                        event.data_transfer().set_effect_allowed("copy");
                        let mut dragging = ed.dragging_in;
                        dragging.set(Some(kind));
                    },
                    ondragend: move |_| {
                        let mut dragging = ed.dragging_in;
                        dragging.set(None);
                    },
                    ShapeIcon { kind }
                }
            }
        }
    }
}

/// A small drawing of a kind of shape, for the toolbar.
#[component]
fn ShapeIcon(kind: ShapeKind) -> Element {
    let shape = Shape { fill: None, ..Shape::new(kind, 3.0, 5.0, 18.0, 14.0) };
    let shape = if kind == ShapeKind::Text { Shape { text: "T".into(), ..shape } } else { shape };
    rsx! {
        svg { class: "dg-tool-shape", width: "24", height: "24", view_box: "0 0 24 24", "aria-hidden": "true",
            if kind == ShapeKind::Text {
                text { x: "12", y: "17", text_anchor: "middle", font_size: "15", font_weight: "600", fill: "currentColor", "T" }
            } else {
                ShapeOutline { shape }
            }
        }
    }
}

/// Colors, text and arrow styles for what's selected, and arranging it.
#[component]
pub(super) fn StylePanel(ed: Ed) -> Element {
    let doc = ed.doc.read();
    let selected = ed.selected.read();
    let shapes: Vec<Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).cloned().collect();
    let edges: Vec<Edge> = doc.edges.iter().filter(|edge| selected.contains(&edge.id)).cloned().collect();
    drop(doc);
    drop(selected);
    let first_shape = shapes.first().cloned();
    let first_edge = edges.first().cloned();
    let stroke_now = first_shape
        .as_ref()
        .map(|s| s.stroke.clone())
        .or_else(|| first_edge.as_ref().map(|e| e.stroke.clone()))
        .flatten();
    let fill_now = first_shape.as_ref().and_then(|s| s.fill.clone());
    let size_now = first_shape.as_ref().map(|s| s.text_size);
    let bold_now = first_shape.as_ref().is_some_and(|s| s.bold);

    rsx! {
        aside { class: "dg-panel", "aria-label": "Style",
            if !shapes.is_empty() {
                p { class: "dg-panel-label", "Fill" }
                div { class: "dg-swatches",
                    button {
                        class: if fill_now.is_none() { "dg-swatch dg-swatch-none dg-swatch-on" } else { "dg-swatch dg-swatch-none" },
                        r#type: "button",
                        title: "Default",
                        "aria-label": "Default fill",
                        onclick: move |_| ed.restyle(|shape| shape.fill = None, |_| {}),
                    }
                    for color in FILLS.iter().copied() {
                        button {
                            key: "{color}",
                            class: if fill_now.as_deref() == Some(color) { "dg-swatch dg-swatch-on" } else { "dg-swatch" },
                            style: "background: {color};",
                            r#type: "button",
                            title: "{color}",
                            "aria-label": "Fill {color}",
                            onclick: move |_| ed.restyle(|shape| shape.fill = Some(color.to_owned()), |_| {}),
                        }
                    }
                }
            }
            p { class: "dg-panel-label", if shapes.is_empty() { "Line" } else { "Line and text" } }
            div { class: "dg-swatches",
                button {
                    class: if stroke_now.is_none() { "dg-swatch dg-swatch-none dg-swatch-on" } else { "dg-swatch dg-swatch-none" },
                    r#type: "button",
                    title: "Default",
                    "aria-label": "Default line color",
                    onclick: move |_| ed.restyle(|shape| shape.stroke = None, |edge| edge.stroke = None),
                }
                for color in STROKES.iter().copied() {
                    button {
                        key: "{color}",
                        class: if stroke_now.as_deref() == Some(color) { "dg-swatch dg-swatch-on" } else { "dg-swatch" },
                        style: "background: {color};",
                        r#type: "button",
                        title: "{color}",
                        "aria-label": "Line {color}",
                        onclick: move |_| ed.restyle(|shape| shape.stroke = Some(color.to_owned()), |edge| edge.stroke = Some(color.to_owned())),
                    }
                }
            }
            if !shapes.is_empty() {
                p { class: "dg-panel-label", "Text" }
                div { class: "dg-segmented",
                    for size in TextSize::ALL {
                        button {
                            key: "{size:?}",
                            class: if size_now == Some(size) { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: "Text size {size.label()}",
                            onclick: move |_| ed.restyle(|shape| shape.text_size = size, |_| {}),
                            "{size.label()}"
                        }
                    }
                    button {
                        class: if bold_now { "dg-seg dg-seg-on dg-bold" } else { "dg-seg dg-bold" },
                        r#type: "button",
                        title: "Bold",
                        onclick: move |_| ed.restyle(move |shape| shape.bold = !bold_now, |_| {}),
                        "B"
                    }
                }
            }
            if let Some(edge) = first_edge {
                p { class: "dg-panel-label", "Arrow" }
                div { class: "dg-segmented",
                    for arrow in Arrow::ALL {
                        button {
                            key: "{arrow:?}",
                            class: if edge.arrow == arrow { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: arrow.label(),
                            "aria-label": arrow.label(),
                            onclick: move |_| ed.restyle(|_| {}, |e| e.arrow = arrow),
                            match arrow {
                                Arrow::None => "—",
                                Arrow::End => "→",
                                Arrow::Both => "↔",
                            }
                        }
                    }
                    button {
                        class: if edge.dashed { "dg-seg dg-seg-on" } else { "dg-seg" },
                        r#type: "button",
                        title: "Dashed",
                        onclick: move |_| {
                            let dashed = !edge.dashed;
                            ed.restyle(|_| {}, move |e| e.dashed = dashed)
                        },
                        "Dashed"
                    }
                }
                div { class: "dg-segmented",
                    for (routing, name, title) in [
                        (Routing::Elbow, "Elbow", "Right angles; drag the middle handle to move the bend"),
                        (Routing::Curved, "Curved", "A smooth curve; drag the middle handle to bend it"),
                        (Routing::Straight, "Straight", "Straight line"),
                    ] {
                        button {
                            key: "{routing:?}",
                            class: if edge.routing == routing { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title,
                            // A bend means something different to each.
                            onclick: move |_| ed.restyle(|_| {}, |e| {
                                if e.routing != routing {
                                    e.routing = routing;
                                    e.bend = 0.0;
                                }
                            }),
                            "{name}"
                        }
                    }
                }
            }
            div { class: "dg-panel-actions",
                if !shapes.is_empty() {
                    button { class: "dg-icon-button", r#type: "button", title: "Bring to front", "aria-label": "Bring to front",
                        onclick: move |_| ed.reorder(true),
                        Icon { paths: icon::TO_FRONT, size: 16 }
                    }
                    button { class: "dg-icon-button", r#type: "button", title: "Send to back", "aria-label": "Send to back",
                        onclick: move |_| ed.reorder(false),
                        Icon { paths: icon::TO_BACK, size: 16 }
                    }
                }
                button { class: "dg-icon-button", r#type: "button", title: "Duplicate (Ctrl+D)", "aria-label": "Duplicate",
                    onclick: move |_| ed.duplicate(),
                    Icon { paths: icon::COPY, size: 16 }
                }
                button { class: "dg-icon-button dg-danger", r#type: "button", title: "Delete (Del)", "aria-label": "Delete",
                    onclick: move |_| ed.delete_selected(),
                    Icon { paths: icon::TRASH, size: 16 }
                }
            }
        }
    }
}

/// Undo, redo and zoom, bottom right.
#[component]
pub(super) fn ZoomBar(ed: Ed) -> Element {
    let percent = (ed.view.read().zoom * 100.0).round();
    let can_undo = !ed.undo.read().is_empty();
    let can_redo = !ed.redo.read().is_empty();
    rsx! {
        div { class: "dg-zoombar",
            if ed.can_edit {
                button { class: "dg-icon-button", r#type: "button", title: "Undo (Ctrl+Z)", "aria-label": "Undo", disabled: !can_undo,
                    onclick: move |_| ed.undo(),
                    Icon { paths: icon::UNDO, size: 16 }
                }
                button { class: "dg-icon-button", r#type: "button", title: "Redo (Ctrl+Shift+Z)", "aria-label": "Redo", disabled: !can_redo,
                    onclick: move |_| ed.redo(),
                    Icon { paths: icon::REDO, size: 16 }
                }
                span { class: "dg-zoombar-gap" }
            }
            button { class: "dg-icon-button", r#type: "button", title: "Zoom out (Ctrl −)", "aria-label": "Zoom out",
                onclick: move |_| ed.zoom_step(0.8),
                "−"
            }
            button { class: "dg-zoom-label", r#type: "button", title: "Back to 100%", onclick: move |_| ed.zoom_at(1.0, ed.view_center()),
                "{percent}%"
            }
            button { class: "dg-icon-button", r#type: "button", title: "Zoom in (Ctrl +)", "aria-label": "Zoom in",
                onclick: move |_| ed.zoom_step(1.25),
                "+"
            }
            button { class: "dg-icon-button", r#type: "button", title: "Fit the whole diagram (Shift+1)", "aria-label": "Fit to screen",
                onclick: move |_| ed.fit(),
                Icon { paths: icon::FIT, size: 16 }
            }
        }
    }
}
