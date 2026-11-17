//! Mermaid flowcharts (`graph TD`, `flowchart LR`, …) made into a drawing
//! to go on editing: each node a shape of the kind its brackets say, each
//! link an arrow, laid out in rows the way the chart flows (`layout`), and
//! each subgraph a container around what's in it.
//!
//! Only flowcharts: the other kinds of Mermaid chart (sequence, class,
//! state, …) don't come out as boxes and arrows.

use std::collections::{HashMap, HashSet};

use super::{
    DiagramDoc, Edge, End, Head, LineWidth, MAX_EDGES, MAX_SHAPES, MAX_TEXT, Routing, Shape, ShapeKind,
    layout::{Flow, arrange},
};
use crate::text::Invalid;

/// A flowchart as a drawing, with its top left at the origin; or why it
/// can't be one.
pub fn from_mermaid(source: &str) -> Result<DiagramDoc, Invalid> {
    let mut lines = statements(source);
    let first = lines.next().ok_or("there's nothing to bring in")?;
    let mut words = first.split_whitespace();
    let flow = match words.next() {
        Some("graph" | "flowchart") => match words.next().unwrap_or("TD") {
            "LR" => Flow::Right,
            "RL" => Flow::Left,
            "BT" => Flow::Up,
            _ => Flow::Down,
        },
        _ => {
            return Err(
                "only Mermaid flowcharts (starting \"graph\" or \"flowchart\") can be made into a diagram".into()
            );
        }
    };
    let mut chart = Chart::default();
    let mut subgraphs: Vec<(String, Vec<String>)> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for line in lines {
        let keyword = line.split_whitespace().next().unwrap_or("");
        match keyword {
            "subgraph" => {
                let rest = line["subgraph".len()..].trim();
                let title = match rest.find(['[', '"']) {
                    Some(at) => unquote(rest[at..].trim_start_matches('[').trim_end_matches(']')),
                    None => rest.to_owned(),
                };
                subgraphs.push((title, Vec::new()));
                open.push(subgraphs.len() - 1);
            }
            "end" => {
                open.pop();
            }
            "classDef" | "class" | "style" | "linkStyle" | "click" | "direction" | "accTitle" | "accDescr" => {}
            _ => {
                let named = chart.statement(line)?;
                if let Some(&at) = open.last() {
                    for id in named {
                        if !subgraphs[at].1.contains(&id) {
                            subgraphs[at].1.push(id);
                        }
                    }
                }
            }
        }
    }
    if chart.shapes.is_empty() {
        return Err("the flowchart has no nodes".into());
    }
    if chart.shapes.len() > MAX_SHAPES || chart.edges.len() > MAX_EDGES {
        return Err("that flowchart is too big for one diagram".into());
    }
    let mut doc = DiagramDoc { shapes: chart.shapes, edges: chart.edges };
    arrange(&mut doc, &HashSet::new(), flow);
    // Subgraphs, drawn behind, around what's in them.
    let mut boxes = Vec::new();
    for (title, members) in subgraphs {
        let inside: Vec<&Shape> =
            members.iter().filter_map(|id| chart.ids.get(id)).filter_map(|id| doc.shape(*id)).collect();
        if inside.is_empty() {
            continue;
        }
        let pad = 24.0;
        let x0 = inside.iter().map(|s| s.x).fold(f64::INFINITY, f64::min) - pad;
        let y0 = inside.iter().map(|s| s.y).fold(f64::INFINITY, f64::min) - pad - 28.0;
        let x1 = inside.iter().map(|s| s.x + s.w).fold(f64::NEG_INFINITY, f64::max) + pad;
        let y1 = inside.iter().map(|s| s.y + s.h).fold(f64::NEG_INFINITY, f64::max) + pad;
        let mut container = Shape::new(ShapeKind::Container, x0, y0, x1 - x0, y1 - y0);
        container.text = clip(&title);
        boxes.push(container);
    }
    // Biggest first, so a subgraph inside another is drawn over it.
    boxes.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
    doc.shapes.splice(0..0, boxes);
    // Top left at the origin.
    if let Some((x, y, _, _)) = doc.bounds() {
        for shape in &mut doc.shapes {
            shape.x -= x;
            shape.y -= y;
        }
    }
    Ok(doc)
}

