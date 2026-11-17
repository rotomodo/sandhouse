//! draw.io (diagrams.net) files, in and out.
//!
//! In: the browser reads the file (unpacking a compressed one) and hands
//! over its first page's cells as `DrawioCell`s, with labels as plain
//! text; `from_drawio` makes them a drawing, matching draw.io's styles to
//! ours as near as they go. Out: `to_drawio` writes a drawing as an
//! uncompressed `.drawio` file draw.io opens.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Align, DiagramDoc, Edge, End, Head, LineWidth, MAX_COORD, MAX_EDGES, MAX_SHAPES, MAX_TEXT, Pt, Routing, Shape,
    ShapeKind, Side, TextSize, VAlign, is_color,
};
use crate::text::Invalid;

/// A cell of a draw.io page, as the browser reads it: a shape (`vertex`)
/// or an arrow (`edge`), with its geometry relative to its parent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawioCell {
    pub id: String,
    /// Its label, as plain text.
    pub value: String,
    pub style: String,
    pub vertex: bool,
    pub edge: bool,
    pub parent: Option<String>,
    pub source: Option<String>,
    pub target: Option<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// An arrow's bends, and its loose ends.
    pub points: Vec<Pt>,
    pub source_point: Option<Pt>,
    pub target_point: Option<Pt>,
}

/// `key=value;flag;…` as a map; a bare word (`ellipse;…`) is its own key.
fn style_map(style: &str) -> HashMap<&str, &str> {
    style
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| part.split_once('=').unwrap_or((part, "1")))
        .collect()
}

fn color(style: &HashMap<&str, &str>, key: &str) -> Option<String> {
    let value = style.get(key)?.to_ascii_lowercase();
    // `#abc` as `#aabbcc`.
    let value = if value.len() == 4 && value.starts_with('#') {
        let c: Vec<char> = value[1..].chars().collect();
        format!("#{0}{0}{1}{1}{2}{2}", c[0], c[1], c[2])
    } else {
        value
    };
    is_color(&value).then_some(value)
}

fn number(style: &HashMap<&str, &str>, key: &str) -> Option<f64> {
    style.get(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite())
}

fn flag(style: &HashMap<&str, &str>, key: &str) -> bool {
    style.get(key).is_some_and(|v| *v == "1" || *v == "true")
}

fn kind_of(style: &HashMap<&str, &str>) -> Option<ShapeKind> {
    let shape = style.get("shape").copied().unwrap_or("");
    let has = |name: &str| style.contains_key(name) || shape == name;
    Some(if has("swimlane") || has("container") && flag(style, "container") && style.contains_key("swimlane") {
        ShapeKind::Container
    } else if has("text") || has("edgeLabel") {
        ShapeKind::Text
    } else if has("ellipse") || has("doubleEllipse") || shape == "mxgraph.flowchart.start_1" {
        ShapeKind::Ellipse
    } else if has("rhombus") || shape == "mxgraph.flowchart.decision" {
        ShapeKind::Diamond
    } else if shape.starts_with("cylinder") || shape == "datastore" || shape == "mxgraph.flowchart.database" {
        ShapeKind::Cylinder
    } else if has("parallelogram") || shape == "mxgraph.flowchart.data" {
        ShapeKind::Parallelogram
    } else if has("hexagon") {
        ShapeKind::Hexagon
    } else if has("triangle") {
        ShapeKind::Triangle
    } else if has("document") || shape == "mxgraph.flowchart.document" {
        ShapeKind::Document
    } else if has("cloud") {
        ShapeKind::Cloud
    } else if shape == "umlActor" || shape == "actor" {
        ShapeKind::Actor
    } else if has("note") || shape == "note2" {
        ShapeKind::Note
    } else if has("image") || shape == "image" {
        ShapeKind::Image
    } else if has("group") {
        return None;
    } else if flag(style, "rounded") {
        ShapeKind::Rounded
    } else {
        ShapeKind::Rect
    })
}

