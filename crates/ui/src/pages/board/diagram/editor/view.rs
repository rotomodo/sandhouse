//! `DiagramCanvas`: the canvas, with what's drawn (`ShapesLayer`,
//! `EdgesLayer`, `Marks`), what's selected and its handles
//! (`SelectionChrome`), and the box to type in (`TextBox`); the bars around
//! it are `panels.rs`, and what opens over it `overlays.rs`.
//!
//! This is drawn again on every pointer move while panning or dragging, so
//! each part reads only what it shows, through the signals' guards rather
//! than copies, and the arrows are routed once per change to the drawing
//! (a memo), not per frame.

use std::collections::HashMap;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    ARROW_GAP, DiagramState, Ed, GRID, Home, Overlay, Pt, Tool, View, canvas_id, focus_canvas,
    gesture::{Gesture, Handle, Hit, anchor_near, handle_at, quick_arrow, quick_sides, rotate_handle, triangle},
    minimap::{Minimap, overlaps, seen},
    overlays::{
        ContextMenu, HelpSheet, ImportDialog, LinkChip, LinkEditor, Pointers, ShapesFlyout, pointer_under,
        use_link_lookup,
    },
    panels::{SelectionBar, StylePanel, Toolbar, ZoomBar},
    stage_id,
};
use crate::{
    components::editor::LiveEditor,
    pages::board::diagram::canvas::{EdgeLabel, EdgeLine, Routed, ShapeView, text_box},
};
use models::diagram::{Align, Edge, Routing, Shape, ShapeKind, Side, TextSize, VAlign};

/// A selected arrow, where it goes, where its bend handle sits, and the
/// middles of its runs (a straight one's, alone, to add bends at).
type SelectedEdge = (Edge, Vec<Pt>, Option<Pt>, Vec<Pt>);