#[derive(Default)]
struct Chart {
    shapes: Vec<Shape>,
    edges: Vec<Edge>,
    /// Mermaid's node ids, to the shapes made for them.
    ids: HashMap<String, uuid::Uuid>,
}

/// A link between nodes, as written.
struct Link {
    start: Head,
    end: Head,
    dashed: bool,
    thick: bool,
    label: String,
}

impl Chart {
    /// Takes in one statement: nodes, and links between them. Returns the
    /// Mermaid ids it named, for the subgraph it's in.
    fn statement(&mut self, line: &str) -> Result<Vec<String>, Invalid> {
        let mut rest = line.trim();
        let mut named = Vec::new();
        let mut previous: Vec<String> = Vec::new();
        let mut pending: Option<Link> = None;
        loop {
            // One node or more, joined by `&`.
            let mut group = Vec::new();
            loop {
                let (id, after) = self.node(rest).ok_or_else(|| format!("can't read \"{}\"", clip_line(line)))?;
                group.push(id);
                rest = after.trim_start();
                match rest.strip_prefix('&') {
                    Some(after) => rest = after.trim_start(),
                    None => break,
                }
            }
            if let Some(link) = pending.take() {
                for from in &previous {
                    for to in &group {
                        self.link(from, to, &link);
                    }
                }
            }
            named.extend(group.iter().cloned());
            previous = group;
            if rest.is_empty() {
                break;
            }
            let (link, after) = parse_link(rest).ok_or_else(|| format!("can't read \"{}\"", clip_line(line)))?;
            pending = Some(link);
            rest = after.trim_start();
        }
        Ok(named)
    }

    /// Reads a node (`A`, `A[text]`, `A((text))`, …) at the start of `s`,
    /// adding its shape the first time it's seen (or giving it the text and
    /// look the first mention left out), and returns its id and what's
    /// after it.
    fn node<'a>(&mut self, s: &'a str) -> Option<(String, &'a str)> {
        // Letters, digits, `_` and `-`, but not a `-` that starts a link.
        let mut end = s.len();
        for (i, c) in s.char_indices() {
            let link = ["--", "-.", "-="].iter().any(|start| s[i..].starts_with(start));
            if !(c.is_alphanumeric() || c == '_' || (c == '-' && !link)) {
                end = i;
                break;
            }
        }
        if end == 0 {
            return None;
        }
        let id = s[..end].to_owned();
        let after = &s[end..];
        let shaped = [
            ("([", "])", ShapeKind::Rounded),
            ("((", "))", ShapeKind::Ellipse),
            ("[(", ")]", ShapeKind::Cylinder),
            ("[[", "]]", ShapeKind::Rect),
            ("{{", "}}", ShapeKind::Hexagon),
            ("[/", "/]", ShapeKind::Parallelogram),
            ("[\\", "\\]", ShapeKind::Parallelogram),
            ("[/", "\\]", ShapeKind::Parallelogram),
            ("[\\", "/]", ShapeKind::Parallelogram),
            ("[", "]", ShapeKind::Rect),
            ("(", ")", ShapeKind::Rounded),
            ("{", "}", ShapeKind::Diamond),
            (">", "]", ShapeKind::Rect),
        ]
        .into_iter()
        .find_map(|(open, close, kind)| {
            let inner = after.strip_prefix(open)?;
            let at = inner.find(close)?;
            Some((kind, &inner[..at], &inner[at + close.len()..]))
        });
        let (kind, text, after) = match shaped {
            Some((kind, text, after)) => (Some(kind), Some(unquote(text)), after),
            None => (None, None, after),
        };
        match self.ids.get(&id).copied() {
            Some(existing) => {
                if let (Some(kind), Some(text), Some(shape)) =
                    (kind, text, self.shapes.iter_mut().find(|s| s.id == existing))
                {
                    shape.kind = kind;
                    shape.text = clip(&text);
                    resize(shape);
                }
            }
            None => {
                let kind = kind.unwrap_or(ShapeKind::Rect);
                let mut shape = Shape::new(kind, 0.0, 0.0, 100.0, 60.0);
                shape.text = clip(&text.unwrap_or_else(|| id.clone()));
                resize(&mut shape);
                self.ids.insert(id.clone(), shape.id);
                self.shapes.push(shape);
            }
        }
        Some((id, after))
    }

    fn link(&mut self, from: &str, to: &str, link: &Link) {
        let (Some(a), Some(b)) = (self.ids.get(from), self.ids.get(to)) else {
            return;
        };
        let (Some(a), Some(b)) = (self.shapes.iter().find(|s| s.id == *a), self.shapes.iter().find(|s| s.id == *b))
        else {
            return;
        };
        let mut edge = Edge::new(End::on(a), End::on(b));
        edge.start_head = link.start;
        edge.end_head = link.end;
        edge.dashed = link.dashed;
        edge.width = if link.thick { LineWidth::Thick } else { LineWidth::Normal };
        edge.label = clip(&link.label);
        edge.routing = Routing::Elbow;
        self.edges.push(edge);
    }
}

