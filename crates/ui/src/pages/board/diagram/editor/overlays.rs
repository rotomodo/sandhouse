//! What's drawn over the canvas, in screen pixels: the right-click menu,
//! the keyboard shortcuts, more shapes and icons, bringing a drawing in
//! (Mermaid, draw.io), choosing a shape's link and following it, and where
//! others' pointers are.

use std::collections::HashSet;

use dioxus::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{Ed, Overlay, Presence, Pt, ed::FLOWS, focus_canvas, keys::SHORTCUTS, panels::ShapeButton};
use crate::{
    components::{
        ErrorLine, PresenceCard,
        icon::{self, Icon},
        take_picked_files, use_mutation,
    },
    error_text, item_route,
    pages::board::diagram::icons,
};
use models::{
    diagram::{DrawioCell, Shape, ShapeKind, from_drawio, from_mermaid, is_web_address},
    item::{ItemRef, LinkTarget},
};

/// The right-click menu, at `at` in the stage.
#[component]
pub(super) fn ContextMenu(ed: Ed, at: (f64, f64)) -> Element {
    let selected = ed.selected.read().clone();
    let doc = ed.doc.read();
    let shapes: Vec<&Shape> = selected.iter().filter_map(|id| doc.shape(*id)).collect();
    let single = if selected.len() == 1 { selected.first().copied() } else { None };
    let single_shape = single.filter(|id| doc.shape(*id).is_some());
    let locked = !shapes.is_empty() && shapes.iter().all(|s| s.locked);
    let movable = shapes.iter().filter(|s| !s.locked).count();
    let any_shapes = !shapes.is_empty();
    drop(shapes);
    drop(doc);
    let grouped = ed.grouped();
    let can_paste = ed.clipboard.read().is_some();
    let can = ed.can_edit;
    let (_, _, width, height) = *ed.frame.read();
    // Kept on screen.
    let (left, top) = (at.0.min(width - 230.0).max(4.0), at.1.min(height - 360.0).max(4.0));
    let close = move || {
        ed.open(None);
        focus_canvas(ed.uid);
    };
    let item = move |label: &'static str, keys: &'static str, run: fn(Ed)| {
        rsx! {
            button {
                class: "dg-menu-item",
                r#type: "button",
                role: "menuitem",
                onclick: move |_| {
                    close();
                    run(ed);
                },
                span { "{label}" }
                if !keys.is_empty() {
                    kbd { "{keys}" }
                }
            }
        }
    };
    rsx! {
        div {
            class: "dg-menu",
            role: "menu",
            style: "left: {left}px; top: {top}px;",
            onpointerdown: move |event| event.stop_propagation(),
            oncontextmenu: move |event| event.prevent_default(),
            if !selected.is_empty() {
                if can && single.is_some() {
                    {item("Write in it", "Enter", |ed: Ed| {
                        if let Some(id) = ed.selected.peek().first().copied() {
                            ed.edit_text(id);
                        }
                    })}
                }
                if can && single_shape.is_some() && ed.home.is_some() {
                    {item("Link…", "", |ed: Ed| ed.open(Some(Overlay::Link)))}
                }
                if can {
                    {item("Cut", "Ctrl+X", |ed: Ed| {
                        ed.copy();
                        ed.delete_selected();
                    })}
                }
                {item("Copy", "Ctrl+C", |ed: Ed| ed.copy())}
                if can {
                    {item("Duplicate", "Ctrl+D", |ed: Ed| ed.duplicate())}
                    div { class: "dg-menu-sep" }
                    if movable >= 2 && !grouped {
                        {item("Group", "Ctrl+G", |ed: Ed| ed.group())}
                    }
                    if grouped {
                        {item("Ungroup", "Ctrl+Shift+G", |ed: Ed| ed.ungroup())}
                    }
                    if any_shapes {
                        if locked {
                            {item("Unlock", "Ctrl+Shift+L", |ed: Ed| ed.toggle_lock())}
                        } else {
                            {item("Lock", "Ctrl+Shift+L", |ed: Ed| ed.toggle_lock())}
                        }
                        {item("Bring to front", "Ctrl+]", |ed: Ed| ed.reorder(true))}
                        {item("Send to back", "Ctrl+[", |ed: Ed| ed.reorder(false))}
                        {item("Turn a quarter", "", |ed: Ed| ed.rotate_quarter())}
                    }
                    if movable >= 2 {
                        {item("Tidy up, top to bottom", "", |ed: Ed| ed.tidy(FLOWS[0].0))}
                        {item("Tidy up, left to right", "", |ed: Ed| ed.tidy(FLOWS[1].0))}
                    }
                    div { class: "dg-menu-sep" }
                    {item("Delete", "Del", |ed: Ed| ed.delete_selected())}
                }
            } else {
                if can && can_paste {
                    {item("Paste", "Ctrl+V", |ed: Ed| ed.paste())}
                }
                {item("Select all", "Ctrl+A", |ed: Ed| ed.select_all())}
                if can {
                    {item("Tidy up everything, top to bottom", "", |ed: Ed| ed.tidy(FLOWS[0].0))}
                    {item("Tidy up everything, left to right", "", |ed: Ed| ed.tidy(FLOWS[1].0))}
                }
                div { class: "dg-menu-sep" }
                {item("Fit the whole diagram", "Shift+1", |ed: Ed| ed.fit())}
                // No keyboard on a touch screen, so no shortcuts (and
                // the items above don't show theirs: `diagrams.css`).
                div { class: "for-mouse",
                    {item("Keyboard shortcuts", "?", |ed: Ed| ed.open(Some(Overlay::Help)))}
                }
            }
        }
    }
}