/// The canvas and its bars, editing `state`'s drawing. `uid` keeps its
/// elements apart from any other canvas's on the page; `compact` fits it
/// in a smaller box (a flash card), with the shapes along the top. `home`:
/// the diagram it is on its board, for links and pictures; a flash card's
/// drawing has none.
#[component]
pub fn DiagramCanvas(
    uid: Uuid,
    state: DiagramState,
    can_edit: bool,
    #[props(default)] compact: bool,
    #[props(default)] home: Option<Home>,
) -> Element {
    let ed = Ed {
        uid,
        can_edit,
        home,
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
        pointer: state.pointer,
        cursor: use_signal(|| "default"),
        dragging_in: use_signal(|| None),
        space_held: use_signal(|| false),
        touches: use_signal(Vec::new),
        guides: use_signal(Vec::new),
        overlay: use_signal(|| None),
        links: use_signal(HashMap::new),
        others: state.others,
        notice: use_signal(|| None),
        styling: use_signal(|| false),
        arrow_style: use_signal(|| None),
        icon_group: use_signal(|| 0),
    };
    use_effect(move || ed.load_arrow_style());
    use_effect(move || ed.load_icon_group());
    let mut fitted = use_signal(|| false);
    // Whose pointer the mouse is over, for their card (`Pointers`).
    let mut hovered = use_signal(|| None::<Uuid>);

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
    use_link_lookup(ed);
    // Arrows with where they go, worked out when the drawing changes: not
    // when it's only panned or zoomed.
    let edges = use_memo(move || {
        let doc = ed.doc.read();
        doc.edges.iter().map(|edge| (edge.clone(), doc.route(edge), doc.label_point(edge))).collect::<Vec<Routed>>()
    });

    let view = *ed.view.read();
    let editing = *ed.editing.read();
    let tool = *ed.tool.read();
    let overlay = *ed.overlay.read();
    let others = ed.others.read().clone();
    let (has_selection, single) = {
        let selected = ed.selected.read();
        let single = match selected.as_slice() {
            [only] => Some(*only),
            _ => None,
        };
        (!selected.is_empty(), single)
    };
    let zoom = view.zoom;
    let transform = format!("scale({zoom}) translate({} {})", -view.x, -view.y);
    let grid = GRID * 2.0 * zoom;
    let (idle, cursor) = {
        let gesture = ed.gesture.read();
        let cursor = match (&*gesture, tool) {
            (Some(Gesture::Pan { .. } | Gesture::Bend { .. } | Gesture::Rotate { .. } | Gesture::Pinch { .. }), _) => {
                "grabbing"
            }
            (Some(Gesture::Move { .. } | Gesture::Waypoint { .. }), _) => "move",
            (Some(Gesture::Connect { .. } | Gesture::Reconnect { .. }), _) => "crosshair",
            _ => *ed.cursor.read(),
        };
        (gesture.is_none(), cursor)
    };
    let grid_style = format!(
        "background-size: {grid}px {grid}px; background-position: {}px {}px; cursor: {cursor};",
        -view.x * zoom,
        -view.y * zoom,
    );

    // The selected shape's link, shown under it to follow.
    let link_chip = single.filter(|_| idle && editing.is_none()).and_then(|id| {
        let doc = ed.doc.read();
        let shape = doc.shape(id)?;
        let link = shape.link.clone()?;
        let (x, y, w, h) = shape.aabb();
        let below = if shape.kind.text_below() && !shape.text.is_empty() { 40.0 } else { 0.0 };
        let (sx, sy) = ed.to_stage((x + w / 2.0, y + h + below));
        Some((link, (sx, sy + 8.0)))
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
                    onpointermove: move |event| {
                        let client = event.client_coordinates();
                        let under = pointer_under(ed, (client.x, client.y));
                        if *hovered.peek() != under {
                            hovered.set(under);
                        }
                        ed.drag(event);
                    },
                    onpointerleave: move |_| {
                        if hovered.peek().is_some() {
                            hovered.set(None);
                        }
                    },
                    onpointerup: move |event| ed.release(event),
                    onpointercancel: move |event| ed.release(event),
                    oncontextmenu: move |event| {
                        event.prevent_default();
                        // A long press on a touch screen opens it too, after
                        // a drag has begun: that's not a drag.
                        ed.cancel_gesture();
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        match ed.hit(at) {
                            Hit::Shape(id) | Hit::Edge(id) if !ed.selected.peek().contains(&id) => {
                                let picked = ed.picking(id);
                                ed.select(picked);
                            }
                            Hit::Nothing => ed.select(Vec::new()),
                            _ => {}
                        }
                        let (left, top, _, _) = *ed.frame.peek();
                        ed.open(Some(Overlay::Menu((client.x - left, client.y - top))));
                    },
                    ondoubleclick: move |event| {
                        if !ed.can_edit {
                            return;
                        }
                        let client = event.client_coordinates();
                        let at = ed.to_canvas((client.x, client.y));
                        match ed.hit(at) {
                            Hit::Waypoint(edge, index) => ed.drop_waypoint(edge, index),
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
                        ShapesLayer { ed, editing }
                        EdgesLayer { edges, editing }
                        Marks { ed, zoom }
                        SelectionChrome { ed, edges, zoom }
                    }
                }
                if let Some(id) = editing {
                    TextBox { key: "{id}", ed }
                }
                Pointers { ed, others, hovered: hovered() }
                if let Some((link, at)) = link_chip {
                    LinkChip { ed, link, at }
                }
                StageHints { ed }
                match overlay {
                    Some(Overlay::Menu(at)) => rsx! { ContextMenu { ed, at } },
                    Some(Overlay::Help) => rsx! { HelpSheet { ed } },
                    _ => rsx! {},
                }
            }

            // The shapes and the style panel: apart on wide screens, docked
            // together along the bottom on phones (`diagrams.css`), where
            // a selection swaps the shapes for its actions, with the style
            // panel above them once asked for.
            if can_edit {
                div {
                    class: match (has_selection && editing.is_none(), *ed.styling.read()) {
                        (false, _) => "dg-dock",
                        (true, false) => "dg-dock dg-dock-selected",
                        (true, true) => "dg-dock dg-dock-selected dg-dock-styling",
                    },
                    Toolbar { ed }
                    if has_selection && editing.is_none() {
                        SelectionBar { ed }
                        StylePanel { ed }
                    }
                }
                match overlay {
                    Some(Overlay::Shapes) => rsx! { ShapesFlyout { ed } },
                    Some(Overlay::Import) => rsx! { ImportDialog { ed } },
                    _ => rsx! {},
                }
            }
            if can_edit && overlay == Some(Overlay::Link) {
                LinkEditor { ed }
            }
            if !compact {
                Minimap { ed }
            }
            ZoomBar { ed }
        }
    }
}