fn head_of(style: &HashMap<&str, &str>, key: &str, fill_key: &str, default: Head) -> Head {
    let filled = style.get(fill_key).is_none_or(|v| *v != "0");
    match style.get(key).copied() {
        None => default,
        Some("none" | "") => Head::None,
        Some("open" | "openThin" | "openAsync") => Head::Open,
        Some("block" | "blockThin") if !filled => Head::Triangle,
        Some("diamond" | "diamondThin") if filled => Head::Diamond,
        Some("diamond" | "diamondThin") => Head::DiamondOpen,
        Some("oval" | "dot" | "circle") => Head::Circle,
        Some("ERmany") => Head::Many,
        Some("ERone" | "ERmandOne") => Head::OnlyOne,
        Some("ERzeroToOne") => Head::ZeroOne,
        Some("ERoneToMany") => Head::OneMany,
        Some("ERzeroToMany") => Head::ZeroMany,
        Some(_) => Head::Arrow,
    }
}

/// Which side `exitX`/`exitY` (or `entry…`) name, if they're the middle of
/// one.
fn side_of(style: &HashMap<&str, &str>, x_key: &str, y_key: &str) -> Option<Side> {
    let (x, y) = (number(style, x_key)?, number(style, y_key)?);
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    match (x, y) {
        (x, y) if near(x, 0.5) && near(y, 0.0) => Some(Side::Top),
        (x, y) if near(x, 1.0) && near(y, 0.5) => Some(Side::Right),
        (x, y) if near(x, 0.5) && near(y, 1.0) => Some(Side::Bottom),
        (x, y) if near(x, 0.0) && near(y, 0.5) => Some(Side::Left),
        _ => None,
    }
}

fn clip(text: &str) -> String {
    text.trim().chars().take(MAX_TEXT).collect()
}

fn coord(v: f64) -> f64 {
    if v.is_finite() { v.clamp(-MAX_COORD, MAX_COORD) } else { 0.0 }
}

