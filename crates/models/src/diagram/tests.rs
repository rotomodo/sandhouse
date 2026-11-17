//! The drawing's own tests; geometry's are here too, as they need whole
//! drawings.
use super::*;
use crate::slug::testing::*;

fn rect(x: f64, y: f64) -> Shape {
    Shape::new(ShapeKind::Rect, x, y, 100.0, 50.0)
}

#[test]
fn arrows_stop_at_the_outline() {
    let shape = rect(0.0, 0.0);
    assert_eq!(shape.boundary_point((500.0, 25.0)), (100.0, 25.0));
    assert_eq!(shape.boundary_point((50.0, -500.0)), (50.0, 0.0));
    let ellipse = Shape { kind: ShapeKind::Ellipse, ..shape.clone() };
    let (x, y) = ellipse.boundary_point((50.0, 500.0));
    assert!((x - 50.0).abs() < 1e-9 && (y - 50.0).abs() < 1e-9);
    let diamond = Shape { kind: ShapeKind::Diamond, ..shape };
    let (x, y) = diamond.boundary_point((500.0, 25.0));
    assert!((x - 100.0).abs() < 1e-9 && (y - 25.0).abs() < 1e-9);
}

#[test]
fn elbows_turn_halfway() {
    let a = rect(0.0, 0.0);
    let b = rect(300.0, 200.0);
    let mut doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
    let edge = Edge::new(End::on(&a), End::on(&b));
    doc.edges.push(edge.clone());
    assert_eq!(doc.route(&edge), vec![(100.0, 25.0), (200.0, 25.0), (200.0, 225.0), (300.0, 225.0)]);
    assert_eq!(doc.label_point(&edge), (200.0, 125.0));
    let straight = Edge { routing: Routing::Straight, ..edge };
    assert_eq!(doc.route(&straight).len(), 2);
}

#[test]
fn an_elbow_bends_by_moving_its_middle_run() {
    let (a, b) = (rect(0.0, 0.0), rect(300.0, 200.0));
    let edge = Edge { bend: -50.0, ..Edge::new(End::on(&a), End::on(&b)) };
    let doc = DiagramDoc { shapes: vec![a, b], edges: vec![edge.clone()] };
    assert_eq!(doc.route(&edge), vec![(100.0, 25.0), (150.0, 25.0), (150.0, 225.0), (300.0, 225.0)]);
    assert_eq!(doc.bend_point(&edge), Some((150.0, 125.0)));
    assert_eq!(doc.bend_toward(&edge, (230.0, 999.0)), 30.0);
    // Lined up, there's no middle run to move.
    let (c, d) = (rect(0.0, 0.0), rect(300.0, 0.0));
    let flat = Edge::new(End::on(&c), End::on(&d));
    let doc = DiagramDoc { shapes: vec![c, d], edges: vec![flat.clone()] };
    assert_eq!(doc.bend_point(&flat), None);
}

#[test]
fn curves_leave_square_and_bend_through_their_handle() {
    let (a, b) = (rect(0.0, 0.0), rect(300.0, 200.0));
    let edge = Edge { routing: Routing::Curved, ..Edge::new(End::on(&a), End::on(&b)) };
    let doc = DiagramDoc { shapes: vec![a, b], edges: vec![edge.clone()] };
    let route = doc.route(&edge);
    assert!(route.len() > 10, "smooth: many points");
    assert_eq!(route[0], (100.0, 25.0));
    assert_eq!(route[route.len() - 1], (300.0, 225.0));
    // Leaves the right side going right, arrives at the left going right.
    assert!(route[1].0 > route[0].0 && (route[1].1 - route[0].1).abs() < (route[1].0 - route[0].0));
    let n = route.len();
    assert!(route[n - 1].0 > route[n - 2].0);
    // Unbent, the middle's halfway; dragging the handle anywhere bends
    // it so the handle lands level with the pointer, sideways.
    let (mx, my) = doc.bend_point(&edge).unwrap();
    assert!((mx - 200.0).abs() < 1e-9 && (my - 125.0).abs() < 1e-9);
    let bend = doc.bend_toward(&edge, (150.0, 175.0));
    let bent = Edge { bend, ..edge };
    let (bx, by) = doc.bend_point(&bent).unwrap();
    assert!((bx - 150.0).abs() < 1e-6 && (by - 175.0).abs() < 1e-6, "{bx},{by}");
    assert!(bend > 0.0, "below the line going right is to its right");
    // Two arrows back and forth, bent apart, don't overlap.
    let back =
        Edge { bend: 40.0, ..Edge { routing: Routing::Curved, ..Edge::new(End::at(0.0, 0.0), End::at(200.0, 0.0)) } };
    let doc = DiagramDoc::default();
    assert!((doc.bend_point(&back).unwrap().1 - 40.0).abs() < 1e-9);
    assert!(distance_to_route(&doc.route(&back), (100.0, 40.0)) < 1.0);
}