/// The shapes, but the text of the one being written in (`editing`).
#[component]
fn ShapesLayer(ed: Ed, editing: Option<Uuid>) -> Element {
    let doc = ed.doc.read();
    rsx! {
        for shape in doc.shapes.iter() {
            ShapeView { key: "{shape.id}", hide_text: editing == Some(shape.id), shape: shape.clone() }
        }
    }
}

/// The arrows, as routed (`edges`), but the label of the one being written
/// in (`editing`).
#[component]
fn EdgesLayer(edges: Memo<Vec<Routed>>, editing: Option<Uuid>) -> Element {
    let edges = edges.read();
    rsx! {
        for (edge, route, at) in edges.iter().cloned() {
            g { key: "{edge.id}", class: "dg-edge",
                EdgeLine { route, edge: edge.clone() }
                if editing != Some(edge.id) {
                    EdgeLabel { at, edge }
                }
            }
        }
    }
}

/// Marks on shapes: what has a link, and (for those who can change it)
/// what's locked.
#[component]
fn Marks(ed: Ed, zoom: f64) -> Element {
    let can_edit = ed.can_edit;
    let doc = ed.doc.read();
    rsx! {
        for shape in doc.shapes.iter().filter(|s| s.link.is_some() || (s.locked && can_edit)) {
            {
                let (x, y, w, _) = shape.aabb();
                let r = 7.0 / zoom;
                let (cx, cy) = (x + w - r * 0.3, y + r * 0.3);
                rsx! {
                    g { key: "mark-{shape.id}", class: "dg-mark",
                        circle { cx, cy, r, stroke_width: 1.0 / zoom }
                        text { x: cx, y: cy + 3.5 / zoom, font_size: 10.0 / zoom, text_anchor: "middle",
                            if shape.locked { "🔒" } else { "↗" }
                        }
                    }
                }
            }
        }
    }
}