/// A draw.io page's cells as a drawing; or why not.
pub fn from_drawio(cells: &[DrawioCell]) -> Result<DiagramDoc, Invalid> {
    let by_id: HashMap<&str, &DrawioCell> = cells.iter().map(|cell| (cell.id.as_str(), cell)).collect();
    // Where a cell's parent puts it: shapes inside a container or group
    // are placed from its top left.
    let offset = |cell: &DrawioCell| -> Pt {
        let mut at = (0.0, 0.0);
        let mut parent = cell.parent.as_deref();
        let mut hops = 0;
        while let Some(id) = parent
            && let Some(up) = by_id.get(id)
            && up.vertex
            && hops < 50
        {
            at = (at.0 + up.x, at.1 + up.y);
            parent = up.parent.as_deref();
            hops += 1;
        }
        at
    };
    let mut doc = DiagramDoc::default();
    let mut shapes: HashMap<&str, Uuid> = HashMap::new();
    // Labels sitting on arrows, to add to the arrow's.
    let mut edge_labels: HashMap<&str, Vec<String>> = HashMap::new();
    for cell in cells.iter().filter(|cell| cell.vertex) {
        let style = style_map(&cell.style);
        if style.contains_key("edgeLabel")
            && let Some(parent) = cell.parent.as_deref()
            && by_id.get(parent).is_some_and(|p| p.edge)
        {
            if !cell.value.trim().is_empty() {
                edge_labels.entry(parent).or_default().push(clip(&cell.value));
            }
            continue;
        }
        // One of our icons, as `to_drawio` writes it.
        let icon = style.get("sandhouseIcon").filter(|name| super::ICONS.contains(name)).map(|name| (*name).to_owned());
        let Some(mut kind) = (if icon.is_some() { Some(ShapeKind::Icon) } else { kind_of(&style) }) else { continue };
        if doc.shapes.len() >= MAX_SHAPES {
            break;
        }
        let (ox, oy) = offset(cell);
        let mut shape = Shape::new(
            kind,
            coord(cell.x + ox),
            coord(cell.y + oy),
            cell.w.clamp(10.0, 100_000.0),
            cell.h.clamp(10.0, 100_000.0),
        );
        if kind == ShapeKind::Icon {
            shape.src = icon;
        }
        if kind == ShapeKind::Image {
            match style.get("image").filter(|src| src.starts_with("https://")) {
                Some(src) => shape.src = Some((*src).to_owned()),
                None => kind = ShapeKind::Rect,
            }
            shape.kind = kind;
        }
        shape.text = clip(&cell.value);
        shape.fill = color(&style, "fillColor");
        shape.stroke = color(&style, "strokeColor").or_else(|| color(&style, "fontColor"));
        shape.dashed = flag(&style, "dashed");
        shape.bold = number(&style, "fontStyle").is_some_and(|v| (v as i64) & 1 == 1);
        shape.text_size = match number(&style, "fontSize") {
            Some(size) if size <= 11.0 => TextSize::Small,
            Some(size) if size >= 18.0 => TextSize::Large,
            _ => TextSize::Medium,
        };
        shape.width = width_of(number(&style, "strokeWidth"));
        shape.rotation = number(&style, "rotation").map_or(0.0, |r| r.rem_euclid(360.0));
        shape.align = match style.get("align").copied() {
            Some("left") => Some(Align::Left),
            Some("right") => Some(Align::Right),
            Some("center") => Some(Align::Center),
            _ => None,
        };
        shape.valign = match style.get("verticalAlign").copied() {
            Some("top") => Some(VAlign::Top),
            Some("bottom") => Some(VAlign::Bottom),
            Some("middle") => Some(VAlign::Middle),
            _ => None,
        };
        shapes.insert(cell.id.as_str(), shape.id);
        doc.shapes.push(shape);
    }
    for cell in cells.iter().filter(|cell| cell.edge) {
        if doc.edges.len() >= MAX_EDGES {
            break;
        }
        let style = style_map(&cell.style);
        let (ox, oy) = offset(cell);
        let end = |id: Option<&String>, point: Option<Pt>, side: Option<Side>| -> Option<End> {
            match id.and_then(|id| shapes.get(id.as_str())).and_then(|id| doc.shape(*id)) {
                Some(shape) => Some(End { anchor: side, ..End::on(shape) }),
                None => point.map(|(x, y)| End::at(coord(x + ox), coord(y + oy))),
            }
        };
        let (Some(from), Some(to)) = (
            end(cell.source.as_ref(), cell.source_point, side_of(&style, "exitX", "exitY")),
            end(cell.target.as_ref(), cell.target_point, side_of(&style, "entryX", "entryY")),
        ) else {
            continue;
        };
        let mut edge = Edge::new(from, to);
        let mut label = clip(&cell.value);
        for extra in edge_labels.remove(cell.id.as_str()).unwrap_or_default() {
            if !label.is_empty() {
                label.push('\n');
            }
            label.push_str(&extra);
        }
        edge.label = label.chars().take(MAX_TEXT).collect();
        edge.stroke = color(&style, "strokeColor");
        edge.dashed = flag(&style, "dashed");
        edge.width = width_of(number(&style, "strokeWidth"));
        edge.start_head = head_of(&style, "startArrow", "startFill", Head::None);
        edge.end_head = head_of(&style, "endArrow", "endFill", Head::Arrow);
        let style_name = style.get("edgeStyle").copied().unwrap_or("");
        edge.routing = if flag(&style, "curved") {
            Routing::Curved
        } else if style_name.contains("orthogonal")
            || style_name.contains("elbow")
            || style_name.contains("entityRelation")
        {
            Routing::Elbow
        } else {
            Routing::Straight
        };
        let points: Vec<Pt> =
            cell.points.iter().take(super::MAX_POINTS).map(|(x, y)| (coord(x + ox), coord(y + oy))).collect();
        match (edge.routing, points.as_slice()) {
            (Routing::Straight, _) => edge.points = points,
            // A curve's or an elbow's one bend, as `to_drawio` writes it.
            (_, [point]) => edge.bend = doc.bend_toward(&edge, *point).round(),
            _ => {}
        }
        doc.edges.push(edge);
    }
    if doc.shapes.is_empty() && doc.edges.is_empty() {
        return Err("there's nothing in that file to bring in".into());
    }
    Ok(doc)
}

fn width_of(stroke: Option<f64>) -> LineWidth {
    match stroke {
        Some(w) if w < 1.25 => LineWidth::Thin,
        Some(w) if w >= 3.5 => LineWidth::Heavy,
        Some(w) if w >= 2.0 => LineWidth::Thick,
        _ => LineWidth::Normal,
    }
}

/// Text for an XML attribute.
fn attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#xa;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn head_style(head: Head) -> (&'static str, bool) {
    match head {
        Head::None => ("none", true),
        Head::Arrow => ("classic", true),
        Head::Open => ("open", true),
        Head::Triangle => ("block", false),
        Head::Diamond => ("diamond", true),
        Head::DiamondOpen => ("diamond", false),
        Head::Circle => ("oval", true),
        Head::OnlyOne => ("ERmandOne", false),
        Head::ZeroOne => ("ERzeroToOne", false),
        Head::Many => ("ERmany", false),
        Head::OneMany => ("ERoneToMany", false),
        Head::ZeroMany => ("ERzeroToMany", false),
    }
}