#[test]
fn bends_are_checked_and_left_out_when_none() {
    let edge = Edge::new(End::at(0.0, 0.0), End::at(5.0, 5.0));
    assert!(!serde_json::to_string(&edge).unwrap().contains("bend"));
    let wild = DiagramDoc { shapes: vec![], edges: vec![Edge { bend: f64::INFINITY, ..edge }] };
    assert!(wild.validate().is_err());
}

#[test]
fn removing_a_shape_takes_its_arrows() {
    let (a, b) = (rect(0.0, 0.0), rect(300.0, 0.0));
    let edge = Edge::new(End::on(&a), End::on(&b));
    let loose = Edge::new(End::at(0.0, 0.0), End::at(5.0, 5.0));
    let mut doc = DiagramDoc { shapes: vec![a.clone(), b], edges: vec![edge, loose.clone()] };
    doc.remove(&HashSet::from([a.id]));
    assert_eq!(doc.shapes.len(), 1);
    assert_eq!(doc.edges, vec![loose]);
}

#[test]
fn validation_catches_bad_diagrams() {
    let a = rect(0.0, 0.0);
    let ok = DiagramDoc { shapes: vec![a.clone()], edges: vec![] };
    assert!(ok.validate().is_ok());
    let twice = DiagramDoc { shapes: vec![a.clone(), a.clone()], edges: vec![] };
    assert!(twice.validate().is_err());
    let nan = DiagramDoc { shapes: vec![Shape { x: f64::NAN, ..a.clone() }], edges: vec![] };
    assert!(nan.validate().is_err());
    let tiny = DiagramDoc { shapes: vec![Shape { w: 0.0, ..a.clone() }], edges: vec![] };
    assert!(tiny.validate().is_err());
    let color = DiagramDoc { shapes: vec![Shape { fill: Some("red".into()), ..a.clone() }], edges: vec![] };
    assert!(color.validate().is_err());
    let fine = DiagramDoc { shapes: vec![Shape { fill: Some("#ffAA00".into()), ..a.clone() }], edges: vec![] };
    assert!(fine.validate().is_ok());
    let ghost = Edge::new(End { shape: Some(Uuid::new_v4()), x: 0.0, y: 0.0, anchor: None }, End::at(1.0, 1.0));
    let dangling = DiagramDoc { shapes: vec![a], edges: vec![ghost] };
    assert!(dangling.validate().is_err());
}

#[test]
fn merging_keeps_both_peoples_changes() {
    let (a, b, c) = (rect(0.0, 0.0), rect(200.0, 0.0), rect(400.0, 0.0));
    let base = DiagramDoc { shapes: vec![a.clone(), b.clone(), c.clone()], edges: vec![] };

    // I move a and add d; they rename b and remove c.
    let d = rect(0.0, 300.0);
    let mut mine = base.clone();
    mine.shape_mut(a.id).unwrap().x = 50.0;
    mine.shapes.push(d.clone());
    let mut theirs = base.clone();
    theirs.shape_mut(b.id).unwrap().text = "Server".into();
    theirs.shapes.retain(|shape| shape.id != c.id);

    let merged = DiagramDoc::merge(&base, &mine, &theirs);
    let ids: Vec<Uuid> = merged.shapes.iter().map(|shape| shape.id).collect();
    assert_eq!(ids, vec![a.id, b.id, d.id]);
    assert_eq!(merged.shape(a.id).unwrap().x, 50.0);
    assert_eq!(merged.shape(b.id).unwrap().text, "Server");
}

