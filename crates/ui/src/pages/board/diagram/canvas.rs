//! Drawing a diagram as SVG: each shape and arrow, the same in the editor
//! and in the space's thumbnails. Only looks; what happens on a click is
//! the editor's (`editor/`), which passes handlers in.

use dioxus::prelude::*;
use models::diagram::{Align, DiagramDoc, Edge, Head, Pt, Shape, ShapeKind, VAlign, head_scale, head_trim, outline};

use super::icons;

/// A sticky note's yellow, unless it's filled otherwise.
pub const NOTE_FILL: &str = "#fff1a8";
/// Text on a colored fill, which stays dark in both themes.
const INK: &str = "#1f2328";
/// What's behind the drawing, for hollow arrowheads to hide the line under
/// them.
const PAPER: &str = "var(--layer)";
/// How tall a container's title bar is.
pub const HEADER: f64 = 28.0;

/// The colors the style panel offers: fills (light, so dark text reads on
/// them) and lines.
pub const FILLS: &[&str] = &["#ffffff", "#f1f3f5", "#dbe9fb", "#d7f2df", "#fff1a8", "#ffe3c2", "#ffd9d9", "#ead9fb"];
pub const STROKES: &[&str] = &["#1f2328", "#6a737d", "#1c6fd1", "#1f9447", "#c98a00", "#e06c00", "#d03030", "#7b3fc4"];

pub fn fill_of(shape: &Shape) -> String {
    match (&shape.fill, shape.kind) {
        (Some(fill), _) => fill.clone(),
        (None, ShapeKind::Note) => NOTE_FILL.into(),
        (None, ShapeKind::Text | ShapeKind::Icon | ShapeKind::Image | ShapeKind::Actor) => "transparent".into(),
        (None, ShapeKind::Container) => "color-mix(in srgb, var(--surface) 55%, transparent)".into(),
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
        (None, Some(_), kind) if !kind.text_below() => INK.into(),
        (None, None, ShapeKind::Note) => INK.into(),
        _ => "var(--text)".into(),
    }
}

/// `x,y x,y …`, for a polygon or polyline.
fn points(list: &[Pt]) -> String {
    list.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect::<Vec<_>>().join(" ")
}

/// A shape, turned as it is, with its text unless it's being written in.
#[component]
pub fn ShapeView(shape: Shape, #[props(default)] hide_text: bool) -> Element {
    let (cx, cy) = shape.center();
    let transform = (shape.rotation != 0.0).then(|| format!("rotate({} {cx} {cy})", shape.rotation));
    rsx! {
        g { class: "dg-shape", transform,
            ShapeOutline { shape: shape.clone() }
            if !hide_text {
                ShapeText { shape }
            }
        }
    }
}

