//! Drawing a sketch: its strokes as SVG paths, smoothed through their
//! points, and its paper. Shared by the editor and the cards' thumbnails.

use std::fmt::Write;

use dioxus::prelude::*;

use models::sketch::{Paper, SketchDoc, Stroke, Tool};

/// How far apart the paper's lines, squares and dots are, in canvas units.
pub(super) const RULE: f64 = 32.0;

/// A path through `points`, curved between them: each point a control
/// point, the curve passing through the midpoints between. One point is
/// a dot (a round cap on a line too short to see).
pub(super) fn path_d(points: impl IntoIterator<Item = (f64, f64)>) -> String {
    let points: Vec<(f64, f64)> = points.into_iter().collect();
    let mut d = String::new();
    match points.as_slice() {
        [] => {}
        [(x, y)] => {
            let _ = write!(d, "M{x:.1} {y:.1}l0.01 0");
        }
        [(x0, y0), (x1, y1)] => {
            let _ = write!(d, "M{x0:.1} {y0:.1}L{x1:.1} {y1:.1}");
        }
        [(x0, y0), middle @ .., (xn, yn)] => {
            let _ = write!(d, "M{x0:.1} {y0:.1}");
            for (i, (x, y)) in middle.iter().enumerate() {
                let (nx, ny) = middle.get(i + 1).copied().unwrap_or((*xn, *yn));
                let _ = write!(d, "Q{x:.1} {y:.1} {:.1} {:.1}", (x + nx) / 2.0, (y + ny) / 2.0);
            }
            let _ = write!(d, "L{xn:.1} {yn:.1}");
        }
    }
    d
}

/// The class a stroke of `tool` is drawn with.
pub(super) fn tool_class(tool: Tool) -> &'static str {
    match tool {
        Tool::Pen => "sk-stroke",
        Tool::Highlighter => "sk-stroke sk-marker",
    }
}

/// One stroke. A component of its own, so a sketch drawn again redraws
/// only the strokes that changed.
#[component]
pub(super) fn StrokePath(stroke: Stroke) -> Element {
    let d = path_d(stroke.pairs());
    rsx! {
        path {
            class: tool_class(stroke.tool),
            d,
            stroke: "{stroke.color}",
            stroke_width: "{stroke.width}",
        }
    }
}

/// Every stroke, highlighters under the pen's.
#[component]
pub(super) fn Strokes(doc: ReadSignal<SketchDoc>) -> Element {
    let doc = doc.read();
    let marker = doc.strokes.iter().filter(|stroke| stroke.tool == Tool::Highlighter);
    let pen = doc.strokes.iter().filter(|stroke| stroke.tool == Tool::Pen);
    rsx! {
        g { class: "sk-markers",
            for stroke in marker {
                StrokePath { key: "{stroke.id}", stroke: stroke.clone() }
            }
        }
        for stroke in pen {
            StrokePath { key: "{stroke.id}", stroke: stroke.clone() }
        }
    }
}

/// The pattern the paper is printed with, as `id`, for a `rect` to fill
/// with: lines, squares or dots every `RULE`. Nothing for blank paper.
#[component]
pub(super) fn PaperPattern(id: String, paper: Paper) -> Element {
    let rule = RULE;
    // Lines on the bottom and right edges of each tile, half a unit in so
    // they're crisp.
    let edge = RULE - 0.5;
    let middle = RULE / 2.0;
    let inner = match paper {
        Paper::Blank => return rsx! {},
        Paper::Lined => rsx! {
            line { x1: "0", y1: "{edge}", x2: "{rule}", y2: "{edge}" }
        },
        Paper::Grid => rsx! {
            path { d: "M{edge} 0V{rule}M0 {edge}H{rule}" }
        },
        Paper::Dots => rsx! {
            circle { class: "sk-dot", cx: "{middle}", cy: "{middle}", r: "1.4" }
        },
    };
    rsx! {
        defs {
            pattern {
                id,
                class: "sk-rule",
                width: "{rule}",
                height: "{rule}",
                "patternUnits": "userSpaceOnUse",
                {inner}
            }
        }
    }
}

/// A sketch, small, fitted to what's drawn on it, for its card.
#[component]
pub(crate) fn SketchThumb(doc: SketchDoc) -> Element {
    let Some((x, y, w, h)) = doc.bounds() else {
        return rsx! { div { class: "sk-thumb sk-thumb-empty", "Empty" } };
    };
    // Room around it, and never so zoomed in that a dot fills the card.
    let pad = (w.max(h) * 0.06).max(8.0);
    let (x, y) = (x - pad, y - pad);
    let (w, h) = (w.max(240.0) + 2.0 * pad, h.max(150.0) + 2.0 * pad);
    let marker = doc.strokes.iter().filter(|stroke| stroke.tool == Tool::Highlighter);
    let pen = doc.strokes.iter().filter(|stroke| stroke.tool == Tool::Pen);
    rsx! {
        svg {
            class: "sk-thumb",
            view_box: "{x} {y} {w} {h}",
            "preserveAspectRatio": "xMinYMin meet",
            "aria-hidden": "true",
            g { class: "sk-markers",
                for stroke in marker {
                    StrokePath { key: "{stroke.id}", stroke: stroke.clone() }
                }
            }
            for stroke in pen {
                StrokePath { key: "{stroke.id}", stroke: stroke.clone() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_pass_through_midpoints() {
        assert_eq!(path_d([]), "");
        assert_eq!(path_d([(1.0, 2.0)]), "M1.0 2.0l0.01 0");
        assert_eq!(path_d([(0.0, 0.0), (10.0, 0.0)]), "M0.0 0.0L10.0 0.0");
        assert_eq!(path_d([(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]), "M0.0 0.0Q10.0 0.0 10.0 5.0L10.0 10.0");
    }
}