#[test]
fn merging_my_removal_wins_and_takes_arrows() {
    let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
    let base = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
    let mut mine = base.clone();
    mine.shapes.retain(|shape| shape.id != a.id);
    // They drew an arrow from a to b meanwhile.
    let mut theirs = base.clone();
    theirs.edges.push(Edge::new(End::on(&a), End::on(&b)));
    let merged = DiagramDoc::merge(&base, &mine, &theirs);
    assert_eq!(merged.shapes.len(), 1);
    assert!(merged.edges.is_empty());
}

#[test]
fn merging_what_i_added_keeps_its_place() {
    let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
    let base = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![] };
    let new = rect(5.0, 5.0);
    let mut mine = base.clone();
    mine.shapes.insert(1, new.clone());
    let merged = DiagramDoc::merge(&base, &mine, &base);
    let ids: Vec<Uuid> = merged.shapes.iter().map(|shape| shape.id).collect();
    assert_eq!(ids, vec![a.id, new.id, b.id]);
    let mut first = base.clone();
    first.shapes.insert(0, new.clone());
    let merged = DiagramDoc::merge(&base, &first, &base);
    assert_eq!(merged.shapes[0].id, new.id);
}

#[test]
fn distance_to_a_bent_line() {
    let route = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
    assert_eq!(distance_to_route(&route, (5.0, 3.0)), 3.0);
    assert_eq!(distance_to_route(&route, (12.0, 5.0)), 2.0);
    assert_eq!(distance_to_route(&route, (-4.0, 3.0)), 5.0);
    // A route that's a single point.
    assert_eq!(distance_to_route(&[(0.0, 0.0), (0.0, 0.0)], (3.0, 4.0)), 5.0);
}

#[test]
fn a_part_takes_the_arrows_it_can() {
    let (a, b, c) = (rect(0.0, 0.0), rect(200.0, 0.0), rect(400.0, 0.0));
    let ab = Edge::new(End::on(&a), End::on(&b));
    let bc = Edge::new(End::on(&b), End::on(&c));
    let loose = Edge::new(End::at(0.0, 300.0), End::at(50.0, 300.0));
    let half = Edge::new(End::on(&a), End::at(0.0, 400.0));
    let doc = DiagramDoc {
        shapes: vec![a.clone(), b.clone(), c],
        edges: vec![ab.clone(), bc.clone(), loose.clone(), half.clone()],
    };

    // a and b: the arrow between them comes along, not b's to c, nor
    // a's loose one unless it's picked too.
    let part = doc.part(&HashSet::from([a.id, b.id]));
    assert_eq!(part.shapes, vec![a.clone(), b.clone()]);
    assert_eq!(part.edges, vec![ab]);
    let part = doc.part(&HashSet::from([a.id, half.id]));
    assert_eq!(part.edges, vec![half.clone()]);
    // A picked arrow stuck to a shape left out stays behind.
    assert!(doc.part(&HashSet::from([bc.id])).edges.is_empty());
    assert!(doc.part(&HashSet::from([half.id])).edges.is_empty());
    assert_eq!(doc.part(&HashSet::from([loose.id])).edges, vec![loose]);
}

