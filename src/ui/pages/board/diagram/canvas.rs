//! Drawing a diagram as SVG: each shape and arrow, the same in the editor
//! and in the space's thumbnails. Only looks; what happens on a click is
//! the editor's (`editor.rs`), which passes handlers in.

use dioxus::prelude::*;
use crate::models::diagram::{Arrow, DiagramDoc, Edge, Shape, ShapeKind};

/// A sticky note's yellow, unless it's filled otherwise.
pub const NOTE_FILL: &str = "#fff1a8";
/// Text on a colored fill, which stays dark in both themes.
const INK: &str = "#1f2328";

/// The colors the style panel offers: fills (light, so dark text reads on
/// them) and lines.
pub const FILLS: &[&str] = &["#ffffff", "#f1f3f5", "#dbe9fb", "#d7f2df", "#fff1a8", "#ffe3c2", "#ffd9d9", "#ead9fb"];
pub const STROKES: &[&str] = &["#1f2328", "#6a737d", "#1c6fd1", "#1f9447", "#c98a00", "#e06c00", "#d03030", "#7b3fc4"];

pub fn fill_of(shape: &Shape) -> String {
    match (&shape.fill, shape.kind) {
        (Some(fill), _) => fill.clone(),
        (None, ShapeKind::Note) => NOTE_FILL.into(),
        (None, ShapeKind::Text) => "transparent".into(),
        (None, _) => "var(--surface)".into(),
    }
}

pub fn stroke_of(color: &Option<String>) -> String {
    color.clone().unwrap_or_else(|| "var(--text)".into())
}

/// The text's color: the line color if one's picked, dark on a colored
/// fill, the theme's otherwise.
fn ink_of(shape: &Shape) -> String {
    match (&shape.stroke, &shape.fill, shape.kind) {
        (Some(stroke), _, _) => stroke.clone(),
        (None, Some(_), _) | (None, None, ShapeKind::Note) => INK.into(),
        (None, None, _) => "var(--text)".into(),
    }
}

/// `x,y x,y …`, for a polygon or polyline.
fn points(list: &[(f64, f64)]) -> String {
    list.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect::<Vec<_>>().join(" ")
}

/// A shape's outline, filled.
#[component]
pub fn ShapeOutline(shape: Shape) -> Element {
    let (x, y, w, h) = (shape.x, shape.y, shape.w, shape.h);
    let fill = fill_of(&shape);
    let stroke = if shape.kind == ShapeKind::Text { "transparent".to_owned() } else { stroke_of(&shape.stroke) };
    match shape.kind {
        ShapeKind::Rect | ShapeKind::Text => rsx! {
            rect { x, y, width: w, height: h, fill, stroke }
        },
        ShapeKind::Rounded => {
            let r = (h / 4.0).min(w / 4.0).min(14.0);
            rsx! { rect { x, y, width: w, height: h, rx: r, fill, stroke } }
        }
        ShapeKind::Ellipse => rsx! {
            ellipse { cx: x + w / 2.0, cy: y + h / 2.0, rx: w / 2.0, ry: h / 2.0, fill, stroke }
        },
        ShapeKind::Diamond => {
            let corners = points(&[(x + w / 2.0, y), (x + w, y + h / 2.0), (x + w / 2.0, y + h), (x, y + h / 2.0)]);
            rsx! { polygon { points: corners, fill, stroke } }
        }
        ShapeKind::Parallelogram => {
            let skew = (w * 0.2).min(h * 0.6);
            let corners = points(&[(x + skew, y), (x + w, y), (x + w - skew, y + h), (x, y + h)]);
            rsx! { polygon { points: corners, fill, stroke } }
        }
        ShapeKind::Cylinder => {
            let ry = (h * 0.12).min(14.0);
            let rx = w / 2.0;
            let body = format!(
                "M{x},{top} A{rx},{ry} 0 0 0 {right},{top} V{bottom} A{rx},{ry} 0 0 1 {x},{bottom} Z",
                top = y + ry,
                right = x + w,
                bottom = y + h - ry,
            );
            rsx! {
                path { d: body, fill: fill.clone(), stroke: stroke.clone() }
                ellipse { cx: x + rx, cy: y + ry, rx, ry, fill, stroke }
            }
        }
        ShapeKind::Note => {
            let fold = (w.min(h) * 0.18).min(18.0);
            let corners = points(&[(x, y), (x + w - fold, y), (x + w, y + fold), (x + w, y + h), (x, y + h)]);
            let flap = points(&[(x + w - fold, y), (x + w - fold, y + fold), (x + w, y + fold)]);
            rsx! {
                polygon { points: corners, fill, stroke: stroke.clone() }
                polyline { points: flap, fill: "none", stroke }
            }
        }
    }
}