/// A shape's outline, filled, upright (`ShapeView` turns it).
#[component]
pub fn ShapeOutline(shape: Shape) -> Element {
    let (x, y, w, h) = (shape.x, shape.y, shape.w, shape.h);
    let fill = fill_of(&shape);
    let stroke = if shape.kind == ShapeKind::Text { "transparent".to_owned() } else { stroke_of(&shape.stroke) };
    let sw = shape.width.px();
    let dash = if shape.dashed { format!("{} {}", sw * 4.0, sw * 3.0) } else { "none".to_owned() };
    if let Some(corners) = outline(shape.kind, w, h) {
        let corners: Vec<Pt> = corners.iter().map(|(cx, cy)| (x + cx, y + cy)).collect();
        return rsx! {
            polygon { points: points(&corners), fill, stroke, stroke_width: sw, stroke_dasharray: dash, stroke_linejoin: "round" }
        };
    }
    match shape.kind {
        ShapeKind::Rounded => {
            let r = (h / 4.0).min(w / 4.0).min(14.0);
            rsx! { rect { x, y, width: w, height: h, rx: r, fill, stroke, stroke_width: sw, stroke_dasharray: dash } }
        }
        ShapeKind::Ellipse => rsx! {
            ellipse { cx: x + w / 2.0, cy: y + h / 2.0, rx: w / 2.0, ry: h / 2.0, fill, stroke, stroke_width: sw, stroke_dasharray: dash }
        },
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
                path { d: body, fill: fill.clone(), stroke: stroke.clone(), stroke_width: sw, stroke_dasharray: dash.clone() }
                ellipse { cx: x + rx, cy: y + ry, rx, ry, fill, stroke, stroke_width: sw, stroke_dasharray: dash }
            }
        }
        ShapeKind::Note => {
            let fold = (w.min(h) * 0.18).min(18.0);
            let corners = points(&[(x, y), (x + w - fold, y), (x + w, y + fold), (x + w, y + h), (x, y + h)]);
            let flap = points(&[(x + w - fold, y), (x + w - fold, y + fold), (x + w, y + fold)]);
            rsx! {
                polygon { points: corners, fill, stroke: stroke.clone(), stroke_width: sw, stroke_dasharray: dash }
                polyline { points: flap, fill: "none", stroke, stroke_width: sw }
            }
        }
        ShapeKind::Document => {
            let a = (h * 0.12).min(12.0);
            let d = format!(
                "M{x},{y} H{r} V{b} C{c1},{b3} {c2},{ba} {x},{b} Z",
                r = x + w,
                b = y + h - a,
                c1 = x + w * 0.75,
                b3 = y + h - a * 3.0,
                c2 = x + w * 0.25,
                ba = y + h + a,
            );
            rsx! { path { d, fill, stroke, stroke_width: sw, stroke_dasharray: dash, stroke_linejoin: "round" } }
        }
        ShapeKind::Cloud => {
            // Drawn on a 100 by 60 box and stretched to fit; the line stays
            // its width.
            let transform = format!("translate({x} {y}) scale({} {})", w / 100.0, h / 60.0);
            rsx! {
                path {
                    d: "M25 56C10 56 2 46 6 36 0 26 10 13 22 17 26 5 44 1 54 11 62 3 80 5 82 19 96 19 100 33 94 41 100 53 88 59 78 56Z",
                    transform,
                    fill,
                    stroke,
                    stroke_width: sw,
                    stroke_dasharray: dash,
                    vector_effect: "non-scaling-stroke",
                }
            }
        }
        ShapeKind::Actor => {
            let cx = x + w / 2.0;
            let r = (w.min(h) * 0.22).min(h * 0.14);
            let neck = y + r * 2.0;
            let hips = y + h * 0.62;
            let arms = y + h * 0.36;
            let limbs = format!(
                "M{cx},{neck} V{hips} M{x},{arms} H{right} M{cx},{hips} L{x},{bottom} M{cx},{hips} L{right},{bottom}",
                right = x + w,
                bottom = y + h,
            );
            rsx! {
                circle { cx, cy: y + r, r, fill: if shape.fill.is_some() { fill.clone() } else { "var(--surface)".to_owned() }, stroke: stroke.clone(), stroke_width: sw }
                path { d: limbs, fill: "none", stroke, stroke_width: sw, stroke_linecap: "round" }
            }
        }
        ShapeKind::Container => rsx! {
            rect { x, y, width: w, height: h, rx: 4, fill, stroke: stroke.clone(), stroke_width: sw, stroke_dasharray: dash }
            rect { x, y, width: w, height: HEADER.min(h), rx: 4, fill: stroke.clone(), fill_opacity: 0.08, stroke: "none" }
            line { x1: x, y1: y + HEADER.min(h), x2: x + w, y2: y + HEADER.min(h), stroke, stroke_width: sw, stroke_opacity: 0.5 }
        },
        ShapeKind::Icon => {
            let side = w.min(h);
            let (ix, iy) = (x + (w - side) / 2.0, y + (h - side) / 2.0);
            let transform = format!("translate({ix} {iy}) scale({})", side / 20.0);
            let name = shape.src.clone().unwrap_or_default();
            rsx! {
                if shape.fill.is_some() {
                    rect { x, y, width: w, height: h, rx: 8, fill: fill.clone(), stroke: "none" }
                }
                g { transform, fill: "none", stroke, stroke_width: 1.5, stroke_linecap: "round", stroke_linejoin: "round",
                    for d in icons::paths(&name) {
                        path { d: *d }
                    }
                }
            }
        }
        ShapeKind::Image => {
            let href = shape.src.clone().unwrap_or_default();
            rsx! {
                image { href, x, y, width: w, height: h, preserve_aspect_ratio: "xMidYMid meet" }
                if shape.stroke.is_some() || shape.dashed {
                    rect { x, y, width: w, height: h, fill: "none", stroke, stroke_width: sw, stroke_dasharray: dash }
                }
            }
        }
        // Rectangles, and text (with no outline).
        _ => rsx! {
            rect { x, y, width: w, height: h, fill, stroke, stroke_width: sw, stroke_dasharray: dash }
        },
    }
}

