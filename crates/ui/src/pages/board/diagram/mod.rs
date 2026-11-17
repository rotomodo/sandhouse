//! Diagram spaces: boxes and arrows, drawn together, draw.io style.
//!
//! - `/boards/<id>/s/<space>` (`DiagramSpace`, here): the space's diagrams,
//!   each as a card with a thumbnail of it, and the editor's ⋯ menu
//!   (`DocMenu`) on hovering or right-clicking it.
//! - `/boards/<id>/diagrams/<diagram>` (`DiagramPage`, here): one, in the
//!   editor (`editor/`), which keeps it on the device as it goes
//!   (`device_docs`) and takes in what others draw at the same time.
//!
//! Drawing is `canvas.rs`, shared by the editor and the thumbnails.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    doc_space::{
        DocCard, DocMenu, DocPageMissing, DocTitle, DocTrashed, ErrorBanner, NewButton, SpaceHead, back_to_space,
        create_doc, rename_doc, use_space_docs,
    },
    folders::FolderBar,
    page::SpaceCrumb,
    pages_space::when_edited,
    use_board,
};
use crate::{
    Route,
    components::{
        DropdownAction, EmptyState, ErrorLine, Loading, Mutation, SaveStatusBadge, TitleField, ago, download, icon,
        use_mutation,
    },
    device_docs::{DeviceDocs, DocHere, SaveLine, use_device_doc, use_device_docs, use_doc_meta},
    keyed,
};
use models::{
    board::Permission,
    diagram::{DIAGRAM, DiagramFile, MAX_TITLE, to_drawio},
    space::Space,
    space_doc::Kind,
    sync::DocMeta,
};

mod canvas;
mod editor;
mod icons;

pub(crate) use canvas::DiagramThumb;
use editor::DiagramEditor;
pub(crate) use editor::{DiagramCanvas, DiagramState, use_diagram_state};

/// What a diagram's ⋯ says it holds.
const MENU_LABEL: &str = "Rename, duplicate and more";