/// The keyboard shortcuts (`keys::SHORTCUTS`).
#[component]
pub(super) fn HelpSheet(ed: Ed) -> Element {
    rsx! {
        div {
            class: "dg-sheet",
            role: "dialog",
            "aria-label": "Keyboard shortcuts",
            onpointerdown: move |event| event.stop_propagation(),
            div { class: "dg-sheet-head",
                h2 { "Keyboard shortcuts" }
                p { class: "dg-sheet-note", "On a Mac, Ctrl is ⌘." }
                button { class: "dg-icon-button", r#type: "button", "aria-label": "Close", onclick: move |_| {
                        ed.open(None);
                        focus_canvas(ed.uid);
                    },
                    Icon { paths: icon::CLOSE, size: 16 }
                }
            }
            div { class: "dg-sheet-body",
                for (title, keys) in SHORTCUTS.iter() {
                    section { key: "{title}",
                        h3 { "{title}" }
                        dl {
                            for (key, what) in keys.iter() {
                                div { key: "{key}",
                                    dt { kbd { "{key}" } }
                                    dd { "{what}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Every shape, the icons, and a picture to upload: from the toolbar's
/// More.
#[component]
pub(super) fn ShapesFlyout(ed: Ed) -> Element {
    let group = icons::GROUPS[*ed.icon_group.read() % icons::GROUPS.len()];
    let mut uploading = use_signal(|| false);
    let upload = move |event: FormEvent| {
        take_picked_files(&event, move |files| {
            let (Some(home), Some(file)) = (ed.home, files.into_iter().next()) else {
                return;
            };
            if file.size() > models::post::POST_IMAGE_MAX_BYTES as u64 {
                let mb = models::post::POST_IMAGE_MAX_BYTES / (1024 * 1024);
                return ed.say(format!("That file is too big; pictures can be up to {mb} MB"));
            }
            uploading.set(true);
            spawn(async move {
                match api::images::upload_diagram_image(home.board, home.diagram, file.into()).await {
                    Ok(src) => {
                        ed.insert_shape(
                            Shape { src: Some(src), ..Shape::new(ShapeKind::Image, 0.0, 0.0, 1.0, 1.0) },
                            None,
                        );
                        ed.open(None);
                        focus_canvas(ed.uid);
                    }
                    Err(err) => ed.say(format!("Couldn't add the picture: {}", error_text(&err))),
                }
                uploading.set(false);
            });
        })
    };
    rsx! {
        div { class: "dg-flyout", role: "dialog", "aria-label": "More shapes", onpointerdown: move |event| event.stop_propagation(),
            p { class: "dg-panel-label", "Shapes" }
            div { class: "dg-flyout-grid",
                for kind in ShapeKind::ALL.into_iter().filter(|k| !matches!(k, ShapeKind::Icon | ShapeKind::Image)) {
                    ShapeButton { key: "{kind:?}", ed, kind }
                }
            }
            div { class: "dg-icons-head",
                button {
                    class: "dg-icon-button",
                    r#type: "button",
                    title: "Previous icons",
                    "aria-label": "Previous icons",
                    onclick: move |_| ed.turn_icons(-1),
                    Icon { paths: icon::CHEVRON_LEFT, size: 14 }
                }
                p { class: "dg-panel-label", "aria-live": "polite", "{group.title}" }
                button {
                    class: "dg-icon-button",
                    r#type: "button",
                    title: "Next icons",
                    "aria-label": "Next icons",
                    onclick: move |_| ed.turn_icons(1),
                    Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                }
            }
            div { class: "dg-flyout-grid",
                for name in group.icons.iter().copied() {
                    button {
                        key: "{name}",
                        class: "dg-tool",
                        r#type: "button",
                        title: icons::label(name),
                        "aria-label": "Add the {icons::label(name)} icon",
                        onclick: move |_| {
                            let shape = Shape {
                                src: Some(name.to_owned()),
                                text: icons::label(name).to_owned(),
                                ..Shape::new(ShapeKind::Icon, 0.0, 0.0, 1.0, 1.0)
                            };
                            ed.insert_shape(shape, None);
                            ed.open(None);
                            focus_canvas(ed.uid);
                        },
                        Icon { paths: icons::paths(name), size: 20 }
                    }
                }
            }
            if ed.home.is_some() {
                label { class: "button button-ghost button-small dg-flyout-upload",
                    Icon { paths: icon::IMAGE, size: 14 }
                    if uploading() { "Adding the picture…" } else { "Add a picture…" }
                    input { r#type: "file", accept: "image/*", hidden: true, disabled: uploading(), onchange: upload }
                }
            }
        }
    }
}

/// How the browser read a draw.io file.
#[derive(Deserialize)]
struct DrawioRead {
    error: Option<String>,
    cells: Option<Vec<DrawioCell>>,
}

/// Reads a draw.io file's first page (sent as text) into its cells, unpacking
/// it if it's compressed. Labels written as HTML are read as plain text, in a
/// document of their own that runs nothing and loads nothing.
const DRAWIO_JS: &str = r#"
const xml = await dioxus.recv();
const parse = (t) => new DOMParser().parseFromString(t, 'text/xml');
const bad = { error: "That doesn't look like a draw.io file." };
let file = parse(xml);
if (file.querySelector('parsererror')) return bad;
let model = file.querySelector('mxGraphModel');
if (!model) {
  const page = file.querySelector('diagram');
  if (!page) return bad;
  try {
    const bytes = Uint8Array.from(atob(page.textContent.trim()), c => c.charCodeAt(0));
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
    const text = decodeURIComponent(await new Response(stream).text());
    model = parse(text).querySelector('mxGraphModel');
  } catch (_) {
    return { error: "Couldn't unpack that draw.io file." };
  }
  if (!model) return bad;
}
const plain = (value, style) => {
  if (!value) return '';
  if (!/(^|;)html=1/.test(style || '')) return value;
  const html = value.replace(/<br\s*\/?>/gi, '\n').replace(/<\/(div|p|li)>/gi, '\n');
  return (new DOMParser().parseFromString(html, 'text/html').body.textContent || '').replace(/\n+$/, '');
};
const num = (v) => { const n = parseFloat(v); return Number.isFinite(n) ? n : 0; };
const point = (p) => p ? [num(p.getAttribute('x')), num(p.getAttribute('y'))] : null;
const cells = [];
for (const node of model.querySelectorAll('root > *')) {
  let cell = node, id = node.getAttribute('id'), label = node.getAttribute('value');
  if (node.tagName !== 'mxCell') {
    cell = node.querySelector(':scope > mxCell');
    if (!cell) continue;
    label = node.getAttribute('label') ?? '';
  }
  const style = cell.getAttribute('style') || '';
  const geometry = cell.querySelector(':scope > mxGeometry');
  const points = geometry ? [...geometry.querySelectorAll(':scope > Array[as="points"] > mxPoint')].map(point) : [];
  cells.push({
    id: id || '',
    value: plain(label, style),
    style,
    vertex: cell.getAttribute('vertex') === '1',
    edge: cell.getAttribute('edge') === '1',
    parent: cell.getAttribute('parent'),
    source: cell.getAttribute('source'),
    target: cell.getAttribute('target'),
    x: num(geometry?.getAttribute('x')),
    y: num(geometry?.getAttribute('y')),
    w: num(geometry?.getAttribute('width')),
    h: num(geometry?.getAttribute('height')),
    points,
    source_point: point(geometry?.querySelector(':scope > mxPoint[as="sourcePoint"]')),
    target_point: point(geometry?.querySelector(':scope > mxPoint[as="targetPoint"]')),
  });
}
return { cells };
"#;

/// Bringing in a Mermaid flowchart (pasted) or a draw.io file.
#[component]
pub(super) fn ImportDialog(ed: Ed) -> Element {
    let mut source = use_signal(String::new);
    // Reading a draw.io file; what's wrong with what's brought in.
    let reading = use_mutation();
    let add_mermaid = move |_| match from_mermaid(&source.peek()) {
        Ok(doc) => {
            ed.bring_in(doc);
            ed.open(None);
            focus_canvas(ed.uid);
        }
        Err(err) => reading.fail(crate::components::download::sentence(&err.0)),
    };
    let read_drawio = move |event: FormEvent| {
        take_picked_files(&event, move |files| {
            let Some(file) = files.into_iter().next() else {
                return;
            };
            if file.size() > 20 * 1024 * 1024 {
                return reading.fail("That file is too big to bring in.");
            }
            let read = async move {
                let text = file.read_string().await.map_err(|_| "Couldn't read that file.".to_owned())?;
                let script = document::eval(DRAWIO_JS);
                script.send(text).map_err(|_| "Couldn't read that file.".to_owned())?;
                let read: DrawioRead = script.join().await.map_err(|_| "Couldn't read that file.".to_owned())?;
                if let Some(err) = read.error {
                    return Err(err);
                }
                from_drawio(&read.cells.unwrap_or_default())
                    .map_err(|err| crate::components::download::sentence(&err.0))
            };
            reading.run(read, move |doc| {
                ed.bring_in(doc);
                ed.open(None);
                focus_canvas(ed.uid);
            });
        })
    };
    rsx! {
        div { class: "dg-flyout dg-import", role: "dialog", "aria-label": "Bring in a drawing", onpointerdown: move |event| event.stop_propagation(),
            p { class: "dg-panel-label", "Mermaid flowchart" }
            textarea {
                class: "dg-import-text",
                rows: "7",
                placeholder: "flowchart TD\n  A[Start] --> B{{Is it ready?}}\n  B -->|Yes| C[Ship it]\n  B -->|No| A",
                "aria-label": "Mermaid flowchart",
                initial_value: source.peek().clone(),
                oninput: move |event| {
                    source.set(event.value());
                    reading.clear();
                },
                onkeydown: move |event| event.stop_propagation(),
            }
            button { class: "button button-primary button-small", r#type: "button", disabled: source().trim().is_empty(), onclick: add_mermaid,
                "Add to the diagram"
            }
            p { class: "dg-panel-label", "draw.io file" }
            label { class: "button button-ghost button-small dg-flyout-upload",
                Icon { paths: icon::UPLOAD, size: 14 }
                if reading.busy() { "Reading it…" } else { "Choose a .drawio file…" }
                input { r#type: "file", accept: ".drawio,.xml,application/xml,text/xml", hidden: true, disabled: reading.busy(), onchange: read_drawio }
            }
            ErrorLine { error: reading.error(), class: "dg-import-error" }
        }
    }
}

/// Choosing where the selected shape's link goes: something on the board
/// (searched by title, as `/link` in a page does) or a web address.
#[component]
pub(super) fn LinkEditor(ed: Ed) -> Element {
    let Some(home) = ed.home else {
        return rsx! {};
    };
    let mut query = use_signal(String::new);
    let mut found = use_signal(Vec::<LinkTarget>::new);
    let mut asked = use_signal(|| 0u64);
    // Searches as it's typed, keeping only the latest answer.
    let mut search = move |text: String| {
        let ask = *asked.peek() + 1;
        asked.set(ask);
        spawn(async move {
            crate::sleep(200).await;
            if *asked.peek() != ask {
                return;
            }
            if let Ok(targets) = api::items::find_link_targets(home.board, home.source(), text).await
                && *asked.peek() == ask
            {
                found.set(targets);
            }
        });
    };
    use_hook(move || search(String::new()));
    let choose = move |link: String| {
        ed.restyle(move |shape| shape.link = Some(link.clone()), |_| {});
        ed.open(None);
        focus_canvas(ed.uid);
    };
    let typed = query();
    let web = is_web_address(typed.trim()).then(|| typed.trim().to_owned());
    rsx! {
        div { class: "dg-flyout dg-link-editor", role: "dialog", "aria-label": "Link", onpointerdown: move |event| event.stop_propagation(),
            p { class: "dg-panel-label", "Link to" }
            input {
                class: "dg-link-input",
                r#type: "text",
                placeholder: "Search pages, diagrams… or paste a web address",
                "aria-label": "Search, or a web address",
                initial_value: query.peek().clone(),
                autofocus: true,
                oninput: move |event| {
                    query.set(event.value());
                    search(event.value());
                },
                onkeydown: move |event| {
                    event.stop_propagation();
                    if event.key() == Key::Named(NamedKey::Escape) {
                        ed.open(None);
                    }
                },
            }
            ul { class: "dg-link-results",
                if let Some(url) = web {
                    li {
                        button { class: "dg-menu-item", r#type: "button", onclick: move |_| choose(url.clone()),
                            Icon { paths: icon::LINK_OUT, size: 14 }
                            span { "Link to this web address" }
                        }
                    }
                }
                for target in found() {
                    li { key: "{target.item.id}",
                        button {
                            class: "dg-menu-item",
                            r#type: "button",
                            onclick: {
                                let href = target.item.href();
                                move |_| choose(href.clone())
                            },
                            span { "{target.shown_title()}" }
                            span { class: "dg-link-kind", "{target.item.kind.label()}" }
                        }
                    }
                }
            }
        }
    }
}

/// Where the selected shape's link goes, under it: click to follow it.
#[component]
pub(super) fn LinkChip(ed: Ed, link: String, at: (f64, f64)) -> Element {
    let style = format!("left: {}px; top: {}px;", at.0, at.1);
    if let Some(item) = ItemRef::parse(&link) {
        let target = ed.links.read().get(&item).cloned();
        return match target {
            Some(Some(target)) => rsx! {
                Link { class: "dg-link-chip", style, to: item_route(&target, false),
                    Icon { paths: icon::LINK, size: 12 }
                    span { "{target.shown_title()}" }
                }
            },
            Some(None) => rsx! {
                span { class: "dg-link-chip dg-link-gone", style, "No longer visible" }
            },
            None => rsx! {
                span { class: "dg-link-chip", style, "…" }
            },
        };
    }
    let shown = link.split("://").nth(1).unwrap_or(&link).trim_end_matches('/').to_owned();
    rsx! {
        a { class: "dg-link-chip", style, href: "{link}", target: "_blank", rel: "noopener noreferrer",
            Icon { paths: icon::LINK_OUT, size: 12 }
            span { "{shown}" }
        }
    }
}

/// How far from a pointer's tip, in screen px, the mouse is over it: its
/// 16px arrow, and a little around it.
const POINTER_REACH: (f64, f64) = (-4.0, 20.0);

/// Whose pointer is at `client` (the mouse), if anyone's. Worked out from
/// where they are rather than by hovering them, which would keep the
/// canvas under them from being clicked.
pub(super) fn pointer_under(ed: Ed, client: Pt) -> Option<Uuid> {
    let others = ed.others.peek();
    if others.is_empty() {
        return None;
    }
    let (left, top, _, _) = *ed.frame.peek();
    let (mx, my) = (client.0 - left, client.1 - top);
    let (from, to) = POINTER_REACH;
    others
        .iter()
        .rev()
        .find(|other| {
            let (x, y) = ed.to_stage((other.x, other.y));
            (x + from..=x + to).contains(&mx) && (y + from..=y + to).contains(&my)
        })
        .map(|other| other.person.id)
}

/// Where everyone else's pointer is, in their color, with their card
/// while the mouse is over it (`hovered`, `pointer_under`).
#[component]
pub(super) fn Pointers(ed: Ed, others: Vec<Presence>, hovered: Option<Uuid>) -> Element {
    let _ = ed.view.read();
    rsx! {
        for other in others {
            {
                let (x, y) = ed.to_stage((other.x, other.y));
                let shown = hovered == Some(other.person.id);
                rsx! {
                    div {
                        key: "{other.person.id}",
                        class: "dg-pointer",
                        style: "left: {x}px; top: {y}px; --who: {other.person.color};",
                        svg { width: "16", height: "16", view_box: "0 0 16 16", "aria-hidden": "true",
                            path { d: "M1 1l5 14 2-6 6-2Z", fill: "var(--who)", stroke: "white", stroke_width: "1" }
                        }
                        if shown {
                            PresenceCard { person: other.person.clone() }
                        }
                    }
                }
            }
        }
    }
}

/// Looks up where the shapes' links to things on the board go, again
/// whenever the set of them changes.
pub(super) fn use_link_lookup(ed: Ed) {
    let mut asked = use_signal(HashSet::<ItemRef>::new);
    use_effect(move || {
        let Some(home) = ed.home else {
            return;
        };
        let refs: HashSet<ItemRef> =
            ed.doc.read().shapes.iter().filter_map(|s| s.link.as_deref().and_then(ItemRef::parse)).collect();
        if refs.is_empty() || *asked.peek() == refs {
            return;
        }
        asked.set(refs.clone());
        spawn(async move {
            let list: Vec<ItemRef> = refs.into_iter().collect();
            if let Ok(linked) = api::items::resolve_links(home.board, home.source(), list, Vec::new()).await {
                let mut links = ed.links;
                let mut map = links.peek().clone();
                for found in linked {
                    map.insert(found.item, found.target);
                }
                links.set(map);
            }
        });
    });
}