/// What's selected and its handles, and what a drag draws: an arrow being
/// drawn or reconnected, the lines a moving shape lines up with, the
/// selection box.
#[component]
fn SelectionChrome(ed: Ed, edges: Memo<Vec<Routed>>, zoom: f64) -> Element {
    let can_edit = ed.can_edit;
    let doc = ed.doc.read();
    let selected = ed.selected.read();
    let gesture = ed.gesture.read();
    let editing = *ed.editing.read();
    let guides = ed.guides.read();
    let routed = edges.read();
    let handle = 8.0 / zoom;

    let single_shape = match selected.as_slice() {
        [only] => doc.shape(*only),
        _ => None,
    };
    let selected_shapes: Vec<&Shape> = doc.shapes.iter().filter(|shape| selected.contains(&shape.id)).collect();
    // Selected arrows, with where their bend handle sits and, for a
    // single straight one, its bends and the middles of its runs.
    let alone = selected.len() == 1;
    let selected_edges: Vec<SelectedEdge> = routed
        .iter()
        .filter(|(edge, ..)| selected.contains(&edge.id))
        .map(|(edge, route, _)| {
            let bend = doc.bend_point(edge).filter(|_| alone);
            let mids = if alone && edge.routing == Routing::Straight {
                route.windows(2).map(|p| ((p[0].0 + p[1].0) / 2.0, (p[0].1 + p[1].1) / 2.0)).collect()
            } else {
                Vec::new()
            };
            (edge.clone(), route.clone(), bend, mids)
        })
        .collect();
    // A group's outline, around all of it, when it's what's selected.
    let group_box = {
        let grouped: Vec<&&Shape> = selected_shapes.iter().filter(|s| s.group.is_some()).collect();
        (grouped.len() >= 2).then(|| {
            let boxes: Vec<_> = grouped.iter().map(|s| s.aabb()).collect();
            let x0 = boxes.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
            let y0 = boxes.iter().map(|b| b.1).fold(f64::INFINITY, f64::min);
            let x1 = boxes.iter().map(|b| b.0 + b.2).fold(f64::NEG_INFINITY, f64::max);
            let y1 = boxes.iter().map(|b| b.1 + b.3).fold(f64::NEG_INFINITY, f64::max);
            (x0, y0, x1 - x0, y1 - y0)
        })
    };

    // While drawing an arrow: from where to where, the shape it'd end on,
    // and that shape's sides it could be fixed to (the one it would be).
    let preview = match &*gesture {
        Some(Gesture::Connect { from, at, moved: true, .. }) => {
            let target = doc.shape_at(*at).filter(|shape| Some(shape.id) != from.shape).cloned();
            let source = from.shape.and_then(|id| doc.shape(id));
            let anchor = target.as_ref().and_then(|shape| anchor_near(shape, *at, zoom));
            let end = match (&target, anchor) {
                (Some(shape), Some(side)) => shape.anchor_point(side),
                (Some(shape), None) => shape.boundary_point(source.map_or((from.x, from.y), Shape::center)),
                _ => *at,
            };
            let start = match (source, from.anchor) {
                (Some(shape), Some(side)) => shape.anchor_point(side),
                (Some(shape), None) => shape.boundary_point(end),
                _ => (from.x, from.y),
            };
            Some((start, end, target, anchor))
        }
        _ => None,
    };
    let reconnect_target = match &*gesture {
        Some(Gesture::Reconnect { edge, start, .. }) => doc
            .edge(*edge)
            .map(|edge| if *start { &edge.from } else { &edge.to })
            .and_then(|end| end.shape.and_then(|id| doc.shape(id)).map(|shape| (shape.clone(), end.anchor))),
        _ => None,
    };
    let marquee = match &*gesture {
        Some(Gesture::Marquee { from, at, .. }) => {
            Some((from.0.min(at.0), from.1.min(at.1), (from.0 - at.0).abs(), (from.1 - at.1).abs()))
        }
        _ => None,
    };
    // The quick arrows, the rotate handle and the resize handles, on a
    // single shape that can be changed, while nothing else is going on.
    let handles_on = single_shape.filter(|s| can_edit && !s.locked && gesture.is_none() && editing.is_none());

    rsx! {
        if let Some((x, y, w, h)) = group_box {
            rect {
                class: "dg-group-box",
                x: x - 8.0 / zoom,
                y: y - 8.0 / zoom,
                width: w + 16.0 / zoom,
                height: h + 16.0 / zoom,
                stroke_width: 1.0 / zoom,
                stroke_dasharray: "{2.0 / zoom} {3.0 / zoom}",
            }
        }
        for shape in selected_shapes {
            {
                let (cx, cy) = shape.center();
                rsx! {
                    rect {
                        key: "sel-{shape.id}",
                        class: if shape.locked { "dg-selection dg-selection-locked" } else { "dg-selection" },
                        x: shape.x - 3.0 / zoom,
                        y: shape.y - 3.0 / zoom,
                        width: shape.w + 6.0 / zoom,
                        height: shape.h + 6.0 / zoom,
                        transform: if shape.rotation != 0.0 { Some(format!("rotate({} {cx} {cy})", shape.rotation)) } else { None },
                        stroke_width: 1.5 / zoom,
                        stroke_dasharray: "{4.0 / zoom} {3.0 / zoom}",
                    }
                }
            }
        }
        for (edge, route, bend, mids) in selected_edges {
            g { key: "sel-{edge.id}", class: "dg-chrome",
                EdgeLine { route: route.clone(), edge: edge.clone(), highlight: true }
                if can_edit {
                    circle { class: "dg-handle", cx: route[0].0, cy: route[0].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                    circle { class: "dg-handle", cx: route[route.len() - 1].0, cy: route[route.len() - 1].1, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                    if let Some((x, y)) = bend {
                        circle { class: "dg-handle dg-bend", cx: x, cy: y, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                    }
                    for (i, (x, y)) in edge.points.iter().copied().enumerate() {
                        circle { key: "wp-{i}", class: "dg-handle dg-bend", cx: x, cy: y, r: 4.5 / zoom, stroke_width: 1.5 / zoom }
                    }
                    for (i, (x, y)) in mids.into_iter().enumerate() {
                        circle { key: "mid-{i}", class: "dg-handle dg-midpoint", cx: x, cy: y, r: 3.5 / zoom, stroke_width: 1.0 / zoom }
                    }
                }
            }
        }
        if let Some(shape) = handles_on {
            for side in quick_sides(&doc, shape, zoom) {
                {
                    let (at, dir) = quick_arrow(shape, side, ARROW_GAP / zoom);
                    rsx! { polygon { key: "arrow-{side:?}", class: "dg-quick", points: triangle(at, dir, 7.0 / zoom) } }
                }
            }
            {
                let (rx, ry) = rotate_handle(shape, zoom);
                let (tx, ty) = shape.to_world((shape.x + shape.w, shape.y));
                rsx! {
                    line { class: "dg-rotate-stem", x1: tx, y1: ty, x2: rx, y2: ry, stroke_width: 1.0 / zoom }
                    circle { class: "dg-handle dg-rotate", cx: rx, cy: ry, r: 5.0 / zoom, stroke_width: 1.5 / zoom }
                }
            }
            for h in Handle::ALL {
                {
                    let (hx, hy) = handle_at(shape, h);
                    rsx! {
                        rect {
                            key: "handle-{h:?}",
                            class: "dg-handle",
                            x: hx - handle / 2.0,
                            y: hy - handle / 2.0,
                            width: handle,
                            height: handle,
                            stroke_width: 1.5 / zoom,
                        }
                    }
                }
            }
        }
        if let Some((start, end, target, anchor)) = preview {
            if let Some(target) = target {
                AnchorDots { shape: target, on: anchor, zoom }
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
        if let Some((target, anchor)) = reconnect_target {
            AnchorDots { shape: target, on: anchor, zoom }
        }
        for (i, guide) in guides.iter().copied().enumerate() {
            if guide.vertical {
                line { key: "guide-{i}", class: "dg-guide", x1: guide.at, y1: guide.from, x2: guide.at, y2: guide.to, stroke_width: 1.0 / zoom }
            } else {
                line { key: "guide-{i}", class: "dg-guide", x1: guide.from, y1: guide.at, x2: guide.to, y2: guide.at, stroke_width: 1.0 / zoom }
            }
        }
        if let Some((x, y, w, h)) = marquee {
            rect { class: "dg-marquee", x, y, width: w, height: h, stroke_width: 1.0 / zoom }
        }
    }
}

/// The box to type in, over what's being written in (`ed.editing`): a
/// shape's text box, or an arrow's label. It's the Markdown editor pages
/// have (`LiveEditor`), so what's typed shows as it will in the box:
/// equations set, bold bold, the marks out of sight but where the cursor
/// is.
///
/// The editor keeps the text; `draft` follows it, and it's put in place
/// when focus leaves (Escape, Ctrl+Enter, a click elsewhere). Keyed by the
/// parent on what's written in, so writing in something else starts a new
/// box.
#[component]
fn TextBox(ed: Ed) -> Element {
    // What it opened with: the editor's own from then on (it starts over
    // if its `source` changes).
    let opened = use_hook(|| ed.draft.peek().clone());
    let id = format!("dg-text-{}", ed.uid);
    // All of it selected once it's in, as a box to type over.
    use_hook({
        let id = id.clone();
        move || {
            let _ = document::eval(SELECT_ALL_JS).send(id);
        }
    });
    let Some(editing) = *ed.editing.read() else {
        return rsx! {};
    };
    let view = *ed.view.read();
    let zoom = view.zoom;
    let placed = {
        let doc = ed.doc.read();
        if let Some(shape) = doc.shape(editing) {
            let (x, y, w, h) = text_box(shape);
            let (h, y) = if shape.kind == ShapeKind::Container { (h.max(30.0), y) } else { (h, y) };
            let (align, valign) = shape.text_align();
            Some((
                ((x - view.x) * zoom, (y - view.y) * zoom, w * zoom, h * zoom),
                shape.text_size.px() as f64 * zoom,
                align,
                valign,
            ))
        } else {
            doc.edge(editing).map(|edge| {
                let (x, y) = doc.label_point(edge);
                let (w, h) = (180.0 * zoom, 60.0 * zoom);
                (
                    ((x - view.x) * zoom - w / 2.0, (y - view.y) * zoom - h / 2.0, w, h),
                    TextSize::Small.px() as f64 * zoom,
                    Align::Center,
                    VAlign::Middle,
                )
            })
        }
    };
    let Some(((left, top, width, height), size, align, valign)) = placed else {
        return rsx! {};
    };
    let style = format!(
        "left: {left}px; top: {top}px; width: {width}px; height: {height}px; --le-size: {size}px; justify-content: {}; text-align: {};",
        match valign {
            VAlign::Top => "flex-start",
            // Safe: once it's full, it scrolls from the top.
            VAlign::Middle => "safe center",
            VAlign::Bottom => "safe flex-end",
        },
        align.slug(),
    );
    rsx! {
        div {
            class: "dg-text-input",
            style,
            "aria-label": "Text",
            // The canvas's keys and wheel aren't for the text.
            onkeydown: move |event| {
                event.stop_propagation();
                let modifiers = event.modifiers();
                // The editor sends what's been typed first (and Escape
                // leaves it itself).
                if event.key() == Key::Named(NamedKey::Enter) && (modifiers.ctrl() || modifiers.meta()) {
                    document::eval(BLUR_JS);
                }
            },
            onkeyup: move |event| event.stop_propagation(),
            onwheel: move |event| event.stop_propagation(),
            onpointerdown: move |event| event.stop_propagation(),
            LiveEditor {
                id,
                source: opened.clone(),
                editable: true,
                autofocus: true,
                empty: "Type '/' for equations and more",
                on_change: move |text: String| {
                    let mut draft = ed.draft;
                    draft.set(text);
                },
                on_leave: move |_| ed.finish_text(),
            }
        }
    }
}

/// Leaves the box being written in: the editor sends its last typing, then
/// says it's been left (`TextBox`).
const BLUR_JS: &str = "document.activeElement?.blur()";

/// Selects all the text in the box's editor (whose id it's sent) once it
/// has focus (`autofocus`, when it's drawn); gives up after a few seconds.
const SELECT_ALL_JS: &str = r#"
const id = await dioxus.recv();
for (let i = 0; i < 100; i++) {
  const root = document.getElementById(id);
  if (!root) return;
  if (root.querySelector('.cm-content')?.contains(document.activeElement)) {
    document.execCommand('selectAll');
    return;
  }
  await new Promise((done) => setTimeout(done, 30));
}
"#;

/// What the stage says over the drawing: how to start on an empty one,
/// the way back when nothing drawn is on screen, and what went wrong
/// (`ed.notice`).
#[component]
fn StageHints(ed: Ed) -> Element {
    let can_edit = ed.can_edit;
    let (empty, drawn) = {
        let doc = ed.doc.read();
        (doc.shapes.is_empty() && doc.edges.is_empty(), doc.bounds())
    };
    // Wandered off: nothing drawn is on screen.
    let lost = match (drawn, seen(*ed.view.read(), *ed.frame.read())) {
        (Some(drawn), Some(seen)) => !overlaps(drawn, seen),
        _ => false,
    };
    let idle = ed.gesture.read().is_none();
    let notice = ed.notice.read().clone();
    rsx! {
        if empty && can_edit {
            div { class: "dg-hint",
                p { class: "for-mouse", "Pick a shape from the toolbar, or double-click to add a box." }
                p { class: "for-touch", "Pick a shape from the toolbar." }
                p { "Select a shape, then drag a blue arrow to connect it." }
                p { class: "for-mouse", "Drag to move around, Shift-drag to select. Press ? for shortcuts." }
                p { class: "for-touch", "Drag to move around, pinch to zoom." }
            }
        }
        if empty && !can_edit {
            div { class: "dg-hint", p { "Nothing's been drawn here yet." } }
        }
        if lost && idle {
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
        if let Some(text) = notice {
            div { class: "dg-notice", role: "alert", onpointerdown: move |event| event.stop_propagation(),
                span { "{text}" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| {
                        let mut notice = ed.notice;
                        notice.set(None);
                    },
                    "Dismiss"
                }
            }
        }
    }
}

/// The middles of a shape's sides, where an arrow being drawn can be fixed:
/// the one it would be (`on`) stands out.
#[component]
fn AnchorDots(shape: Shape, on: Option<Side>, zoom: f64) -> Element {
    rsx! {
        rect {
            class: "dg-target",
            x: shape.x - 4.0 / zoom,
            y: shape.y - 4.0 / zoom,
            width: shape.w + 8.0 / zoom,
            height: shape.h + 8.0 / zoom,
            transform: if shape.rotation != 0.0 { Some(format!("rotate({} {} {})", shape.rotation, shape.center().0, shape.center().1)) } else { None },
            stroke_width: 2.0 / zoom,
        }
        for side in Side::ALL {
            {
                let (x, y) = shape.anchor_point(side);
                rsx! {
                    circle {
                        key: "{side:?}",
                        class: if on == Some(side) { "dg-anchor dg-anchor-on" } else { "dg-anchor" },
                        cx: x,
                        cy: y,
                        r: if on == Some(side) { 6.0 / zoom } else { 4.0 / zoom },
                        stroke_width: 1.5 / zoom,
                    }
                }
            }
        }
    }
}
