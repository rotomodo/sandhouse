//! A diagram as a space document (`DIAGRAM`, `.sdiag`): its title and
//! drawing, kept as the editor has them (`DiagramFile`), and as a file in
//! the form assistants write: shapes named any way (`"api"`), sizes left
//! out for the kind's own, arrows' ends a shape's name or a point.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(test)]
use uuid::Uuid;

use super::{
    Align, Arrow, DiagramDoc, EDGE_FIELDS, Edge, End, Head, LineWidth, MAX_EDGES, MAX_SHAPES, MAX_TITLE, Routing,
    SHAPE_FIELDS, Shape, ShapeKind, Side, TextSize, VAlign, validate_title,
};
use crate::space_doc::{DocError, Field, Kind, Shape as DocShape, err, object_uuid};
use crate::text::Invalid;

/// A diagram's document, as the app reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagramFile {
    pub title: String,
    #[serde(flatten)]
    pub doc: DiagramDoc,
}

static DIAGRAM_SHAPE: DocShape = DocShape {
    fields: &[
        ("title", Field::Text { max: MAX_TITLE }),
        ("shapes", Field::List { id: "id", max: MAX_SHAPES, item: &SHAPE_FIELDS }),
        ("edges", Field::List { id: "id", max: MAX_EDGES, item: &EDGE_FIELDS }),
    ],
};

pub struct DiagramKind;

/// Diagrams, `.sdiag`.
pub static DIAGRAM: DiagramKind = DiagramKind;

/// How to write one, for assistants.
pub const DIAGRAM_GUIDE: &str = "A diagram (.sdiag): {title, shapes, edges}, boxes and arrows like draw.io. \
Shapes: {id, kind, x, y, w, h, text}, where id is any short name you pick (\"api\", \"db\"), kind one of rect, rounded, ellipse, diamond (decisions), \
parallelogram (input/output), cylinder (databases), hexagon, triangle, document, cloud, actor (a person, text underneath), note (a sticky note), \
text (no outline), container (a titled box drawn behind what's in it; what's wholly inside moves with it: for groups, swimlanes, boundaries; \
list it before what's inside) or icon (src names which: server, database, user, lock, …; text underneath), \
and x, y the top left in pixels, y going down; w and h are optional (each kind has a default, about 140 by 70). \
Optional: fill and stroke as #rrggbb (light fills read best), text_size small, medium or large, bold, align and valign, width (thin, normal, thick, heavy), \
dashed, rotation, link (item:<kind>/<id> or https://…), group. \
Edges (arrows): {from, to, label}, where from and to are shape ids, or {x, y} for a loose end. Optional: start_head and end_head \
(none, arrow, open, triangle, diamond, diamond-open, circle, and for database diagrams only-one, zero-one, many, one-many, zero-many; \
by default no head at the start and an arrow at the end); from_side and to_side (top, right, bottom, left) to fix an end to the middle of that side; \
points [[x, y], …] for a straight arrow to bend through; width; \
routing elbow (right angles, the default), straight or curved (a smooth S-curve); \
bend in pixels: for curved, how far its middle bows sideways (positive is to the right, looking from `from` to `to`), \
for elbow, how far its middle run moves from halfway (positive is right or down); \
two curved arrows between the same shapes, one each way, read best bent apart (bend 40 on both); dashed; stroke. \
Lay things out on a grid with room between them (60 to 100 pixels), flowing left to right or top to bottom; the editor snaps to 10.";

/// A diagram as written: names for ids, sizes optional. Also takes the
/// form the app keeps (`DiagramFile`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIn {
    title: String,
    #[serde(default)]
    shapes: Vec<ShapeIn>,
    #[serde(default)]
    edges: Vec<EdgeIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeIn {
    id: String,
    kind: ShapeKind,
    x: f64,
    y: f64,
    w: Option<f64>,
    h: Option<f64>,
    #[serde(default)]
    text: String,
    fill: Option<String>,
    stroke: Option<String>,
    #[serde(default)]
    text_size: TextSize,
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    rotation: f64,
    align: Option<Align>,
    valign: Option<VAlign>,
    #[serde(default)]
    width: LineWidth,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    locked: bool,
    link: Option<String>,
    group: Option<String>,
    src: Option<String>,
}