/// A shape's text, wrapped to fit it, where its alignment puts it: under
/// a person or an icon, in a container's title bar.
#[component]
pub fn ShapeText(shape: Shape) -> Element {
    if shape.text.is_empty() {
        return rsx! {};
    }
    let (x, y, w, h) = text_box(&shape);
    let (align, valign) = shape.text_align();
    let style = format!(
        "color: {}; font-size: {}px; font-weight: {}; justify-content: {}; align-items: {}; text-align: {};",
        ink_of(&shape),
        shape.text_size.px(),
        if shape.bold || shape.kind == ShapeKind::Container { 600 } else { 400 },
        match align {
            Align::Left => "flex-start",
            Align::Center => "center",
            Align::Right => "flex-end",
        },
        match valign {
            VAlign::Top => "flex-start",
            VAlign::Middle => "center",
            VAlign::Bottom => "flex-end",
        },
        align.slug(),
    );
    let class = match shape.kind {
        ShapeKind::Note => "dg-text dg-text-roomy",
        ShapeKind::Container => "dg-text dg-text-header",
        _ => "dg-text",
    };
    rsx! {
        foreignObject { class: "dg-text-box", x, y, width: w.max(1.0), height: h.max(1.0),
            div { class, style,
                RichText { text: shape.text }
            }
        }
    }
}

/// A shape's text or an arrow's label as Markdown
/// (`markdown::to_diagram_html`): its equations set by KaTeX once they show
/// (`components::markdown::start_markdown`). Its own component, so moving
/// or resizing the shape doesn't render the text again.
#[component]
pub fn RichText(text: String) -> Element {
    let html = markdown::to_diagram_html(&text);
    rsx! {
        div { class: "dg-md", dangerous_inner_html: html }
    }
}

/// Where a shape's text goes, upright: clear of a cylinder's lid and the
/// slants of the others, under a person or an icon, in a container's title
/// bar. The editor's box to type in goes there too.
pub fn text_box(shape: &Shape) -> (f64, f64, f64, f64) {
    let (x, y, w, h) = (shape.x, shape.y, shape.w, shape.h);
    match shape.kind {
        ShapeKind::Actor | ShapeKind::Icon => (x - 50.0, y + h + 2.0, w + 100.0, 44.0),
        ShapeKind::Container => (x, y, w, HEADER.min(h)),
        ShapeKind::Parallelogram => {
            let pad = (w * 0.2).min(h * 0.6) / 2.0;
            (x + pad, y, w - 2.0 * pad, h)
        }
        ShapeKind::Hexagon => {
            let pad = (w * 0.2).min(h * 0.5) / 2.0;
            (x + pad, y, w - 2.0 * pad, h)
        }
        ShapeKind::Cylinder => {
            let lid = (h * 0.12).min(14.0) * 2.0;
            (x, y + lid, w, h - lid)
        }
        ShapeKind::Diamond => (x + w * 0.15, y, w * 0.7, h),
        ShapeKind::Triangle => (x + w * 0.2, y + h * 0.35, w * 0.6, h * 0.65),
        ShapeKind::Document => (x, y, w, h - (h * 0.12).min(12.0)),
        ShapeKind::Cloud => (x + w * 0.1, y + h * 0.15, w * 0.8, h * 0.75),
        _ => (x, y, w, h),
    }
}

