//! Draw spaces' sketches: freehand pen and highlighter strokes on a sheet
//! of paper (blank, lined, squared or dotted), for notes, working out and
//! doodles. A sketch is a space document (`SKETCH`, `.ssketch`).
//!
//! Strokes are only ever added or taken away whole (the eraser takes a
//! stroke, not part of one), so two people drawing at once merge stroke by
//! stroke (`SketchDoc::merge`), as diagrams merge shape by shape.
//!
//! Coordinates are canvas units (pixels at 100%), y down. Strokes are drawn
//! in the order they're listed, so the last is on top.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{merge, slug::slug_enum};
use crate::diagram::is_color;
use crate::space::SpaceKind;
use crate::space_doc::{DocError, Field, Kind, Shape, err, list_len, object_uuid, render_as};
use crate::text::Invalid;

pub const MAX_TITLE: usize = 120;
/// How many strokes one sketch holds.
pub const MAX_STROKES: usize = 5000;
/// How many points one stroke holds.
pub const MAX_POINTS: usize = 5000;
/// How far from the origin a point may be, either way.
pub const MAX_COORD: f64 = 1_000_000.0;
pub const MIN_WIDTH: f64 = 0.5;
pub const MAX_WIDTH: f64 = 80.0;
/// What a new sketch is called.
pub const NEW_TITLE: &str = "Untitled sketch";

slug_enum! {
    /// What's printed on the sheet, behind the strokes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Paper {
        Blank = "blank" { label: "Blank" },
        #[default]
        Lined = "lined" { label: "Lined" },
        Grid = "grid" { label: "Squared" },
        Dots = "dots" { label: "Dotted" },
    }
}

slug_enum! {
    /// What drew a stroke.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Tool {
        /// An opaque line.
        #[default]
        Pen = "pen" { label: "Pen" },
        /// A wide, see-through line, drawn under the pen's.
        Highlighter = "highlighter" { label: "Highlighter" },
    }
}

/// One line drawn without lifting the pen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub id: Uuid,
    #[serde(default)]
    pub tool: Tool,
    /// `#rrggbb`.
    pub color: String,
    pub width: f64,
    /// The points it passes through, flat: `[x0, y0, x1, y1, …]`.
    pub points: Vec<f64>,
}

impl Stroke {
    /// Its points, as pairs.
    pub fn pairs(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.points.chunks_exact(2).map(|pair| (pair[0], pair[1]))
    }

    /// The box around it, its width included: `(x, y, w, h)`. `None` with
    /// no points.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let pad = self.width / 2.0;
        let mut pairs = self.pairs();
        let (x, y) = pairs.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
        for (x, y) in pairs {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        Some((x0 - pad, y0 - pad, x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad))
    }

    /// Whether it passes within `reach` of `at` (its own width counted).
    pub fn touches(&self, at: (f64, f64), reach: f64) -> bool {
        let reach = reach + self.width / 2.0;
        let mut pairs = self.pairs();
        let Some(mut prev) = pairs.next() else { return false };
        if distance(at, prev, prev) <= reach {
            return true;
        }
        for next in pairs {
            if distance(at, prev, next) <= reach {
                return true;
            }
            prev = next;
        }
        false
    }
}

/// How far `p` is from the segment `a`–`b`.
fn distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Fewer points along much the same line (Ramer–Douglas–Peucker): none
/// strays more than `tolerance` from where it was. Keeps the ends.
pub fn simplify(points: &[(f64, f64)], tolerance: f64) -> Vec<(f64, f64)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((first, last)) = spans.pop() {
        let (mut far, mut at) = (0.0, first);
        for i in first + 1..last {
            let d = distance(points[i], points[first], points[last]);
            if d > far {
                (far, at) = (d, i);
            }
        }
        if far > tolerance {
            keep[at] = true;
            spans.push((first, at));
            spans.push((at, last));
        }
    }
    points.iter().zip(keep).filter(|(_, kept)| *kept).map(|(point, _)| *point).collect()
}

/// What's drawn on a sketch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SketchDoc {
    #[serde(default)]
    pub paper: Paper,
    #[serde(default)]
    pub strokes: Vec<Stroke>,
}