/// `/boards/<id>/s/<space>` for a diagram space: its diagrams, in
/// `folder` if one's open.
#[component]
pub fn DiagramSpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menus.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    // As they are on this device.
    let docs = use_device_docs();
    let diagrams = use_space_docs(space_id, &DIAGRAM, folder);

    let add = move |_: MouseEvent| {
        let file = DiagramFile { title: "Untitled diagram".into(), ..DiagramFile::default() };
        match create_doc(docs, board, space_id, folder, &DIAGRAM, &file) {
            Ok(diagram) => {
                navigator().push(Route::DiagramPage { id: board, diagram });
            }
            Err(err) => adding.fail(format!("Couldn't add a diagram: {err}")),
        }
    };

    let body = if !diagrams.listed {
        rsx! { Loading {} }
    } else if diagrams.empty {
        rsx! {
            EmptyState { icon: icon::DIAGRAM, title: "No diagrams yet",
                action: rsx! {
                    if can_edit {
                        NewButton { label: "New diagram", onclick: add }
                    }
                },
                "Draw flowcharts, system maps, org charts and sketches together: drop in boxes, "
                "join them with arrows, write in them. Everyone on the board sees changes as they're made."
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            div { class: "dg-cards",
                for diagram in diagrams.here {
                    DiagramCard { key: "{diagram.id}", diagram, errors: adding, on_change: move |_| docs.refresh(board) }
                }
            }
        }
    };

    rsx! {
        SpaceHead { space: space.clone(), errors: adding,
            actions: rsx! {
                if can_edit {
                    NewButton { label: "New diagram", onclick: add }
                }
            },
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A diagram in the space's list, with its ⋯ (`DocMenu`) in the corner on
/// hovering it, and on right-clicking it. Renaming it there turns its title
/// into a box to type in; trashing it reloads the list (`on_change`). What
/// goes wrong goes to `errors`.
#[component]
fn DiagramCard(diagram: DocMeta, errors: Mutation, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = diagram.id;
    let mut renaming = use_signal(|| false);
    // Its drawing, for the thumbnail.
    let file = use_device_doc::<DiagramFile>(board, id);
    let title = diagram.title.clone();
    let edited = when_edited(&ago(diagram.updated_at));
    let by = diagram.updated_by.and_then(|user| ctx.member_name(user));
    rsx! {
        DocCard {
            doc: id,
            route: Route::DiagramPage { id: board, diagram: id },
            class: "card dg-card",
            renaming: renaming(),
            inside: rsx! {
                div { class: "dg-card-thumb",
                    if let Some(file) = file {
                        DiagramThumb { doc: file.doc }
                    }
                }
                div { class: "dg-card-text",
                    if renaming() {
                        TitleField {
                            title: title.clone(),
                            label: "Diagram title",
                            max: MAX_TITLE,
                            on_done: move |next: Option<String>| {
                                renaming.set(false);
                                if let Some(next) = next {
                                    rename_doc(docs, board, id, next, errors);
                                }
                            },
                        }
                    } else {
                        span { class: "dg-card-title", "{title}" }
                    }
                    span { class: "dg-card-meta",
                        "Edited {edited}"
                        if let Some(by) = by { " by {by}" }
                    }
                }
            },
            menu: rsx! {
                DocMenu {
                    doc: id,
                    space: diagram.space,
                    parent: diagram.parent,
                    title: title.clone(),
                    route: Route::DiagramPage { id: board, diagram: id },
                    place: "card",
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::DiagramPage { id: board, diagram: copy });
                    },
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            },
        }
    }
}

/// Downloads the diagram as `format`, failing into `menu`. A picture is
/// what's drawn on the editor's canvas; a draw.io file is what's saved.
fn export(docs: DeviceDocs, board: Uuid, diagram: Uuid, title: &str, format: Export, menu: Mutation) {
    let name = file_name(title, format.extension());
    let saved = docs.peek_value::<DiagramFile>(board, diagram);
    spawn(async move {
        let done = match format {
            Export::Drawio => match saved {
                Some(found) => download::save_text(&name, "application/xml", to_drawio(&found.doc, &found.title)).await,
                None => Err("Couldn't get the diagram".to_owned()),
            },
            Export::Svg | Export::Png => {
                let script = document::eval(EXPORT_JS);
                let made = match script.send((editor::canvas_id(diagram), format == Export::Png)) {
                    Ok(()) => script.join::<Option<String>>().await.ok().flatten(),
                    Err(_) => None,
                };
                match made {
                    None => Err("Couldn't make the picture; try again".to_owned()),
                    Some(png) if format == Export::Png => download::save_base64(&name, "image/png", png).await,
                    Some(svg) => download::save_text(&name, "image/svg+xml", svg).await,
                }
            }
        };
        if let Err(err) = done {
            menu.fail(err);
        }
    });
}

/// `/boards/<id>/diagrams/<diagram>`: a diagram, to draw on.
#[component]
pub fn DiagramPage(id: Uuid, diagram: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let docs = use_device_docs();
    let here = use_doc_meta(id, diagram);
    let status = use_signal(SaveLine::default);
    // The ⋯ menu's duplicate, and the rest; they fail into the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);

    let found = match here {
        DocHere::Here(found) if found.kind == DIAGRAM.name() => found,
        here => {
            let gone = !matches!(here, DocHere::Waiting);
            return rsx! { DocPageMissing { heading: "Diagram", noun: "diagram", icon: icon::DIAGRAM, gone } };
        }
    };
    let can_edit = ctx.can_change(&found);
    let can_delete = ctx.can_in(found.space, Permission::Delete);
    let title = found.title.clone();
    let space_id = found.space;
    // Downloads save what's drawn on the canvas, so only here.
    let downloads = rsx! {
        for to in Export::ALL {
            DropdownAction {
                key: "{to.extension()}",
                icon: icon::DOWNLOAD,
                label: to.label(),
                onclick: {
                    let title = title.clone();
                    move |_| export(docs, id, diagram, &title, to, menu)
                },
            }
        }
    };

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SaveStatusBadge { line: status(), class: "dg-status" }
                DocMenu {
                    doc: diagram,
                    space: space_id,
                    title: title.clone(),
                    route: Route::DiagramPage { id, diagram },
                    place: "head",
                    trashed: found.trashed_at.is_some(),
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::DiagramPage { id, diagram: copy });
                    },
                    extra: downloads,
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| back_to_space(ctx, space_id),
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            DocTitle {
                title: title.clone(),
                label: "Diagram title",
                max: MAX_TITLE,
                can_edit,
                renaming,
                on_rename: move |next| rename_doc(docs, id, diagram, next, menu),
            }
        }
        if let Some(at) = found.trashed_at {
            DocTrashed { board: id, doc: diagram, at, can_delete, noun: "diagram", delete_prompt: "Delete it for good?" }
        }
        ErrorBanner { mutation: menu }
        // Keyed by whether it can be changed too, so the editor starts over
        // once it's out of the trash.
        {keyed(rsx! { DiagramEditor { key: "{diagram}-{can_edit}", board: id, diagram, can_edit, status_out: status } })}
    }
}

