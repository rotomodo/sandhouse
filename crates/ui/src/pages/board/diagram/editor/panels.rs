//! The bars around the canvas: the toolbar of shapes down the left, the
//! style panel for what's selected, and undo and zoom.

use dioxus::prelude::*;

use super::{Ed, Overlay, Tool, focus_canvas, keys::LINES};
use crate::{
    components::icon::{self, Icon},
    pages::board::diagram::canvas::{FILLS, STROKES, ShapeOutline},
};
use models::diagram::{Align, Edge, Head, LineWidth, Routing, Shape, ShapeKind, TextSize, VAlign};

/// The shapes the toolbar always shows; the rest are under More.
const TOOLBAR_SHAPES: [ShapeKind; 7] = [
    ShapeKind::Rect,
    ShapeKind::Rounded,
    ShapeKind::Ellipse,
    ShapeKind::Diamond,
    ShapeKind::Note,
    ShapeKind::Text,
    ShapeKind::Container,
];

/// The shapes to add, and the select and arrow tools, down the left.
#[component]
pub(super) fn Toolbar(ed: Ed) -> Element {
    let tool = *ed.tool.read();
    let overlay = *ed.overlay.read();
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
            for kind in TOOLBAR_SHAPES {
                ShapeButton { key: "{kind:?}", ed, kind }
            }
            span { class: "dg-tool-gap" }
            button {
                class: if overlay == Some(Overlay::Shapes) { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "More shapes, icons and pictures",
                "aria-label": "More shapes",
                "aria-expanded": overlay == Some(Overlay::Shapes),
                // Not a press on the canvas, which closes what's open.
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| ed.open(if overlay == Some(Overlay::Shapes) { None } else { Some(Overlay::Shapes) }),
                Icon { paths: icon::GRID, size: 18 }
            }
            button {
                class: if overlay == Some(Overlay::Import) { "dg-tool dg-tool-on" } else { "dg-tool" },
                r#type: "button",
                title: "Bring in a Mermaid flowchart or a draw.io file",
                "aria-label": "Import",
                "aria-expanded": overlay == Some(Overlay::Import),
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| ed.open(if overlay == Some(Overlay::Import) { None } else { Some(Overlay::Import) }),
                Icon { paths: icon::UPLOAD, size: 18 }
            }
        }
    }
}