impl SketchDoc {
    /// Checks a sketch before it's saved. The browser and the server both
    /// run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        if self.strokes.len() > MAX_STROKES {
            return Err(Invalid(format!("a sketch holds at most {MAX_STROKES} strokes")));
        }
        let mut ids = HashSet::new();
        for stroke in &self.strokes {
            if !ids.insert(stroke.id) {
                return Err("two strokes have the same id".into());
            }
            if !is_color(&stroke.color) {
                return Err("colors are #rrggbb".into());
            }
            if !stroke.width.is_finite() || !(MIN_WIDTH..=MAX_WIDTH).contains(&stroke.width) {
                return Err(Invalid(format!("strokes are {MIN_WIDTH} to {MAX_WIDTH} wide")));
            }
            if stroke.points.is_empty() || stroke.points.len() % 2 != 0 {
                return Err("a stroke's points are x, y pairs".into());
            }
            if stroke.points.len() / 2 > MAX_POINTS {
                return Err(Invalid(format!("a stroke has at most {MAX_POINTS} points")));
            }
            if stroke.points.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
                return Err("a stroke is off the page".into());
            }
        }
        Ok(())
    }

    /// The box around everything drawn: `(x, y, w, h)`. `None` if nothing
    /// is.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut boxes = self.strokes.iter().filter_map(Stroke::bounds);
        let (x, y, w, h) = boxes.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
        for (x, y, w, h) in boxes {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + w);
            y1 = y1.max(y + h);
        }
        Some((x0, y0, x1 - x0, y1 - y0))
    }

    /// Puts together what two people did to the same sketch: `mine` and
    /// `theirs` both started from `base`. Strokes I added or erased since
    /// `base` go my way; everything else is as they have it. The paper is
    /// mine if I changed it.
    pub fn merge(base: &SketchDoc, mine: &SketchDoc, theirs: &SketchDoc) -> SketchDoc {
        SketchDoc {
            paper: if mine.paper != base.paper { mine.paper } else { theirs.paper },
            strokes: merge::merge_list(&base.strokes, &mine.strokes, &theirs.strokes, |stroke| stroke.id),
        }
    }
}

/// A sketch's document, as the app reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SketchFile {
    pub title: String,
    #[serde(flatten)]
    pub doc: SketchDoc,
}

/// A trimmed title, or why it won't do.
pub fn validate_title(title: &str) -> Result<(), Invalid> {
    crate::space::check_title(title, MAX_TITLE)
}

/// A stroke has nothing in it to merge on its own: it's added or taken
/// away whole.
static STROKE_FIELDS: Shape = Shape { fields: &[] };

static SKETCH_SHAPE: Shape = Shape {
    fields: &[
        ("title", Field::Text { max: MAX_TITLE }),
        ("strokes", Field::List { id: "id", max: MAX_STROKES, item: &STROKE_FIELDS }),
    ],
};

/// A sketch as written: as the app keeps it, or by an assistant, whose
/// strokes may have any id (or none) and leave the tool out.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIn {
    title: String,
    #[serde(default)]
    paper: Paper,
    #[serde(default)]
    strokes: Vec<StrokeIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StrokeIn {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    tool: Tool,
    color: String,
    width: f64,
    points: Vec<f64>,
}

pub struct SketchKind;

/// Sketches, `.ssketch`.
pub static SKETCH: SketchKind = SketchKind;

/// How to write one, for assistants.
pub const SKETCH_GUIDE: &str = "A sketch (.ssketch): {title, paper, strokes}, freehand drawing. \
paper is blank, lined, grid or dots. Strokes: {id, tool, color, width, points}, where tool is pen or highlighter \
(wide and see-through), color #rrggbb, width 0.5 to 80 (a pen is about 3, a highlighter about 18), \
and points a flat list [x0, y0, x1, y1, …] in pixels, y going down. id is optional. \
Strokes are drawn in order, the last on top.";