/// An arrow's end: a shape's id, a point, or (as the app keeps it) both.
#[derive(Deserialize)]
#[serde(untagged)]
enum EndIn {
    Shape(String),
    Point {
        x: f64,
        y: f64,
        #[serde(default)]
        shape: Option<String>,
        #[serde(default)]
        anchor: Option<Side>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EdgeIn {
    id: Option<String>,
    from: EndIn,
    to: EndIn,
    #[serde(default)]
    label: String,
    stroke: Option<String>,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    arrow: Arrow,
    start_head: Option<Head>,
    end_head: Option<Head>,
    from_side: Option<Side>,
    to_side: Option<Side>,
    #[serde(default)]
    routing: Routing,
    #[serde(default)]
    bend: f64,
    #[serde(default)]
    width: LineWidth,
    #[serde(default)]
    points: Vec<(f64, f64)>,
}

/// The drawing written, as the app keeps it, checked.
fn diagram_file(file: FileIn) -> Result<DiagramFile, Invalid> {
    let title = file.title.trim().to_owned();
    validate_title(&title)?;
    let mut doc = DiagramDoc::default();
    let mut seen = HashSet::new();
    for shape in file.shapes {
        let id = object_uuid(&shape.id);
        if !seen.insert(id) {
            return Err(Invalid(format!("two shapes have the id {:?}", shape.id)));
        }
        let (dw, dh) = shape.kind.default_size();
        doc.shapes.push(Shape {
            text: shape.text,
            fill: shape.fill.filter(|fill| !fill.is_empty()),
            stroke: shape.stroke.filter(|stroke| !stroke.is_empty()),
            text_size: shape.text_size,
            bold: shape.bold,
            rotation: shape.rotation,
            align: shape.align,
            valign: shape.valign,
            width: shape.width,
            dashed: shape.dashed,
            locked: shape.locked,
            link: shape.link.filter(|link| !link.is_empty()),
            group: shape.group.filter(|group| !group.is_empty()).map(|group| object_uuid(&group)),
            src: shape.src.filter(|src| !src.is_empty()),
            id,
            ..Shape::new(shape.kind, shape.x, shape.y, shape.w.unwrap_or(dw), shape.h.unwrap_or(dh))
        });
    }
    let mut edges = HashSet::new();
    for (i, edge) in file.edges.into_iter().enumerate() {
        let end = |end: EndIn, side: Option<Side>| -> Result<End, Invalid> {
            let (name, point, anchor) = match end {
                EndIn::Shape(name) => (Some(name), None, None),
                EndIn::Point { x, y, shape, anchor } => (shape, Some((x, y)), anchor),
            };
            let anchor = side.or(anchor);
            match name {
                Some(name) => match doc.shape(object_uuid(&name)) {
                    // Where the app last drew it, if it says; else the
                    // shape's middle.
                    Some(shape) => match point {
                        Some((x, y)) => Ok(End { shape: Some(shape.id), x, y, anchor }),
                        None => Ok(End { anchor, ..End::on(shape) }),
                    },
                    None => Err(Invalid(format!("edge {}: there's no shape with the id {name:?}", i + 1))),
                },
                None => {
                    let (x, y) = point.unwrap_or_default();
                    Ok(End { anchor, ..End::at(x, y) })
                }
            }
        };
        let (from, to) = (end(edge.from, edge.from_side)?, end(edge.to, edge.to_side)?);
        // `arrow` as apps from before wrote it; heads given say more.
        let (start_head, end_head) = match edge.arrow {
            Arrow::None => (Head::None, Head::None),
            Arrow::End => (Head::None, Head::Arrow),
            Arrow::Both => (Head::Arrow, Head::Arrow),
        };
        let id = match edge.id.as_deref() {
            Some(id) => object_uuid(id),
            // Made from what it joins, so writing the same file again
            // gives the same arrow.
            None => object_uuid(&format!("edge {i} {from:?} {to:?}")),
        };
        if !edges.insert(id) {
            return Err(Invalid(format!("edge {}: two edges have the same id", i + 1)));
        }
        doc.edges.push(Edge {
            id,
            from,
            to,
            label: edge.label,
            stroke: edge.stroke.filter(|stroke| !stroke.is_empty()),
            dashed: edge.dashed,
            start_head: edge.start_head.unwrap_or(start_head),
            end_head: edge.end_head.unwrap_or(end_head),
            routing: edge.routing,
            bend: edge.bend,
            width: edge.width,
            points: edge.points,
        });
    }
    doc.validate()?;
    Ok(DiagramFile { title, doc })
}

impl Kind for DiagramKind {
    fn name(&self) -> &'static str {
        "diagram"
    }

    fn extension(&self) -> &'static str {
        "sdiag"
    }

    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        &[crate::space::SpaceKind::Diagram]
    }

    fn shape(&self) -> &'static DocShape {
        &DIAGRAM_SHAPE
    }

    fn guide(&self) -> &'static str {
        DIAGRAM_GUIDE
    }

    fn parse(&self, value: Value) -> Result<Value, DocError> {
        let file: FileIn = serde_json::from_value(value).map_err(|e| err(e.to_string()))?;
        let file = diagram_file(file)?;
        serde_json::to_value(&file).map_err(|e| err(e.to_string()))
    }

    /// The form assistants write: arrows' ends as shapes' ids or points,
    /// both heads said.
    fn render(&self, value: &Value) -> String {
        let Ok(file) = DiagramFile::deserialize(value) else {
            return serde_json::to_string_pretty(value).unwrap_or_default();
        };
        let end = |end: &End| match end.shape {
            Some(id) => json!(id),
            None => json!({ "x": end.x, "y": end.y }),
        };
        let edges: Vec<Value> = file
            .doc
            .edges
            .iter()
            .map(|edge| {
                let mut out = json!({
                    "id": edge.id,
                    "from": end(&edge.from),
                    "to": end(&edge.to),
                    "label": edge.label,
                    "start_head": edge.start_head,
                    "end_head": edge.end_head,
                    "routing": edge.routing,
                });
                let extra = [
                    ("from_side", edge.from.anchor.map(|side| json!(side))),
                    ("to_side", edge.to.anchor.map(|side| json!(side))),
                    ("bend", (edge.bend != 0.0).then(|| json!(edge.bend))),
                    ("width", (edge.width != LineWidth::default()).then(|| json!(edge.width))),
                    ("points", (!edge.points.is_empty()).then(|| json!(edge.points))),
                    ("dashed", edge.dashed.then_some(json!(true))),
                    ("stroke", edge.stroke.as_ref().map(|stroke| json!(stroke))),
                ];
                for (key, value) in extra {
                    if let Some(value) = value {
                        out[key] = value;
                    }
                }
                out
            })
            .collect();
        let out = json!({ "title": file.title, "shapes": file.doc.shapes, "edges": edges });
        serde_json::to_string_pretty(&out).unwrap_or_default()
    }

    fn title(&self, value: &Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    /// Its words, and its shapes' links as Markdown, which the links
    /// table reads (`relink_space_doc`).
    fn plain_text(&self, value: &Value) -> String {
        let mut text: Vec<String> = vec![self.title(value)];
        let mut links = Vec::new();
        for shape in value["shapes"].as_array().into_iter().flatten() {
            text.extend(shape["text"].as_str().map(str::to_owned));
            if let Some(link) = shape["link"].as_str().filter(|link| link.starts_with("item:")) {
                links.push(format!("[]({link})"));
            }
        }
        for edge in value["edges"].as_array().into_iter().flatten() {
            text.extend(edge["label"].as_str().map(str::to_owned));
        }
        text.extend(links);
        text.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    fn size(&self, value: &Value) -> i32 {
        value["shapes"].as_array().map_or(0, |shapes| i32::try_from(shapes.len()).unwrap_or(i32::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space_doc::{self, check_value};

    fn parsed(value: Value) -> Result<DiagramFile, DocError> {
        DIAGRAM.parse(value).map(|value| serde_json::from_value(value).unwrap())
    }

    #[test]
    fn assistants_name_shapes_their_own_way() {
        let file = parsed(json!({
            "title": "System",
            "shapes": [
                { "id": "api", "kind": "rounded", "x": 0, "y": 0, "text": "API" },
                { "id": "db", "kind": "cylinder", "x": 240, "y": 0, "w": 90, "h": 100, "fill": "#dbe9fb" },
            ],
            "edges": [
                { "from": "api", "to": "db", "label": "reads" },
                { "from": "db", "to": { "x": 500, "y": 50 }, "arrow": "both", "routing": "straight" },
                { "from": "db", "to": "api", "routing": "curved", "bend": 40 },
            ],
        }))
        .unwrap();
        let doc = &file.doc;
        let (api, db) = (&doc.shapes[0], &doc.shapes[1]);
        assert_eq!((api.w, api.h), ShapeKind::Rounded.default_size());
        assert_eq!(doc.edges[0].from.shape, Some(api.id));
        assert_eq!(doc.edges[0].to.shape, Some(db.id));
        assert_eq!((doc.edges[1].to.shape, doc.edges[1].to.x), (None, 500.0));
        assert_eq!(
            (doc.edges[1].start_head, doc.edges[1].end_head, doc.edges[1].routing),
            (Head::Arrow, Head::Arrow, Routing::Straight)
        );
        assert_eq!((doc.edges[2].routing, doc.edges[2].bend), (Routing::Curved, 40.0));
        // The same name is the same shape every time.
        assert_eq!(api.id, object_uuid("api"));
    }

    #[test]
    fn bad_drawings_are_refused() {
        let shape = |id: &str| json!({ "id": id, "kind": "rect", "x": 0, "y": 0 });
        let dangling = json!({ "title": "D", "shapes": [shape("a")], "edges": [{ "from": "a", "to": "nope" }] });
        assert!(parsed(dangling).unwrap_err().0.contains("nope"));
        assert!(parsed(json!({ "title": "D", "shapes": [shape("a"), shape("a")] })).is_err());
        let red = json!({ "title": "D", "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0, "fill": "red" }] });
        assert!(parsed(red).is_err());
        assert!(parsed(json!({ "title": " ", "shapes": [] })).is_err());
        assert!(parsed(json!({ "title": "D", "colour": "red" })).is_err(), "unknown keys");
    }

    #[test]
    fn the_file_and_the_kept_form_read_the_same() {
        let written = json!({
            "title": "System",
            "shapes": [
                { "id": "api", "kind": "rect", "x": 0, "y": 0, "link": "https://example.com" },
                { "id": "db", "kind": "cylinder", "x": 200, "y": 0 },
            ],
            "edges": [{ "from": "api", "to": "db", "from_side": "right" }, { "from": "db", "to": { "x": 9, "y": 9 } }],
        });
        let kept = DIAGRAM.parse(written).unwrap();
        check_value(DIAGRAM.shape(), &kept).unwrap();
        // The file, as read_file gives it, parses back to the same.
        let file = DIAGRAM.unrender(&DIAGRAM.render(&kept)).unwrap();
        assert_eq!(file["edges"][0]["from"], json!(object_uuid("api")));
        assert_eq!(file["edges"][0]["from_side"], "right");
        assert_eq!(DIAGRAM.parse(file).unwrap(), kept);
        // So does the form the app keeps, as it is, even once a shape has
        // moved away from where its arrow's end was last drawn.
        assert_eq!(DIAGRAM.parse(kept.clone()).unwrap(), kept);
        let mut moved: DiagramFile = serde_json::from_value(kept.clone()).unwrap();
        moved.doc.shapes[0].x += 50.0;
        let moved = serde_json::to_value(&moved).unwrap();
        assert_eq!(DIAGRAM.parse(moved.clone()).unwrap(), moved);
        // And through Loro.
        let doc = space_doc::new_doc();
        space_doc::write(&doc, DIAGRAM.shape(), &kept).unwrap();
        assert_eq!(space_doc::read(&doc), kept);
    }

    #[test]
    fn its_text_has_its_item_links() {
        let item = format!("item:page/{}", Uuid::nil());
        let kept = DIAGRAM
            .parse(json!({ "title": "T", "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0, "text": "Box", "link": item }] }))
            .unwrap();
        let text = DIAGRAM.plain_text(&kept);
        assert!(text.contains("Box") && text.contains(&format!("[]({item})")), "{text}");
        assert_eq!(DIAGRAM.size(&kept), 1);
    }
}