/// A drawing as a `.drawio` file.
pub fn to_drawio(doc: &DiagramDoc, name: &str) -> String {
    let mut out = String::new();
    out.push_str("<mxfile host=\"SandHouse\">\n");
    out.push_str(&format!("  <diagram name=\"{}\" id=\"{}\">\n", attr(name), Uuid::new_v4().simple()));
    out.push_str("    <mxGraphModel grid=\"1\" gridSize=\"10\"><root>\n      <mxCell id=\"0\"/>\n      <mxCell id=\"1\" parent=\"0\"/>\n");
    for shape in &doc.shapes {
        let mut style: Vec<String> = vec![
            match shape.kind {
                ShapeKind::Rect => "rounded=0",
                ShapeKind::Rounded => "rounded=1",
                ShapeKind::Ellipse => "ellipse",
                ShapeKind::Diamond => "rhombus",
                ShapeKind::Parallelogram => "shape=parallelogram;perimeter=parallelogramPerimeter;fixedSize=1",
                ShapeKind::Cylinder => "shape=cylinder3;boundedLbl=1;backgroundOutline=1;size=12",
                ShapeKind::Hexagon => "shape=hexagon;perimeter=hexagonPerimeter2;fixedSize=1",
                ShapeKind::Triangle => "triangle;direction=north",
                ShapeKind::Document => "shape=document;boundedLbl=1",
                ShapeKind::Cloud => "ellipse;shape=cloud",
                ShapeKind::Actor => "shape=umlActor;verticalLabelPosition=bottom;verticalAlign=top;outlineConnect=0",
                ShapeKind::Note => "shape=note;size=16",
                ShapeKind::Text => "text;strokeColor=none;fillColor=none",
                ShapeKind::Container => "swimlane;startSize=28",
                ShapeKind::Icon => {
                    "rounded=1;verticalLabelPosition=bottom;verticalAlign=top;strokeColor=none;fillColor=none"
                }
                ShapeKind::Image => "shape=image;imageAspect=0;verticalLabelPosition=bottom;verticalAlign=top",
            }
            .to_owned(),
            "whiteSpace=wrap".into(),
            "html=0".into(),
        ];
        if let (ShapeKind::Icon, Some(name)) = (shape.kind, &shape.src) {
            style.push(format!("sandhouseIcon={name}"));
        }
        if let (ShapeKind::Image, Some(src)) = (shape.kind, &shape.src)
            && src.starts_with("https://")
        {
            style.push(format!("image={src}"));
        }
        if let Some(fill) = &shape.fill {
            style.push(format!("fillColor={fill}"));
        } else if shape.kind == ShapeKind::Note {
            style.push("fillColor=#fff1a8".into());
        }
        if let Some(stroke) = &shape.stroke {
            style.push(format!("strokeColor={stroke};fontColor={stroke}"));
        }
        if shape.dashed {
            style.push("dashed=1".into());
        }
        if shape.bold {
            style.push("fontStyle=1".into());
        }
        if shape.rotation != 0.0 {
            style.push(format!("rotation={}", shape.rotation));
        }
        style.push(format!("fontSize={}", shape.text_size.px()));
        style.push(format!("strokeWidth={}", shape.width.px()));
        let (align, valign) = shape.text_align();
        style.push(format!("align={};verticalAlign={}", align.slug(), valign.slug()));
        out.push_str(&format!(
            "      <mxCell id=\"{}\" value=\"{}\" style=\"{};\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" as=\"geometry\"/></mxCell>\n",
            shape.id.simple(),
            attr(&shape.text),
            attr(&style.join(";")),
            shape.x,
            shape.y,
            shape.w,
            shape.h,
        ));
    }
    for edge in &doc.edges {
        let (start, start_fill) = head_style(edge.start_head);
        let (end, end_fill) = head_style(edge.end_head);
        let mut style = vec![
            format!("startArrow={start};startFill={}", u8::from(start_fill)),
            format!("endArrow={end};endFill={}", u8::from(end_fill)),
            "html=0".into(),
            format!("strokeWidth={}", edge.width.px()),
        ];
        match edge.routing {
            Routing::Elbow => style.push("edgeStyle=orthogonalEdgeStyle;rounded=0".into()),
            Routing::Curved => style.push("edgeStyle=orthogonalEdgeStyle;curved=1".into()),
            Routing::Straight => {}
        }
        if let Some(stroke) = &edge.stroke {
            style.push(format!("strokeColor={stroke};fontColor={stroke}"));
        }
        if edge.dashed {
            style.push("dashed=1".into());
        }
        for (end, x_key, y_key) in [(&edge.from, "exitX", "exitY"), (&edge.to, "entryX", "entryY")] {
            if let Some(side) = end.anchor {
                let (x, y) = side.at();
                style.push(format!("{x_key}={x};{y_key}={y}"));
            }
        }
        let ends = [(&edge.from, "source", "sourcePoint"), (&edge.to, "target", "targetPoint")];
        let linked: String =
            ends.iter().filter_map(|(end, key, _)| end.shape.map(|id| format!(" {key}=\"{}\"", id.simple()))).collect();
        let mut geometry = String::new();
        for (end, _, point) in ends {
            if end.shape.is_none() {
                geometry.push_str(&format!("<mxPoint x=\"{}\" y=\"{}\" as=\"{point}\"/>", end.x, end.y));
            }
        }
        // A curve's or an elbow's bend goes through one point, as in draw.io.
        let points = match (edge.routing, doc.bend_point(edge)) {
            (Routing::Straight, _) => edge.points.clone(),
            (_, Some(point)) if edge.bend != 0.0 => vec![point],
            _ => Vec::new(),
        };
        if !points.is_empty() {
            geometry.push_str("<Array as=\"points\">");
            for (x, y) in &points {
                geometry.push_str(&format!("<mxPoint x=\"{x}\" y=\"{y}\"/>"));
            }
            geometry.push_str("</Array>");
        }
        out.push_str(&format!(
            "      <mxCell id=\"{}\" value=\"{}\" style=\"{};\" edge=\"1\" parent=\"1\"{linked}><mxGeometry relative=\"1\" as=\"geometry\">{geometry}</mxGeometry></mxCell>\n",
            edge.id.simple(),
            attr(&edge.label),
            attr(&style.join(";")),
        ));
    }
    out.push_str("    </root></mxGraphModel>\n  </diagram>\n</mxfile>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(id: &str, style: &str, value: &str, x: f64, y: f64) -> DrawioCell {
        DrawioCell {
            id: id.into(),
            style: style.into(),
            value: value.into(),
            vertex: true,
            parent: Some("1".into()),
            x,
            y,
            w: 120.0,
            h: 60.0,
            ..Default::default()
        }
    }

    #[test]
    fn shapes_and_arrows_come_in() {
        let mut lane = vertex("lane", "swimlane;startSize=23;", "Backend", 0.0, 0.0);
        lane.w = 400.0;
        lane.h = 300.0;
        let api = DrawioCell {
            parent: Some("lane".into()),
            ..vertex("api", "rounded=1;whiteSpace=wrap;fillColor=#DAE8FC;fontStyle=1;", "API", 20.0, 40.0)
        };
        let db = vertex("db", "shape=cylinder3;whiteSpace=wrap;", "Orders", 500.0, 40.0);
        let decision = vertex("q", "rhombus;whiteSpace=wrap;dashed=1;rotation=45", "Ok?", 500.0, 200.0);
        let edge = DrawioCell {
            id: "e1".into(),
            value: "reads".into(),
            style: "edgeStyle=orthogonalEdgeStyle;endArrow=ERmany;startArrow=diamond;startFill=0;exitX=1;exitY=0.5;"
                .into(),
            edge: true,
            parent: Some("1".into()),
            source: Some("api".into()),
            target: Some("db".into()),
            ..Default::default()
        };
        let loose = DrawioCell {
            id: "e2".into(),
            edge: true,
            parent: Some("1".into()),
            source_point: Some((0.0, 500.0)),
            target_point: Some((100.0, 500.0)),
            points: vec![(50.0, 550.0)],
            ..Default::default()
        };
        let label = DrawioCell { parent: Some("e1".into()), ..vertex("l", "edgeLabel;html=1;", "often", 0.0, 0.0) };
        let doc = from_drawio(&[lane, api, db, decision, edge, loose, label]).unwrap();
        assert_eq!(doc.shapes.len(), 4);
        let api = &doc.shapes[1];
        assert_eq!((api.kind, api.x, api.y, api.bold), (ShapeKind::Rounded, 20.0, 40.0, true));
        assert_eq!(api.fill.as_deref(), Some("#dae8fc"));
        assert_eq!(doc.shapes[0].kind, ShapeKind::Container);
        assert_eq!(doc.shapes[2].kind, ShapeKind::Cylinder);
        assert_eq!(
            (doc.shapes[3].kind, doc.shapes[3].dashed, doc.shapes[3].rotation),
            (ShapeKind::Diamond, true, 45.0)
        );
        let e = &doc.edges[0];
        assert_eq!((e.routing, e.start_head, e.end_head), (Routing::Elbow, Head::DiamondOpen, Head::Many));
        assert_eq!(e.from.anchor, Some(Side::Right));
        assert_eq!(e.label, "reads\noften");
        let l = &doc.edges[1];
        assert_eq!((l.from.shape, l.to.x, l.points.clone()), (None, 100.0, vec![(50.0, 550.0)]));
        assert!(doc.validate().is_ok());
    }

    #[test]
    fn an_empty_page_is_refused() {
        assert!(from_drawio(&[]).is_err());
    }

    #[test]
    fn out_as_a_drawio_file() {
        let a = Shape { text: "Say \"hi\" & <go>".into(), ..Shape::new(ShapeKind::Diamond, 0.0, 0.0, 100.0, 60.0) };
        let b = Shape::new(ShapeKind::Rect, 300.0, 0.0, 100.0, 60.0);
        let mut edge = Edge::new(End::on(&a), End::fixed(&b, Side::Left));
        edge.end_head = Head::OneMany;
        let file = to_drawio(&DiagramDoc { shapes: vec![a.clone(), b], edges: vec![edge] }, "Plan");
        assert!(file.starts_with("<mxfile"));
        assert!(file.contains("rhombus"));
        assert!(file.contains("Say &quot;hi&quot; &amp; &lt;go&gt;"));
        assert!(file.contains(&format!("source=\"{}\"", a.id.simple())));
        assert!(file.contains("endArrow=ERoneToMany"));
        assert!(file.contains("entryX=0;entryY=0.5"));
    }

    #[test]
    fn icons_and_bends_come_back() {
        let icon = Shape { src: Some("database".into()), ..Shape::new(ShapeKind::Icon, 0.0, 0.0, 48.0, 48.0) };
        let b = Shape::new(ShapeKind::Rect, 300.0, 0.0, 100.0, 60.0);
        let edge = Edge { routing: Routing::Curved, bend: -80.0, ..Edge::new(End::on(&icon), End::on(&b)) };
        let doc = DiagramDoc { shapes: vec![icon.clone(), b.clone()], edges: vec![edge.clone()] };
        let file = to_drawio(&doc, "Plan");
        assert!(file.contains("sandhouseIcon=database"));
        let bend = doc.bend_point(&edge).unwrap();
        assert!(file.contains(&format!("<mxPoint x=\"{}\" y=\"{}\"/>", bend.0, bend.1)), "{file}");

        // As the browser reads that file back.
        let cells = [
            DrawioCell { w: 48.0, h: 48.0, ..vertex("i", "rounded=1;sandhouseIcon=database;", "", 0.0, 0.0) },
            DrawioCell { w: 100.0, h: 60.0, ..vertex("b", "rounded=0;", "", 300.0, 0.0) },
            DrawioCell {
                id: "e".into(),
                style: "edgeStyle=orthogonalEdgeStyle;curved=1;".into(),
                edge: true,
                parent: Some("1".into()),
                source: Some("i".into()),
                target: Some("b".into()),
                points: vec![bend],
                ..Default::default()
            },
        ];
        let back = from_drawio(&cells).unwrap();
        assert_eq!((back.shapes[0].kind, back.shapes[0].src.as_deref()), (ShapeKind::Icon, Some("database")));
        assert_eq!(back.edges[0].routing, Routing::Curved);
        assert!((back.edges[0].bend - -80.0).abs() <= 1.0, "{}", back.edges[0].bend);
    }
}