/// A shape to add: a click drops it in the middle, a drag where it's let go.
#[component]
pub(super) fn ShapeButton(ed: Ed, kind: ShapeKind) -> Element {
    rsx! {
        button {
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
                ed.open(None);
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

/// A small drawing of a kind of shape, for the toolbar.
#[component]
pub(super) fn ShapeIcon(kind: ShapeKind) -> Element {
    let shape = Shape { fill: None, width: LineWidth::Thin, ..Shape::new(kind, 3.0, 5.0, 18.0, 14.0) };
    let shape = match kind {
        ShapeKind::Actor => Shape { x: 7.0, y: 3.0, w: 10.0, h: 18.0, ..shape },
        ShapeKind::Cylinder | ShapeKind::Triangle => Shape { x: 4.0, y: 3.0, w: 16.0, h: 18.0, ..shape },
        ShapeKind::Container => Shape { x: 3.0, y: 4.0, w: 18.0, h: 16.0, ..shape },
        _ => shape,
    };
    rsx! {
        svg { class: "dg-tool-shape", width: "24", height: "24", view_box: "0 0 24 24", "aria-hidden": "true",
            match kind {
                ShapeKind::Text => rsx! { text { x: "12", y: "17", text_anchor: "middle", font_size: "15", font_weight: "600", fill: "currentColor", "T" } },
                ShapeKind::Container => rsx! {
                    rect { x: "3", y: "4", width: "18", height: "16", rx: "2", fill: "none", stroke: "currentColor", stroke_width: "1.25" }
                    line { x1: "3", y1: "8.5", x2: "21", y2: "8.5", stroke: "currentColor", stroke_width: "1.25" }
                },
                _ => rsx! { ShapeOutline { shape } },
            }
        }
    }
}

/// A row of buttons, one of which is on.
#[component]
fn Segmented(children: Element) -> Element {
    rsx! { div { class: "dg-segmented", {children} } }
}

/// A small drawing of a way to line shapes up: a line, and two bars
/// against it.
#[component]
fn LineGlyph(index: usize) -> Element {
    // left, centre, right, top, middle, bottom
    let across = index < 3;
    let at = [3.0, 9.0, 15.0][index % 3];
    let bars: [(f64, f64); 2] = match index % 3 {
        0 => [(3.0, 9.0), (3.0, 6.0)],
        1 => [(4.5, 9.0), (6.0, 6.0)],
        _ => [(6.0, 9.0), (9.0, 6.0)],
    };
    rsx! {
        svg { width: "18", height: "18", view_box: "0 0 18 18", "aria-hidden": "true", fill: "currentColor",
            if across {
                rect { x: at - 0.5, y: "1", width: "1", height: "16" }
                rect { x: bars[0].0, y: "4", width: bars[0].1, height: "3", rx: "0.5", opacity: "0.7" }
                rect { x: bars[1].0, y: "10", width: bars[1].1, height: "3", rx: "0.5", opacity: "0.7" }
            } else {
                rect { x: "1", y: at - 0.5, width: "16", height: "1" }
                rect { x: "4", y: bars[0].0, width: "3", height: bars[0].1, rx: "0.5", opacity: "0.7" }
                rect { x: "10", y: bars[1].0, width: "3", height: bars[1].1, rx: "0.5", opacity: "0.7" }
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
    let width_now = first_shape.as_ref().map(|s| s.width).or_else(|| first_edge.as_ref().map(|e| e.width));
    let dashed_now =
        first_shape.as_ref().map(|s| s.dashed).or_else(|| first_edge.as_ref().map(|e| e.dashed)).unwrap_or(false);
    let align_now = first_shape.as_ref().map(Shape::text_align);
    let movable = shapes.iter().filter(|s| !s.locked).count();
    let grouped = ed.grouped();
    let single_shape = if shapes.len() == 1 && edges.is_empty() { first_shape.clone() } else { None };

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
            Segmented {
                for width in LineWidth::ALL {
                    button {
                        key: "{width:?}",
                        class: if width_now == Some(width) { "dg-seg dg-seg-on" } else { "dg-seg" },
                        r#type: "button",
                        title: "{width.label()} line",
                        "aria-label": "{width.label()} line",
                        onclick: move |_| ed.restyle(|s| s.width = width, |e| e.width = width),
                        svg { width: "22", height: "12", view_box: "0 0 22 12", "aria-hidden": "true",
                            line { x1: "2", y1: "6", x2: "20", y2: "6", stroke: "currentColor", stroke_width: width.px() }
                        }
                    }
                }
                button {
                    class: if dashed_now { "dg-seg dg-seg-on" } else { "dg-seg" },
                    r#type: "button",
                    title: "Dashed",
                    "aria-label": "Dashed",
                    onclick: move |_| {
                        let dashed = !dashed_now;
                        ed.restyle(move |s| s.dashed = dashed, move |e| e.dashed = dashed)
                    },
                    svg { width: "22", height: "12", view_box: "0 0 22 12", "aria-hidden": "true",
                        line { x1: "2", y1: "6", x2: "20", y2: "6", stroke: "currentColor", stroke_width: "1.5", stroke_dasharray: "3 2.5" }
                    }
                }
            }
            if !shapes.is_empty() {
                p { class: "dg-panel-label", "Text" }
                Segmented {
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
                Segmented {
                    for align in Align::ALL {
                        button {
                            key: "{align:?}",
                            class: if align_now.map(|a| a.0) == Some(align) { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: "Text {align.label()}",
                            "aria-label": "Text {align.label()}",
                            onclick: move |_| ed.restyle(move |shape| shape.align = Some(align), |_| {}),
                            TextAlignGlyph { align }
                        }
                    }
                    for valign in VAlign::ALL {
                        button {
                            key: "{valign:?}",
                            class: if align_now.map(|a| a.1) == Some(valign) { "dg-seg dg-seg-on" } else { "dg-seg" },
                            r#type: "button",
                            title: "Text at the {valign.label()}",
                            "aria-label": "Text at the {valign.label()}",
                            onclick: move |_| ed.restyle(move |shape| shape.valign = Some(valign), |_| {}),
                            "{valign_mark(valign)}"
                        }
                    }
                }
            }
            if let Some(edge) = first_edge {
                p { class: "dg-panel-label", "Arrow" }
                div { class: "dg-heads",
                    span { "Start" }
                    HeadPicker { ed, end: false, now: edge.start_head }
                    span { "End" }
                    HeadPicker { ed, end: true, now: edge.end_head }
                }
                div { class: "dg-link-row",
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        title: "Swap what's at each end",
                        onclick: move |_| ed.restyle(|_| {}, |e| std::mem::swap(&mut e.start_head, &mut e.end_head)),
                        "⇄ Swap ends"
                    }
                }
                Segmented {
                    for (routing, name, title) in [
                        (Routing::Elbow, "Elbow", "Right angles; drag the middle handle to move the bend"),
                        (Routing::Curved, "Curved", "A smooth curve; drag the middle handle to bend it"),
                        (Routing::Straight, "Straight", "Straight; drag the middle of a line to bend it there"),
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
                                    e.points.clear();
                                }
                            }),
                            "{name}"
                        }
                    }
                }
            }
            if let (Some(shape), Some(_)) = (single_shape, ed.home) {
                p { class: "dg-panel-label", "Link" }
                div { class: "dg-link-row",
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        onpointerdown: move |event| event.stop_propagation(),
                        onclick: move |_| ed.open(Some(Overlay::Link)),
                        Icon { paths: icon::LINK, size: 14 }
                        if shape.link.is_some() { "Change link" } else { "Add a link" }
                    }
                    if shape.link.is_some() {
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: move |_| ed.restyle(|s| s.link = None, |_| {}),
                            "Remove"
                        }
                    }
                }
            }
            if movable >= 2 {
                p { class: "dg-panel-label", "Arrange" }
                div { class: "dg-arrange",
                    for (i, (line, name)) in LINES.into_iter().enumerate() {
                        button {
                            key: "{i}",
                            class: "dg-icon-button",
                            r#type: "button",
                            title: name,
                            "aria-label": name,
                            onclick: move |_| ed.align(line),
                            LineGlyph { index: i }
                        }
                    }
                    if movable >= 3 {
                        button { class: "dg-icon-button", r#type: "button", title: "Space evenly across", "aria-label": "Space evenly across",
                            onclick: move |_| ed.distribute(true),
                            "↔"
                        }
                        button { class: "dg-icon-button", r#type: "button", title: "Space evenly down", "aria-label": "Space evenly down",
                            onclick: move |_| ed.distribute(false),
                            "↕"
                        }
                    }
                }
                div { class: "dg-link-row",
                    if grouped {
                        button { class: "button button-ghost button-small", r#type: "button", title: "Ctrl+Shift+G", onclick: move |_| ed.ungroup(), "Ungroup" }
                    } else {
                        button { class: "button button-ghost button-small", r#type: "button", title: "Ctrl+G", onclick: move |_| ed.group(), "Group" }
                    }
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        title: "Lay them out by their arrows",
                        onclick: move |_| ed.tidy(models::diagram::Flow::Down),
                        "Tidy up"
                    }
                }
            }
            div { class: "dg-panel-actions",
                SelectionActions { ed }
            }
        }
    }
}