/// A link at the start of `s` (`-->`, `---`, `-.->`, `==>`, `<-->`,
/// `--o`, `-- text -->`, `-->|text|`), and what's after it.
fn parse_link(s: &str) -> Option<(Link, &str)> {
    let s = s.trim_start();
    let marker = |c: char| match c {
        '<' | '>' => Some(Head::Arrow),
        'o' => Some(Head::Circle),
        'x' => Some(Head::Arrow),
        _ => None,
    };
    let is_line = |c: char| matches!(c, '-' | '=' | '.');
    let mut chars = s.char_indices().peekable();
    let mut start = Head::None;
    if let Some(&(_, c)) = chars.peek()
        && let Some(head) = marker(c)
        && s[c.len_utf8()..].starts_with(is_line)
    {
        start = head;
        chars.next();
    }
    let from = chars.peek()?.0;
    let run_end = s[from..].find(|c: char| !is_line(c)).map_or(s.len(), |at| from + at);
    let run = &s[from..run_end];
    if run.len() < 2 {
        return None;
    }
    let mut rest = &s[run_end..];
    let mut label = String::new();
    let mut line = run.to_owned();
    // `-- text -->`: the label between two runs.
    if matches!(run, "--" | "-." | "==") && rest.starts_with(char::is_whitespace) {
        let closers = ["-->", "---", ".->", "-.-", "==>", "==="];
        let at = closers.iter().filter_map(|closer| rest.find(closer)).min()?;
        label = rest[..at].trim().to_owned();
        let after = &rest[at..];
        let close_end = after.find(|c: char| !is_line(c)).unwrap_or(after.len());
        line.push_str(&after[..close_end]);
        rest = &after[close_end..];
    }
    let mut end = Head::None;
    if let Some(c) = rest.chars().next()
        && let Some(head) = marker(c)
        && c != '<'
    {
        // `o` and `x` only right after the line and before a space, or
        // they'd be the next node's id.
        let next = rest[c.len_utf8()..].chars().next();
        if c == '>' || next.is_none_or(char::is_whitespace) {
            end = head;
            rest = &rest[c.len_utf8()..];
        }
    }
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('|') {
        Some(inner) => {
            let at = inner.find('|')?;
            label = unquote(&inner[..at]);
            &inner[at + 1..]
        }
        None => rest,
    };
    Some((Link { start, end, dashed: line.contains('.'), thick: line.contains('='), label }, rest))
}

/// The statements: lines (or `;`-separated parts), without comments or
/// blanks.
fn statements(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .map(|line| line.split("%%").next().unwrap_or(""))
        .flat_map(|line| line.split(';'))
        .map(str::trim)
        .filter(|line| !line.is_empty())
}