/// What a diagram downloads as.
#[derive(Clone, Copy, PartialEq)]
enum Export {
    Png,
    Svg,
    Drawio,
}

impl Export {
    /// In the order the ⋯ offers them.
    const ALL: [Export; 3] = [Export::Png, Export::Svg, Export::Drawio];

    fn extension(self) -> &'static str {
        match self {
            Export::Png => "png",
            Export::Svg => "svg",
            Export::Drawio => "drawio",
        }
    }

    /// Its line in the ⋯.
    fn label(self) -> &'static str {
        match self {
            Export::Png => "Download as PNG",
            Export::Svg => "Download as SVG",
            Export::Drawio => "Download for draw.io",
        }
    }
}

/// A script that answers with what's on the canvas (whose id it's sent,
/// with whether it's wanted as a PNG) as an SVG file, or a PNG's base64:
/// without handles, fitted to the drawing, with the theme's colors written
/// in so it looks the same anywhere. `null` if the canvas isn't there.
///
/// Text in the editor is HTML (wrapped in `foreignObject`), which other
/// programs don't draw and a PNG can't hold; so each line, as it's wrapped
/// on screen, becomes an SVG `text` where it sits. Pictures are written in,
/// as other programs can't fetch them from here.
const EXPORT_JS: &str = r#"
const [canvas, png] = await dioxus.recv();
const live = document.getElementById(canvas);
if (!live) return null;
const NS = 'http://www.w3.org/2000/svg';
const probe = document.createElement('span');
live.parentElement.appendChild(probe);
const resolve = (v) => { probe.style.color = v; return getComputedStyle(probe).color; };
const bg = resolve('var(--bg)');
const layer = resolve('var(--layer)');

// Each text box's lines, as wrapped on screen, in its own coordinates.
const lines = (box) => {
  const div = box.firstElementChild;
  const node = div && [...div.childNodes].find(n => n.nodeType === 3);
  if (!node || !node.data) return [];
  const toLocal = box.parentNode.getScreenCTM().inverse();
  const range = document.createRange();
  const out = [];
  let current = null;
  for (let i = 0; i < node.data.length; i++) {
    range.setStart(node, i);
    range.setEnd(node, i + 1);
    const rect = [...range.getClientRects()].find(r => r.width > 0 || r.height > 0);
    const ch = node.data[i];
    if (!rect) { if (current && ch !== '\n') current.text += ch; continue; }
    const mid = rect.top + rect.height / 2;
    if (!current || Math.abs(mid - current.mid) > rect.height / 2) {
      current = { text: '', mid, left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom };
      out.push(current);
    }
    if (ch !== '\n') current.text += ch;
    current.left = Math.min(current.left, rect.left);
    current.right = Math.max(current.right, rect.right);
    current.top = Math.min(current.top, rect.top);
    current.bottom = Math.max(current.bottom, rect.bottom);
  }
  const style = getComputedStyle(div);
  return out.filter(l => l.text.trim()).map(l => {
    const p = new DOMPoint((l.left + l.right) / 2, (l.top + l.bottom) / 2).matrixTransform(toLocal);
    const a = new DOMPoint(l.left, l.top).matrixTransform(toLocal);
    const b = new DOMPoint(l.right, l.bottom).matrixTransform(toLocal);
    return { text: l.text.replace(/\s+$/, ''), x: p.x, y: p.y, w: Math.abs(b.x - a.x), h: Math.abs(b.y - a.y), style };
  });
};