impl Kind for SketchKind {
    fn name(&self) -> &'static str {
        "sketch"
    }

    fn extension(&self) -> &'static str {
        "ssketch"
    }

    fn spaces(&self) -> &'static [SpaceKind] {
        &[SpaceKind::Draw]
    }

    fn shape(&self) -> &'static Shape {
        &SKETCH_SHAPE
    }

    fn guide(&self) -> &'static str {
        SKETCH_GUIDE
    }

    fn parse(&self, value: Value) -> Result<Value, DocError> {
        let file: FileIn = serde_json::from_value(value).map_err(|e| err(e.to_string()))?;
        let title = file.title.trim().to_owned();
        validate_title(&title)?;
        let strokes = file
            .strokes
            .into_iter()
            .enumerate()
            .map(|(i, stroke)| Stroke {
                // Without one, from its place, so writing the same file
                // again gives the same stroke.
                id: object_uuid(stroke.id.as_deref().unwrap_or(&format!("stroke {i}"))),
                tool: stroke.tool,
                color: stroke.color,
                width: stroke.width,
                points: stroke.points,
            })
            .collect();
        let file = SketchFile { title, doc: SketchDoc { paper: file.paper, strokes } };
        file.doc.validate()?;
        serde_json::to_value(&file).map_err(|e| err(e.to_string()))
    }

    fn render(&self, value: &Value) -> String {
        render_as::<SketchFile>(value)
    }

    /// Only its title: strokes have no words.
    fn plain_text(&self, value: &Value) -> String {
        self.title(value)
    }

    fn size(&self, value: &Value) -> i32 {
        list_len(value, "strokes")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::slug::testing::*;

    fn stroke(id: u128, points: &[f64]) -> Stroke {
        Stroke {
            id: Uuid::from_u128(id),
            tool: Tool::Pen,
            color: "#222222".into(),
            width: 3.0,
            points: points.to_vec(),
        }
    }

    #[test]
    fn slugs_are_the_wire_names() {
        round_trips::<Paper>();
        serde_is_slug::<Paper>();
        round_trips::<Tool>();
        serde_is_slug::<Tool>();
    }

    #[test]
    fn what_the_app_writes_reads_back_the_same() {
        let file = SketchFile {
            title: "Cell diagram".into(),
            doc: SketchDoc { paper: Paper::Grid, strokes: vec![stroke(1, &[0.0, 0.0, 10.5, 20.0])] },
        };
        let value = serde_json::to_value(&file).unwrap();
        assert_eq!(SKETCH.parse(value.clone()).unwrap(), value);
    }

    #[test]
    fn assistants_may_leave_ids_and_tools_out() {
        let value =
            json!({ "title": " Notes ", "strokes": [{ "color": "#ff0000", "width": 2, "points": [1, 2, 3, 4] }] });
        let parsed = SKETCH.parse(value.clone()).unwrap();
        assert_eq!(parsed["title"], "Notes");
        assert_eq!(parsed["paper"], "lined");
        assert_eq!(parsed["strokes"][0]["tool"], "pen");
        // The same file, the same stroke.
        assert_eq!(SKETCH.parse(value).unwrap()["strokes"][0]["id"], parsed["strokes"][0]["id"]);
    }

    #[test]
    fn bad_strokes_are_refused() {
        let with = |stroke: Value| SKETCH.parse(json!({ "title": "x", "strokes": [stroke] }));
        assert!(with(json!({ "color": "red", "width": 2, "points": [1, 2] })).is_err());
        assert!(with(json!({ "color": "#ff0000", "width": 0, "points": [1, 2] })).is_err());
        assert!(with(json!({ "color": "#ff0000", "width": 2, "points": [1, 2, 3] })).is_err());
        assert!(with(json!({ "color": "#ff0000", "width": 2, "points": [] })).is_err());
        assert!(with(json!({ "color": "#ff0000", "width": 2, "points": [1e9, 2] })).is_err());
        assert!(with(json!({ "color": "#ff0000", "width": 2, "points": [1, 2], "pressure": 1 })).is_err());
        assert!(SKETCH.parse(json!({ "title": "  " })).is_err());
    }

    #[test]
    fn merging_keeps_both_peoples_strokes_and_erasures() {
        let base = SketchDoc { paper: Paper::Lined, strokes: vec![stroke(1, &[0.0, 0.0]), stroke(2, &[1.0, 1.0])] };
        // I drew 3 and erased 1; they drew 4 and changed the paper.
        let mine = SketchDoc { strokes: vec![stroke(2, &[1.0, 1.0]), stroke(3, &[2.0, 2.0])], ..base.clone() };
        let theirs = SketchDoc {
            paper: Paper::Dots,
            strokes: vec![stroke(1, &[0.0, 0.0]), stroke(2, &[1.0, 1.0]), stroke(4, &[3.0, 3.0])],
        };
        let merged = SketchDoc::merge(&base, &mine, &theirs);
        let ids: Vec<u128> = merged.strokes.iter().map(|stroke| stroke.id.as_u128()).collect();
        assert_eq!(ids, [2, 3, 4]);
        assert_eq!(merged.paper, Paper::Dots);
    }

    #[test]
    fn the_eraser_finds_what_it_touches() {
        let line = stroke(1, &[0.0, 0.0, 100.0, 0.0]);
        assert!(line.touches((50.0, 2.0), 1.0));
        assert!(!line.touches((50.0, 10.0), 1.0));
        assert!(stroke(2, &[5.0, 5.0]).touches((6.0, 6.0), 1.0));
    }

    #[test]
    fn simplifying_keeps_the_shape() {
        let straight: Vec<(f64, f64)> = (0..=10).map(|i| (f64::from(i), 0.0)).collect();
        assert_eq!(simplify(&straight, 0.5), vec![(0.0, 0.0), (10.0, 0.0)]);
        let corner = [(0.0, 0.0), (5.0, 0.1), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(simplify(&corner, 0.5), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
    }
}