/// Text without the quotes around it, with `<br>` as a new line.
fn unquote(text: &str) -> String {
    let text = text.trim();
    let text = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(text);
    text.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n")
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn clip_line(line: &str) -> String {
    let short: String = line.chars().take(40).collect();
    if short.len() < line.len() { format!("{short}…") } else { short }
}

/// Room for its text: wider for longer lines, taller for more of them.
fn resize(shape: &mut Shape) {
    let lines = shape.text.lines().count().max(1) as f64;
    let longest = shape.text.lines().map(|line| line.chars().count()).max().unwrap_or(0) as f64;
    let (w, h) = (longest * 8.0 + 40.0, lines * 20.0 + 30.0);
    let (w, h) = match shape.kind {
        ShapeKind::Diamond => (w * 1.5, h * 1.5),
        ShapeKind::Ellipse => (w * 1.2, h * 1.2),
        ShapeKind::Cylinder => (w, h + 20.0),
        _ => (w, h),
    };
    shape.w = w.clamp(100.0, 320.0).round();
    shape.h = h.clamp(50.0, 200.0).round();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(doc: &DiagramDoc, text: &str) -> Shape {
        doc.shapes.iter().find(|s| s.text == text).cloned().unwrap_or_else(|| panic!("no shape {text:?}"))
    }

    #[test]
    fn nodes_take_their_brackets_shape() {
        let doc = from_mermaid(
            "flowchart TD\n  A[Start] --> B{Is it?}\n  B -->|Yes| C((Done))\n  B -- No --> D[(Orders)]\n  D -.-> E[/Input/]\n  E ==> F{{Prep}}\n  F --- G([Stadium])",
        )
        .unwrap();
        assert_eq!(text_of(&doc, "Start").kind, ShapeKind::Rect);
        assert_eq!(text_of(&doc, "Is it?").kind, ShapeKind::Diamond);
        assert_eq!(text_of(&doc, "Done").kind, ShapeKind::Ellipse);
        assert_eq!(text_of(&doc, "Orders").kind, ShapeKind::Cylinder);
        assert_eq!(text_of(&doc, "Input").kind, ShapeKind::Parallelogram);
        assert_eq!(text_of(&doc, "Prep").kind, ShapeKind::Hexagon);
        assert_eq!(text_of(&doc, "Stadium").kind, ShapeKind::Rounded);
        assert_eq!(doc.edges.len(), 6);
        let labels: Vec<&str> = doc.edges.iter().map(|e| e.label.as_str()).collect();
        assert!(labels.contains(&"Yes") && labels.contains(&"No"), "{labels:?}");
        let dashed = doc.edges.iter().find(|e| e.dashed).unwrap();
        assert_eq!(dashed.end_head, Head::Arrow);
        assert!(doc.edges.iter().any(|e| e.width == LineWidth::Thick));
        assert!(doc.edges.iter().any(|e| e.end_head == Head::None), "--- has no head");
        assert!(doc.validate().is_ok());
    }

    #[test]
    fn chains_ampersands_and_semicolons() {
        let doc = from_mermaid("graph LR; A --> B --> C; A & B --> D").unwrap();
        assert_eq!(doc.shapes.len(), 4);
        assert_eq!(doc.edges.len(), 4);
        // Left to right.
        assert!(text_of(&doc, "A").x < text_of(&doc, "B").x && text_of(&doc, "B").x < text_of(&doc, "C").x);
    }

    #[test]
    fn a_later_mention_can_give_the_text() {
        let doc = from_mermaid("graph TD\nA --> B\nB[Billing service]").unwrap();
        assert_eq!(doc.shapes.len(), 2);
        assert_eq!(text_of(&doc, "Billing service").kind, ShapeKind::Rect);
    }

    #[test]
    fn heads_both_ways_and_circles() {
        let doc = from_mermaid("graph TD\nA <--> B\nB --o C").unwrap();
        assert_eq!((doc.edges[0].start_head, doc.edges[0].end_head), (Head::Arrow, Head::Arrow));
        assert_eq!(doc.edges[1].end_head, Head::Circle);
    }

    #[test]
    fn subgraphs_become_containers_behind() {
        let doc = from_mermaid("flowchart TD\nsubgraph one [Backend]\n  A --> B\nend\nB --> C").unwrap();
        let container = &doc.shapes[0];
        assert_eq!((container.kind, container.text.as_str()), (ShapeKind::Container, "Backend"));
        let a = text_of(&doc, "A");
        assert!(container.x <= a.x && container.y <= a.y && container.x + container.w >= a.x + a.w);
        assert!(doc.contained(container.id).contains(&a.id));
        assert!(!doc.contained(container.id).contains(&text_of(&doc, "C").id));
    }

    #[test]
    fn other_charts_and_rubbish_are_refused() {
        assert!(from_mermaid("sequenceDiagram\nA->>B: hi").is_err());
        assert!(from_mermaid("").is_err());
        assert!(from_mermaid("graph TD\n -->").is_err());
    }
}