#[test]
fn copies_get_new_ids_and_keep_their_arrows() {
    let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
    let ab = Edge::new(End::on(&a), End::on(&b));
    // Stuck to a shape that isn't in what's copied: comes loose.
    let out = Edge::new(End::on(&a), End { shape: Some(Uuid::new_v4()), x: 7.0, y: 8.0, anchor: None });
    let doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![ab.clone(), out] };
    let copy = doc.copied((20.0, 30.0));
    assert_eq!(copy.shapes.len(), 2);
    assert!(copy.shapes.iter().all(|shape| shape.id != a.id && shape.id != b.id));
    assert_eq!((copy.shapes[0].x, copy.shapes[0].y), (20.0, 30.0));
    assert_eq!(copy.edges[0].from.shape, Some(copy.shapes[0].id));
    assert_eq!(copy.edges[0].to.shape, Some(copy.shapes[1].id));
    assert_ne!(copy.edges[0].id, ab.id);
    assert_eq!(copy.edges[1].to, End::at(27.0, 38.0));
    // Pasted in beside the original, it's still a valid drawing.
    let original = DiagramDoc { edges: vec![ab], ..doc.clone() };
    let mut both = original.clone();
    let copy = original.copied((20.0, 30.0));
    both.shapes.extend(copy.shapes);
    both.edges.extend(copy.edges);
    assert!(both.validate().is_ok());
}

#[test]
fn restacking_keeps_the_order_among_those_moved() {
    let (a, b, c, d) = (rect(0.0, 0.0), rect(1.0, 0.0), rect(2.0, 0.0), rect(3.0, 0.0));
    let mut doc = DiagramDoc { shapes: vec![a.clone(), b.clone(), c.clone(), d.clone()], edges: vec![] };
    let ids = |doc: &DiagramDoc| doc.shapes.iter().map(|shape| shape.id).collect::<Vec<_>>();
    doc.restack(&HashSet::from([a.id, c.id]), true);
    assert_eq!(ids(&doc), vec![b.id, d.id, a.id, c.id]);
    doc.restack(&HashSet::from([d.id, c.id]), false);
    assert_eq!(ids(&doc), vec![d.id, c.id, b.id, a.id]);
}

#[test]
fn within_takes_only_what_fits_whole() {
    let (a, b) = (rect(0.0, 0.0), rect(200.0, 0.0));
    let ab = Edge::new(End::on(&a), End::on(&b));
    let loose = Edge::new(End::at(10.0, 100.0), End::at(60.0, 100.0));
    let doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![ab.clone(), loose.clone()] };
    assert_eq!(doc.within((-10.0, -10.0), (110.0, 110.0)), vec![a.id, loose.id]);
    // Dragged up and to the left: the same.
    assert_eq!(doc.within((110.0, 110.0), (-10.0, -10.0)), vec![a.id, loose.id]);
    assert_eq!(doc.within((-10.0, -10.0), (390.0, 110.0)), vec![a.id, b.id, ab.id, loose.id]);
    assert!(doc.within((0.0, 0.0), (50.0, 50.0)).is_empty());
}

#[test]
fn slugs_round_trip_and_are_the_wire_names() {
    round_trips::<ShapeKind>();
    round_trips::<TextSize>();
    round_trips::<Arrow>();
    round_trips::<Routing>();
    serializes_as(Routing::Curved, "\"curved\"");
    serde_is_slug::<ShapeKind>();
    serde_is_slug::<TextSize>();
    serde_is_slug::<Arrow>();
    serde_is_slug::<Routing>();
    serializes_as(ShapeKind::Parallelogram, "\"parallelogram\"");
    serializes_as(Arrow::None, "\"none\"");
    serializes_as(Routing::Elbow, "\"elbow\"");
    round_trips::<Head>();
    round_trips::<LineWidth>();
    round_trips::<Align>();
    round_trips::<VAlign>();
    round_trips::<Side>();
    serde_is_slug::<Head>();
    serde_is_slug::<LineWidth>();
    serde_is_slug::<Align>();
    serde_is_slug::<VAlign>();
    serde_is_slug::<Side>();
    serializes_as(Head::DiamondOpen, "\"diamond-open\"");
}

#[test]
fn docs_read_with_defaults() {
    let json = r#"{"shapes":[{"id":"00000000-0000-0000-0000-000000000001","kind":"rect","x":1,"y":2,"w":30,"h":40}]}"#;
    let doc: DiagramDoc = serde_json::from_str(json).unwrap();
    assert_eq!(doc.shapes[0].text_size, TextSize::Medium);
    assert!(doc.edges.is_empty());
}