/// Whether `p` is on the text written under a shape (an icon's, an
/// actor's), which counts as the shape for clicks.
pub fn on_text_below(shape: &Shape, p: Pt) -> bool {
    if !shape.kind.text_below() || shape.text.trim().is_empty() {
        return false;
    }
    let (x, y, w, h) = text_box(shape);
    let (px, py) = shape.to_local(p);
    px >= x && px <= x + w && py >= y && py <= y + h
}

/// The point `distance` back from the end of a line through `route`.
fn back_from_end(route: &[Pt], distance: f64) -> Pt {
    let mut left = distance;
    for pair in route.windows(2).rev() {
        let (a, b) = (pair[0], pair[1]);
        let length = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if length >= left && length > 0.0 {
            let t = left / length;
            return (b.0 + (a.0 - b.0) * t, b.1 + (a.1 - b.1) * t);
        }
        left -= length;
    }
    route[0]
}

/// `route` with `distance` taken off its end, along the line.
fn trimmed(route: &[Pt], distance: f64) -> Vec<Pt> {
    if distance <= 0.0 || route.len() < 2 {
        return route.to_vec();
    }
    let mut out = route.to_vec();
    let mut left = distance;
    while out.len() >= 2 {
        let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
        let length = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if length > left {
            let t = left / length;
            let last = out.len() - 1;
            out[last] = (b.0 + (a.0 - b.0) * t, b.1 + (a.1 - b.1) * t);
            return out;
        }
        left -= length;
        out.pop();
    }
    route[..1].iter().chain(route[..1].iter()).copied().collect()
}

/// An arrow's line and heads, along `route` (`DiagramDoc::route`).
#[component]
pub fn EdgeLine(route: Vec<Pt>, edge: Edge, #[props(default)] highlight: bool) -> Element {
    let color = if highlight { "var(--accent)".to_owned() } else { stroke_of(&edge.stroke) };
    let width = edge.width.px();
    let dash =
        if edge.dashed { format!("{} {}", 4.0 * width.max(1.5), 3.3 * width.max(1.5)) } else { "none".to_owned() };
    if route.len() < 2 {
        return rsx! {};
    }
    // Pointing the heads by a little way back, so a curve's heads follow
    // its bend rather than its last tiny step.
    let end_tip = route[route.len() - 1];
    let end_from = back_from_end(&route, 10.0);
    let reversed: Vec<Pt> = route.iter().rev().copied().collect();
    let start_tip = route[0];
    let start_from = back_from_end(&reversed, 10.0);
    let line = trimmed(&route, head_trim(edge.end_head, width));
    let line: Vec<Pt> = trimmed(&line.into_iter().rev().collect::<Vec<_>>(), head_trim(edge.start_head, width))
        .into_iter()
        .rev()
        .collect();
    // Each its own: rsx evaluates components' props before attributes.
    let (end_color, start_color) = (color.clone(), color.clone());
    rsx! {
        polyline {
            points: points(&line),
            fill: "none",
            stroke: color,
            stroke_width: if highlight { width + 1.0 } else { width },
            stroke_dasharray: dash,
            stroke_linejoin: "round",
        }
        HeadMark { head: edge.end_head, tip: end_tip, from: end_from, color: end_color, width }
        HeadMark { head: edge.start_head, tip: start_tip, from: start_from, color: start_color, width }
    }
}