const svg = live.cloneNode(true);
svg.querySelectorAll('.dg-selection,.dg-handle,.dg-quick,.dg-target,.dg-preview,.dg-marquee,.dg-rotate-stem,.dg-guide,.dg-anchor,.dg-mark,.dg-group-box,.dg-chrome').forEach(n => n.remove());
const liveBoxes = [...live.querySelectorAll('foreignObject')];
const copyBoxes = [...svg.querySelectorAll('foreignObject')];
liveBoxes.forEach((box, i) => {
  const copy = copyBoxes[i];
  if (!copy) return;
  const label = box.classList.contains('dg-edge-label');
  const el = label ? box.querySelector('span') : box.firstElementChild;
  const found = el ? lines(label ? { firstElementChild: el, parentNode: box.parentNode } : box) : [];
  const g = document.createElementNS(NS, 'g');
  if (label && found.length) {
    const x0 = Math.min(...found.map(l => l.x - l.w / 2)) - 4, x1 = Math.max(...found.map(l => l.x + l.w / 2)) + 4;
    const y0 = Math.min(...found.map(l => l.y - l.h / 2)) - 1, y1 = Math.max(...found.map(l => l.y + l.h / 2)) + 1;
    const r = document.createElementNS(NS, 'rect');
    Object.entries({ x: x0, y: y0, width: x1 - x0, height: y1 - y0, rx: 3, fill: layer }).forEach(([k, v]) => r.setAttribute(k, v));
    g.appendChild(r);
  }
  for (const l of found) {
    const t = document.createElementNS(NS, 'text');
    t.setAttribute('x', l.x);
    t.setAttribute('y', l.y);
    t.setAttribute('text-anchor', 'middle');
    t.setAttribute('dominant-baseline', 'central');
    t.setAttribute('fill', l.style.color);
    t.setAttribute('font-size', l.style.fontSize);
    t.setAttribute('font-weight', l.style.fontWeight);
    t.setAttribute('font-family', 'system-ui, -apple-system, Segoe UI, sans-serif');
    t.setAttribute('xml:space', 'preserve');
    t.textContent = l.text;
    g.appendChild(t);
  }
  copy.replaceWith(g);
});

// Pictures, written in.
for (const img of svg.querySelectorAll('image')) {
  const href = img.getAttribute('href');
  if (!href || href.startsWith('data:')) continue;
  try {
    const blob = await (await fetch(href, { credentials: 'same-origin' })).blob();
    const data = await new Promise((ok, fail) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = fail; r.readAsDataURL(blob); });
    img.setAttribute('href', data);
  } catch (_) {
    img.remove();
  }
}

const g = svg.querySelector(':scope > g');
g.removeAttribute('transform');
svg.removeAttribute('id');
svg.removeAttribute('class');
svg.setAttribute('xmlns', NS);
svg.style.cssText = 'position:absolute;left:-99999px;top:0;visibility:hidden';
document.body.appendChild(svg);
const box = g.getBBox();
svg.remove();
svg.style.cssText = '';
const pad = 20;
const width = Math.ceil(box.width + 2 * pad), height = Math.ceil(box.height + 2 * pad);
svg.setAttribute('viewBox', `${box.x - pad} ${box.y - pad} ${box.width + 2 * pad} ${box.height + 2 * pad}`);
svg.setAttribute('width', width);
svg.setAttribute('height', height);
let text = new XMLSerializer().serializeToString(svg);
const names = new Set([...text.matchAll(/var\((--[\w-]+)\)/g)].map(m => m[1]));
for (const n of names) text = text.split(`var(${n})`).join(resolve(`var(${n})`));
text = text.replace(/color-mix\([^;"]*\)\)?/g, (m) => resolve(m));
probe.remove();
if (!png) return text;

const scale = Math.min(2, 8000 / Math.max(width, height));
const image = new Image();
const url = URL.createObjectURL(new Blob([text], { type: 'image/svg+xml' }));
try {
  await new Promise((ok, fail) => { image.onload = ok; image.onerror = fail; image.src = url; });
} catch (_) {
  URL.revokeObjectURL(url);
  return null;
}
const out = document.createElement('canvas');
out.width = Math.ceil(width * scale);
out.height = Math.ceil(height * scale);
const ctx = out.getContext('2d');
ctx.fillStyle = bg;
ctx.fillRect(0, 0, out.width, out.height);
ctx.drawImage(image, 0, 0, out.width, out.height);
URL.revokeObjectURL(url);
return out.toDataURL('image/png').split(',')[1];
"#;

/// The file's name: the diagram's title, kept to what names can hold.
fn file_name(title: &str, extension: &str) -> String {
    let name: String =
        title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let name = name.trim();
    format!("{}.{extension}", if name.is_empty() { "Diagram" } else { name })
}