/// A shape's text, wrapped to fit it.
#[component]
pub fn ShapeText(shape: Shape) -> Element {
    if shape.text.is_empty() {
        return rsx! {};
    }
    // Clear of the cylinder's lid and the parallelogram's slant.
    let (pad_x, pad_top) = match shape.kind {
        ShapeKind::Parallelogram => ((shape.w * 0.2).min(shape.h * 0.6) / 2.0, 0.0),
        ShapeKind::Cylinder => (0.0, (shape.h * 0.12).min(14.0) * 2.0),
        ShapeKind::Diamond => (shape.w * 0.15, 0.0),
        _ => (0.0, 0.0),
    };
    let style = format!(
        "color: {}; font-size: {}px; font-weight: {};",
        ink_of(&shape),
        shape.text_size.px(),
        if shape.bold { 600 } else { 400 },
    );
    rsx! {
        foreignObject {
            class: "dg-text-box",
            x: shape.x + pad_x,
            y: shape.y + pad_top,
            width: (shape.w - 2.0 * pad_x).max(1.0),
            height: (shape.h - pad_top).max(1.0),
            div { class: if shape.kind == ShapeKind::Note { "dg-text dg-text-top" } else { "dg-text" }, style, "{shape.text}" }
        }
    }
}

/// An arrow's line and heads, along `route` (`DiagramDoc::route`).
#[component]
pub fn EdgeLine(route: Vec<(f64, f64)>, edge: Edge, #[props(default)] highlight: bool) -> Element {
    let stroke = if highlight { "var(--accent)".to_owned() } else { stroke_of(&edge.stroke) };
    let dash = if edge.dashed { "6 5" } else { "none" };
    let n = route.len();
    let head_at_end = n >= 2 && edge.arrow != Arrow::None;
    let head_at_start = n >= 2 && edge.arrow == Arrow::Both;
    let (line_color, end_color) = (stroke.clone(), stroke.clone());
    rsx! {
        polyline {
            points: points(&route),
            fill: "none",
            stroke: line_color,
            stroke_width: if highlight { "2.5" } else { "1.5" },
            stroke_dasharray: dash,
            stroke_linejoin: "round",
        }
        if head_at_end {
            polygon { points: points(&head(route[n - 2], route[n - 1])), fill: end_color, stroke: "none" }
        }
        if head_at_start {
            polygon { points: points(&head(route[1], route[0])), fill: stroke, stroke: "none" }
        }
    }
}

/// An arrowhead pointing from `from` to its tip at `to`.
fn head(from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (ux, uy) = (dx / length, dy / length);
    let (back, half) = (11.0, 5.0);
    let base = (to.0 - ux * back, to.1 - uy * back);
    vec![to, (base.0 - uy * half, base.1 + ux * half), (base.0 + uy * half, base.1 - ux * half)]
}

/// An arrow's label at `at` (`DiagramDoc::label_point`), on a patch of
/// background so it reads over the line.
#[component]
pub fn EdgeLabel(at: (f64, f64), edge: Edge) -> Element {
    if edge.label.is_empty() {
        return rsx! {};
    }
    let (x, y) = at;
    let (w, h) = (220.0, 120.0);
    let color = edge.stroke.clone().unwrap_or_else(|| "var(--text)".into());
    rsx! {
        foreignObject { class: "dg-edge-label", x: x - w / 2.0, y: y - h / 2.0, width: w, height: h,
            div { class: "dg-edge-label-box",
                span { style: "color: {color};", "{edge.label}" }
            }
        }
    }
}

/// An arrow, the points its line goes through, and where its label sits.
pub type Routed = (Edge, Vec<(f64, f64)>, (f64, f64));

/// A whole diagram, fitted into its box, for thumbnails: no handles, no
/// clicks.
#[component]
pub fn DiagramThumb(doc: DiagramDoc) -> Element {
    let Some((x, y, w, h)) = doc.bounds() else {
        return rsx! { div { class: "dg-thumb dg-thumb-empty", "Empty" } };
    };
    let pad = 20.0;
    let view_box = format!("{} {} {} {}", x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad);
    let edges: Vec<Routed> =
        doc.edges.iter().map(|edge| (edge.clone(), doc.route(edge), doc.label_point(edge))).collect();
    rsx! {
        svg { class: "dg-thumb", view_box, preserve_aspect_ratio: "xMidYMid meet", "aria-hidden": "true",
            for shape in doc.shapes.iter().cloned() {
                g { key: "{shape.id}", class: "dg-shape",
                    ShapeOutline { shape: shape.clone() }
                    ShapeText { shape }
                }
            }
            for (edge, route, at) in edges {
                g { key: "{edge.id}",
                    EdgeLine { route, edge: edge.clone() }
                    EdgeLabel { at, edge }
                }
            }
        }
    }
}