/// What's drawn at an arrow's end at `tip`, coming from `from`.
#[component]
fn HeadMark(head: Head, tip: Pt, from: Pt, color: String, width: f64) -> Element {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let length = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (ux, uy) = (dx / length, dy / length);
    let s = head_scale(width);
    // A point `back` behind the tip and `side` to its left.
    let at = |back: f64, side: f64| (tip.0 - ux * back * s - uy * side * s, tip.1 - uy * back * s + ux * side * s);
    let bar = |back: f64| points(&[at(back, 6.0), at(back, -6.0)]);
    let crow = points(&[at(0.0, 6.5), at(12.0, 0.0), at(0.0, -6.5)]);
    let crow_mid = points(&[at(12.0, 0.0), tip]);
    let lw = width.min(2.5);
    match head {
        Head::None => rsx! {},
        Head::Arrow => {
            rsx! { polygon { points: points(&[tip, at(11.0, 5.0), at(11.0, -5.0)]), fill: color, stroke: "none" } }
        }
        Head::Open => rsx! {
            polyline { points: points(&[at(10.0, 5.5), tip, at(10.0, -5.5)]), fill: "none", stroke: color, stroke_width: lw, stroke_linejoin: "round", stroke_linecap: "round" }
        },
        Head::Triangle => rsx! {
            polygon { points: points(&[tip, at(13.0, 7.0), at(13.0, -7.0)]), fill: PAPER, stroke: color, stroke_width: lw, stroke_linejoin: "round" }
        },
        Head::Diamond | Head::DiamondOpen => {
            let fill = if head == Head::Diamond { color.clone() } else { PAPER.to_owned() };
            rsx! { polygon { points: points(&[tip, at(8.0, 5.0), at(16.0, 0.0), at(8.0, -5.0)]), fill, stroke: color, stroke_width: lw, stroke_linejoin: "round" } }
        }
        Head::Circle => {
            let (cx, cy) = at(5.0, 0.0);
            rsx! { circle { cx, cy, r: 4.5 * s, fill: color, stroke: "none" } }
        }
        Head::OnlyOne => rsx! {
            polyline { points: bar(6.0), fill: "none", stroke: color.clone(), stroke_width: lw }
            polyline { points: bar(11.0), fill: "none", stroke: color, stroke_width: lw }
        },
        Head::ZeroOne => {
            let (cx, cy) = at(16.0, 0.0);
            rsx! {
                polyline { points: bar(6.0), fill: "none", stroke: color.clone(), stroke_width: lw }
                circle { cx, cy, r: 4.0 * s, fill: PAPER, stroke: color, stroke_width: lw }
            }
        }
        Head::Many | Head::OneMany | Head::ZeroMany => {
            let (cx, cy) = at(20.0, 0.0);
            rsx! {
                polyline { points: crow, fill: "none", stroke: color.clone(), stroke_width: lw, stroke_linejoin: "round" }
                polyline { points: crow_mid, fill: "none", stroke: color.clone(), stroke_width: lw }
                if head == Head::OneMany {
                    polyline { points: bar(15.0), fill: "none", stroke: color.clone(), stroke_width: lw }
                }
                if head == Head::ZeroMany {
                    circle { cx, cy, r: 4.0 * s, fill: PAPER, stroke: color.clone(), stroke_width: lw }
                }
            }
        }
    }
}

/// An arrow's label at `at` (`DiagramDoc::label_point`), on a patch of
/// background so it reads over the line.
#[component]
pub fn EdgeLabel(at: Pt, edge: Edge) -> Element {
    if edge.label.is_empty() {
        return rsx! {};
    }
    let (x, y) = at;
    let (w, h) = (220.0, 120.0);
    let color = edge.stroke.clone().unwrap_or_else(|| "var(--text)".into());
    rsx! {
        foreignObject { class: "dg-edge-label", x: x - w / 2.0, y: y - h / 2.0, width: w, height: h,
            div { class: "dg-edge-label-box",
                div { class: "dg-edge-label-text", style: "color: {color};",
                    RichText { text: edge.label }
                }
            }
        }
    }
}

/// An arrow, the points its line goes through, and where its label sits.
pub type Routed = (Edge, Vec<Pt>, Pt);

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
                ShapeView { key: "{shape.id}", shape }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_follows_the_line() {
        let route = [(0.0, 0.0), (10.0, 0.0), (10.0, 4.0)];
        assert_eq!(trimmed(&route, 2.0), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 2.0)]);
        assert_eq!(trimmed(&route, 6.0), vec![(0.0, 0.0), (8.0, 0.0)]);
        assert_eq!(back_from_end(&route, 6.0), (8.0, 0.0));
        assert_eq!(trimmed(&route, 0.0), route.to_vec());
    }
}
