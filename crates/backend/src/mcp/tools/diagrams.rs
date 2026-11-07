//! Diagram spaces: listing, reading, drawing and redrawing diagrams, with
//! shapes named however the assistant likes. Renaming, copying and the
//! trash are in `docs.rs`.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolError, ToolResult, board_id, enum_schema, live_space, object, refused, slugs_schema, space_id,
    spaces_of, uuid,
};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    diagram::{
        Arrow, DiagramDoc, Edge, End, MAX_EDGES, MAX_SHAPES, MAX_TITLE, Routing, Saved, Shape, ShapeKind, TextSize,
        validate_title,
    },
    space::SpaceKind,
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_diagrams",
        run: handler!(list_diagrams),
        title: "List diagrams",
        description: "The diagrams on a board, or in one diagram space: id, title, and how many shapes and arrows each has.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("Only diagrams in this diagram space.") }),
                &["board_id"],
            )
        },
    },
    Tool {
        name: "get_diagram",
        run: handler!(get_diagram),
        title: "Read a diagram",
        description: "A diagram's shapes and arrows, in the same form update_diagram takes, and its version.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "diagram_id": uuid("The diagram's id.") }),
                &["board_id", "diagram_id"],
            )
        },
    },
    Tool {
        name: "create_diagram",
        run: handler!(create_diagram),
        title: "Draw a new diagram",
        description: DIAGRAM_GUIDE,
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The diagram space to add it to (make one with create_space, kind \"diagram\")."),
                    "title": { "type": "string", "maxLength": MAX_TITLE },
                    "shapes": shapes_schema(),
                    "edges": edges_schema(),
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "update_diagram",
        run: handler!(update_diagram),
        title: "Redraw a diagram",
        description: "Replaces a diagram's shapes and arrows with those given (read it with get_diagram first and send it back changed; same form as create_diagram). \
With `version` from get_diagram, it's refused if someone has saved since, so you don't undo their changes: read it again and retry.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "diagram_id": uuid("The diagram's id."),
                    "version": { "type": "integer", "description": "The version get_diagram gave; leave out to save over whatever's there." },
                    "title": { "type": "string", "maxLength": MAX_TITLE, "description": "A new title, if it needs one." },
                    "shapes": shapes_schema(),
                    "edges": edges_schema(),
                }),
                &["board_id", "diagram_id", "shapes", "edges"],
            )
        },
    },
];

fn shapes_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_SHAPES,
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Any name, unique in the diagram, that edges use to point at it." },
                "kind": enum_schema::<ShapeKind>(),
                "x": { "type": "number" },
                "y": { "type": "number" },
                "w": { "type": "number", "minimum": 4 },
                "h": { "type": "number", "minimum": 4 },
                "text": { "type": "string" },
                "fill": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
                "stroke": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
                "text_size": enum_schema::<TextSize>(),
                "bold": { "type": "boolean" },
            },
            "required": ["id", "kind", "x", "y"],
        },
    })
}

fn edges_schema() -> Value {
    let end = json!({
        "oneOf": [
            { "type": "string", "description": "A shape's id." },
            { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"] },
        ],
    });
    json!({
        "type": "array",
        "maxItems": MAX_EDGES,
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "from": end.clone(),
                "to": end,
                "label": { "type": "string" },
                "arrow": enum_schema::<Arrow>(),
                // Elbow, the default, first.
                "routing": slugs_schema(&[Routing::Elbow, Routing::Straight, Routing::Curved]),
                "bend": { "type": "number" },
                "dashed": { "type": "boolean" },
                "stroke": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
            },
            "required": ["from", "to"],
        },
    })
}

const DIAGRAM_GUIDE: &str = "Adds a diagram to a diagram space: boxes and arrows, like draw.io. \
Shapes: {id, kind, x, y, w, h, text}, where id is any short name you pick (\"api\", \"db\"), kind one of rect, rounded, ellipse, diamond (decisions), \
parallelogram (input/output), cylinder (databases), note (a sticky note) or text (no outline), and x, y the top left in pixels, y going down; \
w and h are optional (each kind has a default, about 140 by 70). Optional: fill and stroke as #rrggbb (light fills read best), text_size small, medium or large, bold. \
Edges (arrows): {from, to, label}, where from and to are shape ids, or {x, y} for a loose end. Optional: arrow none, end (the default) or both; \
routing elbow (right angles, the default), straight or curved (a smooth S-curve); \
bend in pixels: for curved, how far its middle bows sideways (positive is to the right, looking from `from` to `to`), \
for elbow, how far its middle run moves from halfway (positive is right or down); \
two curved arrows between the same shapes, one each way, read best bent apart (bend 40 on both); dashed; stroke. \
Lay things out on a grid with room between them (60 to 100 pixels), flowing left to right or top to bottom; the editor snaps to 10.";