#[test]
fn old_arrows_read_as_heads_and_heads_write_arrow_too() {
    let json =
        r#"{"id":"00000000-0000-0000-0000-000000000009","from":{"x":0,"y":0},"to":{"x":5,"y":5},"arrow":"both"}"#;
    let edge: Edge = serde_json::from_str(json).unwrap();
    assert_eq!((edge.start_head, edge.end_head), (Head::Arrow, Head::Arrow));
    let plain: Edge = serde_json::from_str(&json.replace(r#","arrow":"both""#, "")).unwrap();
    assert_eq!((plain.start_head, plain.end_head), (Head::None, Head::Arrow));
    // Heads other than arrows are written out, with `arrow` as near as it
    // goes for apps from before.
    let er = Edge { start_head: Head::OnlyOne, end_head: Head::ZeroMany, ..plain.clone() };
    let written = serde_json::to_value(&er).unwrap();
    assert_eq!(written["arrow"], "both");
    assert_eq!(written["start_head"], "only-one");
    assert_eq!(serde_json::from_value::<Edge>(written).unwrap(), er);
    // Plain arrows stay as they always were.
    let written = serde_json::to_value(&plain).unwrap();
    assert_eq!(written["arrow"], "end");
    assert!(written.get("end_head").is_none() && written.get("points").is_none());
}

#[test]
fn turned_shapes_are_hit_and_met_where_they_are() {
    // A tall thin bar turned a quarter: lying flat.
    let bar = Shape { rotation: 90.0, ..Shape::new(ShapeKind::Rect, 40.0, 0.0, 20.0, 100.0) };
    assert!(bar.contains((5.0, 50.0)) && !bar.contains((50.0, 5.0)));
    let (x, y, w, h) = bar.aabb();
    assert!((x - 0.0).abs() < 1e-9 && (y - 40.0).abs() < 1e-9 && (w - 100.0).abs() < 1e-9 && (h - 20.0).abs() < 1e-9);
    let (bx, by) = bar.boundary_point((500.0, 50.0));
    assert!((bx - 100.0).abs() < 1e-9 && (by - 50.0).abs() < 1e-9);
    // Its top is now its right.
    assert_eq!(bar.anchor_dir(Side::Top), (1.0, 0.0));
    let (ax, ay) = bar.anchor_point(Side::Top);
    assert!((ax - 100.0).abs() < 1e-9 && (ay - 50.0).abs() < 1e-9);
}

#[test]
fn polygons_meet_arrows_on_their_slopes() {
    let triangle = Shape::new(ShapeKind::Triangle, 0.0, 0.0, 100.0, 100.0);
    // Straight up from the middle: the tip.
    let (x, y) = triangle.boundary_point((50.0, -500.0));
    assert!((x - 50.0).abs() < 1e-9 && y.abs() < 1e-9);
    // Out to the right: on the right slope, halfway down.
    let (x, y) = triangle.boundary_point((500.0, 50.0));
    assert!((x - 75.0).abs() < 1e-9 && (y - 50.0).abs() < 1e-9);
}

#[test]
fn fixed_ends_leave_by_their_side() {
    let (a, b) = (rect(0.0, 0.0), rect(300.0, 0.0));
    // From a's top to b's top: up, across and down, not straight across.
    let edge = Edge::new(End::fixed(&a, Side::Top), End::fixed(&b, Side::Top));
    let doc = DiagramDoc { shapes: vec![a.clone(), b.clone()], edges: vec![edge.clone()] };
    let route = doc.route(&edge);
    assert_eq!(route, vec![(50.0, 0.0), (50.0, -20.0), (350.0, -20.0), (350.0, 0.0)]);
    // The handle moves the top run.
    assert_eq!(doc.bend_point(&edge), Some((200.0, -20.0)));
    let bent = Edge { bend: doc.bend_toward(&edge, (0.0, -60.0)), ..edge };
    assert_eq!(doc.route(&bent)[1], (50.0, -60.0));
    // A fixed straight arrow starts at the side's middle.
    let straight = Edge { routing: Routing::Straight, ..Edge::new(End::fixed(&a, Side::Bottom), End::on(&b)) };
    assert_eq!(doc.route(&straight)[0], (50.0, 50.0));
}

#[test]
fn straight_arrows_go_through_their_points() {
    let (a, b) = (rect(0.0, 0.0), rect(300.0, 0.0));
    let edge = Edge { routing: Routing::Straight, points: vec![(150.0, 200.0)], ..Edge::new(End::on(&a), End::on(&b)) };
    let doc = DiagramDoc { shapes: vec![a, b], edges: vec![edge.clone()] };
    let route = doc.route(&edge);
    assert_eq!(route.len(), 3);
    assert_eq!(route[1], (150.0, 200.0));
    // Leaving toward the bend, not the other shape: out of the bottom.
    assert_eq!(route[0].1, 50.0);
}

#[test]
fn groups_and_containers_take_their_own() {
    let group = Uuid::new_v4();
    let a = Shape { group: Some(group), ..rect(0.0, 0.0) };
    let b = Shape { group: Some(group), ..rect(200.0, 0.0) };
    let c = rect(400.0, 0.0);
    let frame = Shape::new(ShapeKind::Container, -50.0, -50.0, 400.0, 200.0);
    let doc = DiagramDoc { shapes: vec![frame.clone(), a.clone(), b.clone(), c.clone()], edges: vec![] };
    assert_eq!(doc.group_of(a.id), vec![a.id, b.id]);
    assert_eq!(doc.group_of(c.id), vec![c.id]);
    // a and b are inside it and over it; c sticks out.
    assert_eq!(doc.contained(frame.id), vec![a.id, b.id]);
    // Copies get a group of their own.
    let copy = doc.part(&HashSet::from([a.id, b.id])).copied((10.0, 10.0));
    assert_eq!(copy.shapes[0].group, copy.shapes[1].group);
    assert_ne!(copy.shapes[0].group, Some(group));
}

#[test]
fn locked_shapes_stay_out_of_a_box() {
    let a = Shape { locked: true, ..rect(0.0, 0.0) };
    let doc = DiagramDoc { shapes: vec![a], edges: vec![] };
    assert!(doc.within((-10.0, -10.0), (200.0, 200.0)).is_empty());
}

#[test]
fn links_and_sources_are_checked() {
    let page = format!("item:page/{}", Uuid::new_v4());
    for (link, ok) in [
        (page.as_str(), true),
        ("https://example.com/x", true),
        ("javascript:alert(1)", false),
        ("https://", false),
        ("ftp://x", false),
        ("https://example.com/a b", false),
    ] {
        let doc = DiagramDoc { shapes: vec![Shape { link: Some(link.into()), ..rect(0.0, 0.0) }], edges: vec![] };
        assert_eq!(doc.validate().is_ok(), ok, "{link}");
    }
    let icon = |name: &str| DiagramDoc {
        shapes: vec![Shape { src: Some(name.into()), ..Shape::new(ShapeKind::Icon, 0.0, 0.0, 50.0, 50.0) }],
        edges: vec![],
    };
    assert!(icon("server").validate().is_ok());
    assert!(icon("nope").validate().is_err());
    let picture = |src: &str| DiagramDoc {
        shapes: vec![Shape { src: Some(src.into()), ..Shape::new(ShapeKind::Image, 0.0, 0.0, 50.0, 50.0) }],
        edges: vec![],
    };
    assert!(picture("/api/board-files/abc").validate().is_ok());
    assert!(picture("javascript:x").validate().is_err());
    assert!(picture("https://example.com/a.png").validate().is_ok());
    assert!(picture("http://example.com/a.png").validate().is_err());
    assert!(picture("https://example.com/a b.png").validate().is_err());
    // Only item links go to the database's list.
    let doc = DiagramDoc {
        shapes: vec![
            Shape { link: Some(page.clone()), ..rect(0.0, 0.0) },
            Shape { link: Some("https://x.org".into()), ..rect(0.0, 0.0) },
        ],
        edges: vec![],
    };
    assert_eq!(doc.link_text(), format!("[]({page})"));
}