/// What can be done to the selection as a whole: bring it forward or back,
/// turn, lock, duplicate, delete. In the style panel on wide screens, and
/// in the action bar on phones.
#[component]
fn SelectionActions(ed: Ed) -> Element {
    let doc = ed.doc.read();
    let selected = ed.selected.read();
    let shapes: Vec<&Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).collect();
    let has_shapes = !shapes.is_empty();
    let locked_now = has_shapes && shapes.iter().all(|s| s.locked);
    drop(shapes);
    drop(selected);
    drop(doc);
    rsx! {
        if has_shapes {
            button { class: "dg-icon-button", r#type: "button", title: "Bring to front (Ctrl+])", "aria-label": "Bring to front",
                onclick: move |_| ed.reorder(true),
                Icon { paths: icon::TO_FRONT, size: 16 }
            }
            button { class: "dg-icon-button", r#type: "button", title: "Send to back (Ctrl+[)", "aria-label": "Send to back",
                onclick: move |_| ed.reorder(false),
                Icon { paths: icon::TO_BACK, size: 16 }
            }
            button { class: "dg-icon-button", r#type: "button", title: "Turn a quarter", "aria-label": "Turn a quarter",
                onclick: move |_| ed.rotate_quarter(),
                Icon { paths: icon::RESTORE, size: 16 }
            }
            button {
                class: if locked_now { "dg-icon-button dg-icon-on" } else { "dg-icon-button" },
                r#type: "button",
                title: if locked_now { "Unlock (Ctrl+Shift+L)" } else { "Lock: can't be moved or deleted (Ctrl+Shift+L)" },
                "aria-label": if locked_now { "Unlock" } else { "Lock" },
                "aria-pressed": locked_now,
                onclick: move |_| ed.toggle_lock(),
                Icon { paths: icon::LOCK, size: 16 }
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

/// On phones, what takes the shapes' place along the bottom while
/// something's selected: its actions, Style (the panel of colors and text,
/// opened above it) and Done. Hidden on wide screens (`diagrams.css`),
/// where the style panel has the actions.
#[component]
pub(super) fn SelectionBar(ed: Ed) -> Element {
    let styling = *ed.styling.read();
    rsx! {
        div { class: "dg-toolbar dg-selbar", role: "toolbar", "aria-label": "Selected",
            SelectionActions { ed }
            span { class: "dg-tool-gap" }
            button {
                class: if styling { "dg-icon-button dg-icon-on" } else { "dg-icon-button" },
                r#type: "button",
                title: "Colors, lines and text",
                "aria-label": "Style",
                "aria-expanded": styling,
                onclick: move |_| {
                    let mut open = ed.styling;
                    open.set(!styling);
                },
                Icon { paths: icon::PALETTE, size: 16 }
            }
            button { class: "dg-selbar-done", r#type: "button",
                onclick: move |_| ed.select(Vec::new()),
                "Done"
            }
        }
    }
}

fn valign_mark(valign: VAlign) -> &'static str {
    match valign {
        VAlign::Top => "⤒",
        VAlign::Middle => "↕",
        VAlign::Bottom => "⤓",
    }
}

/// Three lines of text, ranged as `align` puts them.
#[component]
fn TextAlignGlyph(align: Align) -> Element {
    let rows: [(f64, f64); 3] = [(14.0, 2.0), (10.0, 6.0), (12.0, 10.0)];
    let x = |w: f64| match align {
        Align::Left => 2.0,
        Align::Center => 9.0 - w / 2.0,
        Align::Right => 16.0 - w,
    };
    rsx! {
        svg { width: "18", height: "14", view_box: "0 0 18 14", "aria-hidden": "true", fill: "currentColor",
            for (w, y) in rows {
                rect { x: x(w), y, width: w, height: "1.6", rx: "0.8" }
            }
        }
    }
}

/// What's drawn at one end of the selected arrows.
#[component]
fn HeadPicker(ed: Ed, end: bool, now: Head) -> Element {
    rsx! {
        select {
            class: "dg-head-select",
            "aria-label": if end { "Head at the end" } else { "Head at the start" },
            title: if end { "At the end" } else { "At the start" },
            onchange: move |event| {
                if let Some(head) = Head::ALL.into_iter().find(|h| h.slug() == event.value()) {
                    ed.restyle(|_| {}, move |e| if end { e.end_head = head } else { e.start_head = head });
                }
            },
            for head in Head::ALL {
                option { key: "{head:?}", value: head.slug(), selected: head == now, "{head.label()}" }
            }
        }
    }
}

/// Undo, redo and zoom, bottom right, and the shortcuts.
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
            button { class: "dg-icon-button", r#type: "button", title: "Keyboard shortcuts (?)", "aria-label": "Keyboard shortcuts",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| ed.open(Some(Overlay::Help)),
                "?"
            }
        }
    }
}