#[derive(Deserialize)]
struct ListDiagrams {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_diagrams(ctx: &Ctx<'_>, args: ListDiagrams) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Diagram).await?;
    let mut diagrams = Vec::new();
    for space in spaces {
        for diagram in db::diagrams::list(db, args.board_id, space).await? {
            diagrams.push(json!({
                "id": diagram.id,
                "space_id": diagram.space_id,
                "title": diagram.title,
                "shapes": diagram.doc.shapes.len(),
                "edges": diagram.doc.edges.len(),
                "updated_at": diagram.updated_at,
            }));
        }
    }
    Ok(json!({ "diagrams": diagrams }))
}

#[derive(Deserialize)]
pub(super) struct DiagramArgs {
    pub(super) board_id: Uuid,
    pub(super) diagram_id: Uuid,
}

pub(super) async fn get_diagram(ctx: &Ctx<'_>, args: DiagramArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Diagram(args.diagram_id), Need::Read).await?;
    let Some(diagram) = db::diagrams::find(&ctx.state.db, args.board_id, args.diagram_id).await? else {
        return refused("no such diagram on this board");
    };
    let end = |end: &End| match end.shape {
        Some(id) => json!(id),
        None => json!({ "x": end.x, "y": end.y }),
    };
    Ok(json!({
        "id": diagram.id,
        "space_id": diagram.space_id,
        "title": diagram.title,
        "version": diagram.version,
        "in_trash": diagram.trashed_at.is_some(),
        "shapes": diagram.doc.shapes,
        "edges": diagram.doc.edges.iter().map(|edge| json!({
            "id": edge.id,
            "from": end(&edge.from),
            "to": end(&edge.to),
            "label": edge.label,
            "arrow": edge.arrow,
            "routing": edge.routing,
            "bend": edge.bend,
            "dashed": edge.dashed,
            "stroke": edge.stroke,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/diagrams/{}", args.board_id, diagram.id)),
    }))
}

/// A shape as an assistant writes it: any id, size optional.
#[derive(Deserialize)]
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
}

/// An arrow's end as an assistant writes it: a shape's id, or a point.
#[derive(Deserialize)]
#[serde(untagged)]
enum EndIn {
    Shape(String),
    Point { x: f64, y: f64 },
}

#[derive(Deserialize)]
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
    #[serde(default)]
    routing: Routing,
    #[serde(default)]
    bend: f64,
}

/// The drawing an assistant sent, with its ids made into real ones (kept
/// where they already are, as from get_diagram), and checked.
fn diagram_doc(shapes: Vec<ShapeIn>, edges: Vec<EdgeIn>) -> Result<DiagramDoc, ToolError> {
    let mut ids: HashMap<String, Uuid> = HashMap::new();
    let mut real =
        |id: &str| *ids.entry(id.to_owned()).or_insert_with(|| Uuid::parse_str(id).unwrap_or_else(|_| Uuid::new_v4()));
    let mut doc = DiagramDoc::default();
    let mut seen = HashSet::new();
    for shape in shapes {
        if !seen.insert(shape.id.clone()) {
            return refused(format!("two shapes have the id {:?}", shape.id));
        }
        let (dw, dh) = shape.kind.default_size();
        doc.shapes.push(Shape {
            id: real(&shape.id),
            kind: shape.kind,
            x: shape.x,
            y: shape.y,
            w: shape.w.unwrap_or(dw),
            h: shape.h.unwrap_or(dh),
            text: shape.text,
            fill: shape.fill.filter(|fill| !fill.is_empty()),
            stroke: shape.stroke.filter(|stroke| !stroke.is_empty()),
            text_size: shape.text_size,
            bold: shape.bold,
        });
    }
    for (i, edge) in edges.into_iter().enumerate() {
        let mut end = |end: EndIn| -> Result<End, ToolError> {
            match end {
                EndIn::Point { x, y } => Ok(End::at(x, y)),
                EndIn::Shape(id) if seen.contains(&id) => {
                    let shape = doc.shape(real(&id)).expect("added above");
                    Ok(End::on(shape))
                }
                EndIn::Shape(id) => refused(format!("edge {}: there's no shape with the id {id:?}", i + 1)),
            }
        };
        let (from, to) = (end(edge.from)?, end(edge.to)?);
        doc.edges.push(Edge {
            id: edge.id.as_deref().map_or_else(Uuid::new_v4, &mut real),
            from,
            to,
            label: edge.label,
            stroke: edge.stroke.filter(|stroke| !stroke.is_empty()),
            dashed: edge.dashed,
            arrow: edge.arrow,
            routing: edge.routing,
            bend: edge.bend,
        });
    }
    doc.validate().map_err(ToolError::Refused)?;
    Ok(doc)
}

#[derive(Deserialize)]
struct CreateDiagram {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    #[serde(default)]
    shapes: Vec<ShapeIn>,
    #[serde(default)]
    edges: Vec<EdgeIn>,
}

async fn create_diagram(ctx: &Ctx<'_>, args: CreateDiagram) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Diagram]).await?;
    // The title's checked before the drawing, as ever (the action checks it again).
    validate_title(args.title.trim()).map_err(ToolError::Refused)?;
    let doc = diagram_doc(args.shapes, args.edges)?;
    let id = actions::diagrams::create(&ctx.actor, args.board_id, args.space_id, &args.title, &doc).await?;
    get_diagram(ctx, DiagramArgs { board_id: args.board_id, diagram_id: id }).await
}

#[derive(Deserialize)]
struct UpdateDiagram {
    board_id: Uuid,
    diagram_id: Uuid,
    version: Option<i32>,
    title: Option<String>,
    shapes: Vec<ShapeIn>,
    edges: Vec<EdgeIn>,
}

async fn update_diagram(ctx: &Ctx<'_>, args: UpdateDiagram) -> ToolResult {
    ctx.within(args.board_id, Holder::Diagram(args.diagram_id), Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let doc = diagram_doc(args.shapes, args.edges)?;
    let title = args.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    if let Some(title) = title {
        validate_title(title).map_err(ToolError::Refused)?;
    }
    let base = match args.version {
        Some(version) => version,
        None => match db::diagrams::version(db, args.board_id, args.diagram_id).await? {
            Some(version) => version,
            None => return refused("no such diagram on this board"),
        },
    };
    if let Saved::Behind { latest } =
        actions::diagrams::save(&ctx.actor, args.board_id, args.diagram_id, base, &doc).await?
    {
        return refused(format!(
            "someone saved this diagram since version {base} (it's at version {} now); read it again with get_diagram and redo your change on that",
            latest.version
        ));
    }
    if let Some(title) = title {
        actions::diagrams::rename(&ctx.actor, args.board_id, args.diagram_id, title).await?;
    }
    get_diagram(ctx, DiagramArgs { board_id: args.board_id, diagram_id: args.diagram_id }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(value: Value) -> (Vec<ShapeIn>, Vec<EdgeIn>) {
        (
            serde_json::from_value(value["shapes"].clone()).unwrap(),
            serde_json::from_value(value["edges"].clone()).unwrap(),
        )
    }

    #[test]
    fn assistants_name_shapes_their_own_way() {
        let (shapes, edges) = input(json!({
            "shapes": [
                { "id": "api", "kind": "rounded", "x": 0, "y": 0, "text": "API" },
                { "id": "db", "kind": "cylinder", "x": 240, "y": 0, "w": 90, "h": 100, "fill": "#dbe9fb" },
            ],
            "edges": [
                { "from": "api", "to": "db", "label": "reads" },
                { "from": "db", "to": { "x": 500, "y": 50 }, "arrow": "both", "routing": "straight" },
                { "from": "db", "to": "api", "routing": "curved", "bend": 40 },
            ],
        }));
        let doc = diagram_doc(shapes, edges).unwrap();
        let (api, db) = (&doc.shapes[0], &doc.shapes[1]);
        assert_eq!((api.w, api.h), ShapeKind::Rounded.default_size());
        assert_eq!(doc.edges[0].from.shape, Some(api.id));
        assert_eq!(doc.edges[0].to.shape, Some(db.id));
        assert_eq!((doc.edges[1].to.shape, doc.edges[1].to.x), (None, 500.0));
        assert_eq!((doc.edges[1].arrow, doc.edges[1].routing), (Arrow::Both, Routing::Straight));
        assert_eq!((doc.edges[2].routing, doc.edges[2].bend), (Routing::Curved, 40.0));
        assert_eq!(doc.edges[0].bend, 0.0);

        // Real ids, as get_diagram gives them, are kept.
        let id = Uuid::new_v4();
        let (shapes, edges) =
            input(json!({ "shapes": [{ "id": id.to_string(), "kind": "rect", "x": 0, "y": 0 }], "edges": [] }));
        assert_eq!(diagram_doc(shapes, edges).unwrap().shapes[0].id, id);
    }

    #[test]
    fn bad_drawings_are_refused() {
        let (shapes, edges) = input(
            json!({ "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0 }], "edges": [{ "from": "a", "to": "nope" }] }),
        );
        assert!(matches!(diagram_doc(shapes, edges), Err(ToolError::Refused(message)) if message.contains("nope")));
        let (shapes, edges) = input(json!({
            "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0 }, { "id": "a", "kind": "rect", "x": 9, "y": 9 }],
            "edges": [],
        }));
        assert!(diagram_doc(shapes, edges).is_err());
        let (shapes, edges) =
            input(json!({ "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0, "fill": "red" }], "edges": [] }));
        assert!(diagram_doc(shapes, edges).is_err());
    }
}
