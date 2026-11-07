//! `DiagramCanvas`: the canvas, with what's drawn, what's selected and
//! its handles, and the box to type in; the bars around it are
//! `panels.rs`.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    ARROW_GAP, DiagramState, Ed, GRID, Pt, Tool, View, canvas_id, focus_canvas,
    gesture::{Gesture, Handle, Hit, quick_sides},
    minimap::{Minimap, overlaps, seen},
    panels::{StylePanel, Toolbar, ZoomBar},
    stage_id,
};
use crate::pages::board::diagram::canvas::{EdgeLabel, EdgeLine, Routed, ShapeOutline, ShapeText};
use models::diagram::{Edge, Shape, ShapeKind, TextSize};

/// The canvas and its bars, editing `state`'s drawing. `uid` keeps its
/// elements apart from any other canvas's on the page; `compact` fits it
/// in a smaller box (a flash card), with the shapes along the top.
#[component]
pub fn DiagramCanvas(uid: Uuid, state: DiagramState, can_edit: bool, #[props(default)] compact: bool) -> Element {
    let ed = Ed {
        uid,
        can_edit,
        doc: state.doc,
        busy: state.busy,
        selected: use_signal(Vec::new),
        view: use_signal(|| View { x: -40.0, y: -40.0, zoom: 1.0 }),
        tool: use_signal(|| Tool::Select),
        gesture: use_signal(|| None),
        undo: state.undo,
        redo: state.redo,
        editing: use_signal(|| None),
        draft: use_signal(String::new),
        clipboard: use_signal(|| None),
        frame: use_signal(|| (0.0, 0.0, 0.0, 0.0)),
        canvas: use_signal(|| None),
        pointer: use_signal(|| None),
        cursor: use_signal(|| "default"),
        dragging_in: use_signal(|| None),
        space_held: use_signal(|| false),
    };
    let mut fitted = use_signal(|| false);

    // Whoever holds the drawing waits for drags to end before saving it.
    use_effect(move || {
        let dragging = ed.gesture.read().is_some();
        let mut busy = ed.busy;
        if *busy.peek() != dragging {
            busy.set(dragging);
        }
    });
    // What's selected or being written in may have gone, with an undo or
    // someone else's change.
    use_effect(move || {
        let _ = ed.doc.read();
        ed.forget_missing();
    });

    let view = *ed.view.read();
    let doc = ed.doc.read().clone();
    let selected = ed.selected.read().clone();
    let gesture = ed.gesture.read().clone();
    let editing = *ed.editing.read();
    let tool = *ed.tool.read();
    let zoom = view.zoom;
    let transform = format!("scale({zoom}) translate({} {})", -view.x, -view.y);
    let grid = GRID * 2.0 * zoom;
    let grid_style = format!(
        "background-size: {grid}px {grid}px; background-position: {}px {}px; cursor: {};",
        -view.x * zoom,
        -view.y * zoom,
        match (&gesture, tool) {
            (Some(Gesture::Pan { .. } | Gesture::Bend { .. }), _) => "grabbing",
            (Some(Gesture::Move { .. }), _) => "move",
            (Some(Gesture::Connect { .. } | Gesture::Reconnect { .. }), _) => "crosshair",
            _ => *ed.cursor.read(),
        }
    );

    // Arrows with where they go, worked out once.
    let edges: Vec<Routed> =
        doc.edges.iter().map(|edge| (edge.clone(), doc.route(edge), doc.label_point(edge))).collect();
    let single_shape = match selected.as_slice() {
        [only] => doc.shape(*only).cloned(),
        _ => None,
    };
    let selected_shapes: Vec<Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).cloned().collect();
    // Selected arrows, with where their bend handle sits.
    let selected_edges: Vec<(Edge, Vec<Pt>, Option<Pt>)> = edges
        .iter()
        .filter(|(edge, ..)| selected.contains(&edge.id))
        .map(|(edge, route, _)| (edge.clone(), route.clone(), doc.bend_point(edge).filter(|_| selected.len() == 1)))
        .collect();

    // While drawing an arrow: from where to where, and the shape it'd end
    // on.
    let preview = match &gesture {
        Some(Gesture::Connect { from, at, moved: true, .. }) => {
            let target = doc.shape_at(*at).filter(|shape| Some(shape.id) != from.shape).cloned();
            let source = from.shape.and_then(|id| doc.shape(id));
            let end = target
                .as_ref()
                .map_or(*at, |shape| shape.boundary_point(source.map_or((from.x, from.y), Shape::center)));
            let start = source.map_or((from.x, from.y), |shape| shape.boundary_point(end));
            Some((start, end, target))
        }
        _ => None,
    };
    let reconnect_target = match &gesture {
        Some(Gesture::Reconnect { edge, start, .. }) => doc
            .edge(*edge)
            .and_then(|edge| if *start { edge.from.shape } else { edge.to.shape })
            .and_then(|id| doc.shape(id).cloned()),
        _ => None,
    };
    let marquee = match &gesture {
        Some(Gesture::Marquee { from, at, .. }) => {
            Some((from.0.min(at.0), from.1.min(at.1), (from.0 - at.0).abs(), (from.1 - at.1).abs()))
        }
        _ => None,
    };
    let empty = doc.shapes.is_empty() && doc.edges.is_empty();
    // Wandered off: nothing drawn is on screen.
    let lost = match (doc.bounds(), seen(view, *ed.frame.read())) {
        (Some(drawn), Some(seen)) => !overlaps(drawn, seen),
        _ => false,
    };
    let handle = 8.0 / zoom;

    // The box to type in, over what's being written in.
    let text_box = editing.and_then(|id| {
        if let Some(shape) = doc.shape(id) {
            Some((
                (shape.x - view.x) * zoom,
                (shape.y - view.y) * zoom,
                shape.w * zoom,
                shape.h * zoom,
                shape.text_size.px() as f64 * zoom,
            ))
        } else {
            doc.edge(id).map(|edge| {
                let (x, y) = doc.label_point(edge);
                let (w, h) = (180.0 * zoom, 60.0 * zoom);
                ((x - view.x) * zoom - w / 2.0, (y - view.y) * zoom - h / 2.0, w, h, TextSize::Small.px() as f64 * zoom)
            })
        }
    });

    rsx! {
        div { class: if compact { "dg-editor dg-compact" } else { "dg-editor" },
            // Keys only count with the canvas focused, not the toolbar's
            // buttons or the header's fields.
            div {
                id: stage_id(uid),
                class: "dg-stage",
                style: grid_style,
                tabindex: "0",
                "aria-label": "Diagram canvas",
                onkeydown: move |event| ed.key(event),
                // A Space let go elsewhere is never heard here.
                onblur: move |_| {
                    let mut held = ed.space_held;
                    if *held.peek() {
                        held.set(false);
                    }
                },
                onkeyup: move |event| {
                    if event.key() == Key::Character(" ".into()) {
                        let mut held = ed.space_held;
                        held.set(false);
                        let mut cursor = ed.cursor;
                        cursor.set("default");
                    }
                },
                onmounted: move |event| async move {
                    let data = event.data();
                    let mut canvas = ed.canvas;
                    canvas.set(Some(data.clone()));
                    if let Ok(rect) = data.get_client_rect().await {
                        let mut frame = ed.frame;
                        frame.set((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));
                        if !*fitted.peek() {
                            fitted.set(true);
                            ed.fit();
                        }
                    }
                },
                onresize: move |_| ed.measure(),
                onwheel: move |event| {
                    event.prevent_default();
                    let delta = event.delta().strip_units();
                    let modifiers = event.modifiers();
                    if modifiers.ctrl() || modifiers.meta() {
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        // A mouse wheel's click is about 100, a trackpad
                        // pinch's steps a few each: about a quarter per
                        // click, smooth for a pinch.
                        let zoom = ed.view.peek().zoom * (-delta.y.clamp(-60.0, 60.0) * 0.004).exp();
                        ed.zoom_at(zoom, at);
                    } else {
                        let mut v = ed.view;
                        let now = *v.peek();
                        let (dx, dy) = if modifiers.shift() && delta.x == 0.0 { (delta.y, 0.0) } else { (delta.x, delta.y) };
                        v.set(View { x: now.x + dx / now.zoom, y: now.y + dy / now.zoom, ..now });
                    }
                },
                ondragover: move |event| {
                    if ed.dragging_in.peek().is_some() {
                        event.prevent_default();
                    }
                },
                ondrop: move |event| {
                    event.prevent_default();
                    let mut dragging = ed.dragging_in;
                    let kind = dragging.peek().to_owned();
                    if let Some(kind) = kind {
                        dragging.set(None);
                        let client = event.client_coordinates();
                        ed.measure();
                        ed.insert(kind, Some(ed.to_canvas((client.x, client.y))));
                        focus_canvas(ed.uid);
                    }
                },
                svg {
                    id: canvas_id(uid),
                    class: "dg-canvas",
                    onpointerdown: move |event| ed.press(event),
                    onpointermove: move |event| ed.drag(event),
                    onpointerup: move |event| ed.release(event),
                    onpointercancel: move |event| ed.release(event),
                    ondoubleclick: move |event| {
                        if !ed.can_edit {
                            return;
                        }
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        match ed.hit(at) {
                            Hit::Shape(id) | Hit::Edge(id) | Hit::Bend(id) => ed.edit_text(id),
                            Hit::Nothing if *ed.tool.peek() == Tool::Select => {
                                if let Some(id) = ed.insert(ShapeKind::Rounded, Some(at)) {
                                    ed.edit_text(id);
                                }
                            }
                            _ => {}
                        }
                    },
                    g { transform,
                        for shape in doc.shapes.iter().cloned() {
                            g { key: "{shape.id}", class: "dg-shape",
                                ShapeOutline { shape: shape.clone() }
                                if editing != Some(shape.id) {
                                    ShapeText { shape }
                                }
                            }
                        }
                        for (edge, route, at) in edges.iter().cloned() {
                            g { key: "{edge.id}", class: "dg-edge",
                                EdgeLine { route, edge: edge.clone() }
                                if editing != Some(edge.id) {
                                    EdgeLabel { at, edge }
                                }
                            }
                        }

                        // What's selected, and its handles.
                        for shape in selected_shapes {
                            rect {
                                key: "sel-{shape.id}",
                                class: "dg-selection",
                                x: shape.x - 3.0 / zoom,
                                y: shape.y - 3.0 / zoom,
                                width: shape.w + 6.0 / zoom,
                                height: shape.h + 6.0 / zoom,
                                stroke_width: 1.5 / zoom,
                                stroke_dasharray: "{4.0 / zoom} {3.0 / zoom}",
                            }
                        }
                        for (edge, route, bend) in selected_edges {
                            g { key: "sel-{edge.id}",
                                EdgeLine { route: route.clone(), edge: edge.clone(), highlight: true }
                                if can_edit {
                                    circle { class: "dg-handle", cx: route[0].0, cy: route[0].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                                    circle { class: "dg-handle", cx: route[route.len() - 1].0, cy: route[route.len() - 1].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                                    if let Some((x, y)) = bend {
                                        circle { class: "dg-handle dg-bend", cx: x, cy: y, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                                    }
                                }
                            }
                        }
                        if let Some(shape) = single_shape.filter(|_| can_edit && gesture.is_none() && editing.is_none()) {
                            for side in quick_sides(&doc, &shape, zoom) {
                                polygon {
                                    key: "arrow-{side:?}",
                                    class: "dg-quick",
                                    points: side.triangle(side.arrow_at(&shape, ARROW_GAP / zoom), 7.0 / zoom),
                                }
                            }
                            for h in Handle::ALL {
                                rect {
                                    key: "handle-{h:?}",
                                    class: "dg-handle",
                                    x: shape.x + shape.w * h.at().0 - handle / 2.0,
                                    y: shape.y + shape.h * h.at().1 - handle / 2.0,
                                    width: handle,
                                    height: handle,
                                    stroke_width: 1.5 / zoom,
                                }
                            }
                        }
                        if let Some((start, end, target)) = preview {
                            if let Some(target) = target {
                                rect {
                                    class: "dg-target",
                                    x: target.x - 4.0 / zoom,
                                    y: target.y - 4.0 / zoom,
                                    width: target.w + 8.0 / zoom,
                                    height: target.h + 8.0 / zoom,
                                    stroke_width: 2.0 / zoom,
                                }
                            }
                            line {
                                class: "dg-preview",
                                x1: start.0,
                                y1: start.1,
                                x2: end.0,
                                y2: end.1,
                                stroke_width: 1.5 / zoom,
                                stroke_dasharray: "{5.0 / zoom} {4.0 / zoom}",
                            }
                        }
                        if let Some(target) = reconnect_target {
                            rect {
                                class: "dg-target",
                                x: target.x - 4.0 / zoom,
                                y: target.y - 4.0 / zoom,
                                width: target.w + 8.0 / zoom,
                                height: target.h + 8.0 / zoom,
                                stroke_width: 2.0 / zoom,
                            }
                        }
                        if let Some((x, y, w, h)) = marquee {
                            rect { class: "dg-marquee", x, y, width: w, height: h, stroke_width: 1.0 / zoom }
                        }
                    }
                }
                if let Some((left, top, width, height, size)) = text_box {
                    textarea {
                        class: "dg-text-input",
                        style: "left: {left}px; top: {top}px; width: {width}px; height: {height}px; font-size: {size}px;",
                        "aria-label": "Text",
                        value: "{ed.draft}",
                        oninput: move |event| {
                            let mut draft = ed.draft;
                            draft.set(event.value());
                        },
                        onkeydown: move |event| {
                            event.stop_propagation();
                            let modifiers = event.modifiers();
                            if event.key() == Key::Escape || (event.key() == Key::Enter && (modifiers.ctrl() || modifiers.meta())) {
                                event.prevent_default();
                                ed.finish_text();
                            }
                        },
                        onblur: move |_| ed.finish_text(),
                        onmounted: move |event| async move {
                            let _ = event.data().set_focus(true).await;
                            document::eval("document.querySelector('.dg-text-input')?.select()");
                        },
                    }
                }
                if empty && can_edit {
                    div { class: "dg-hint",
                        p {
                            if compact { "Pick a shape above, " } else { "Pick a shape on the left, " }
                            "or double-click anywhere to add a box."
                        }
                        p { "Select a shape and drag one of its blue arrows to connect it to another." }
                        p { "Drag an empty spot to move around; Shift-drag to select an area." }
                    }
                }
                if empty && !can_edit {
                    div { class: "dg-hint", p { "Nothing's been drawn here yet." } }
                }
                if lost && gesture.is_none() {
                    button {
                        class: "dg-back",
                        r#type: "button",
                        title: "Fit the whole diagram (Shift+1)",
                        // Not a press on the canvas, which would start a pan.
                        onpointerdown: move |event| event.stop_propagation(),
                        onclick: move |_| {
                            ed.fit();
                            focus_canvas(ed.uid);
                        },
                        "Back to content"
                    }
                }
            }

            if can_edit {
                Toolbar { ed }
            }
            if can_edit && !selected.is_empty() && editing.is_none() {
                StylePanel { ed }
            }
            if !compact {
                Minimap { ed }
            }
            ZoomBar { ed }
        }
    }
}
