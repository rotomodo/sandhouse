//! Diagram spaces: boxes and arrows, drawn together, draw.io style.
//!
//! - `/boards/<id>/s/<space>` (`DiagramSpace`, here): the space's diagrams,
//!   each as a card with a thumbnail of it, and the editor's ⋯ menu
//!   (`DiagramMenu`) on hovering or right-clicking it.
//! - `/boards/<id>/diagrams/<diagram>` (`DiagramPage`, here): one, in the
//!   editor (`editor/`), which saves by itself and takes in what others
//!   draw at the same time.
//!
//! Drawing is `canvas.rs`, shared by the editor and the thumbnails.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader, page::SpaceCrumb, pages_space::when_edited, refresh::use_refreshed, space::SpaceIcon,
    space_dialog::SpaceActions, use_board,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator, EmptyState, ErrorLine, LoadError, Loading,
        Mutation, TitleField, ago, download,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    diagram::{Diagram, DiagramSummary, MAX_TITLE, to_drawio},
    space::Space,
};

mod canvas;
mod editor;
mod icons;

pub(crate) use canvas::DiagramThumb;
use editor::DiagramEditor;
pub(crate) use editor::{DiagramCanvas, DiagramState, use_diagram_state};

/// `/boards/<id>/s/<space>` for a diagram space: its diagrams.
#[component]
pub fn DiagramSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menus.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();

    // A list seen before shows at once, from the cache, and is fetched
    // again in the background (`use_refreshed`); so is one changed here.
    let fetch = |(board, space_id)| async move {
        api::diagrams::diagram_space(board, space_id).await.map_err(|err| error_text(&err))
    };
    let loaded = use_cached((board, space_id), |(_, space)| CacheKey::DiagramSpace(*space), |_| true, fetch)?;
    let loaded = use_refreshed(&loaded, (board, space_id), |_| false, fetch);
    let refresh = loaded.refresh;
    let result = loaded.result;

    let add = move || {
        adding.run_as("add a diagram", api::diagrams::create_diagram(board, space_id, String::new()), move |diagram| {
            ctx.refresh_nav();
            navigator().push(Route::DiagramPage { id: board, diagram });
        });
    };

    let body = match &result {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open this space", err } },
        Some(Ok(diagrams)) if diagrams.is_empty() => rsx! {
            EmptyState { icon: icon::DIAGRAM, title: "No diagrams yet",
                action: rsx! {
                    if can_edit {
                        button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
                            onclick: move |_| add(),
                            Icon { paths: icon::PLUS, size: 14 }
                            "New diagram"
                        }
                    }
                },
                "Draw flowcharts, system maps, org charts and sketches together: drop in boxes, "
                "join them with arrows, write in them. Everyone on the board sees changes as they're made."
            }
        },
        Some(Ok(diagrams)) => rsx! {
            div { class: "dg-cards",
                for diagram in diagrams.clone() {
                    DiagramCard { key: "{diagram.id}", diagram, errors: adding, on_change: move |_| refresh.refetch() }
                }
            }
        },
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| adding.fail(err) }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
                        onclick: move |_| add(),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New diagram"
                    }
                }
            },
            SpaceIcon { space: space.clone(), size: 16 }
            span { "{space.title}" }
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A diagram in the space's list, with its ⋯ (`DiagramMenu`) in the
/// corner on hovering it, and on right-clicking it. Renaming it there turns
/// its title into a box to type in; trashing it reloads the list
/// (`on_change`). What goes wrong goes to `errors`.
#[component]
fn DiagramCard(diagram: DiagramSummary, errors: Mutation, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = diagram.id;
    let mut renaming = use_signal(|| false);
    let title_now = use_signal(|| None::<String>);
    let title = title_now().unwrap_or_else(|| diagram.title.clone());
    let edited = when_edited(&ago(diagram.updated_at));
    let by = diagram.updated_by.as_ref().and_then(|user| user.username.clone());
    let inside = rsx! {
        div { class: "dg-card-thumb", DiagramThumb { doc: diagram.doc.clone() } }
        div { class: "dg-card-text",
            if renaming() {
                TitleField {
                    title: title.clone(),
                    label: "Diagram title",
                    max: MAX_TITLE,
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        if let Some(next) = next {
                            save_title(board, id, next, title_now, errors);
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
    };
    rsx! {
        div {
            class: "item-card",
            oncontextmenu: move |event| {
                event.prevent_default();
                open_menu(&menu_id("card", id));
            },
            if renaming() {
                div { class: "card dg-card", {inside} }
            } else {
                Link { class: "card dg-card", to: Route::DiagramPage { id: board, diagram: id }, {inside} }
            }
            span { class: "page-actions item-card-actions",
                DiagramMenu {
                    board,
                    diagram: id,
                    space: diagram.space_id,
                    title,
                    place: "card",
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            }
        }
    }
}

/// Which `DiagramMenu` is whose: `place` tells the editor's from a card's.
fn menu_id(place: &str, diagram: Uuid) -> String {
    format!("diagram-{place}-{diagram}")
}

/// A diagram's ⋯: rename, duplicate, download, copy link, move to the
/// trash. The same in the editor's header and on its card in the space's
/// list. Renaming is up to where it is (`on_rename`, then `TitleField`), as
/// is what follows trashing it (`on_trashed`); duplicating opens the copy.
/// Calls run on `menu`, and fail into its error. Download only where the
/// editor's canvas is on screen (`download`), as it saves what's drawn there.
#[component]
fn DiagramMenu(
    board: Uuid,
    diagram: Uuid,
    space: Uuid,
    title: String,
    place: &'static str,
    #[props(default)] trashed: bool,
    #[props(default)] download: bool,
    menu: Mutation,
    on_rename: EventHandler<()>,
    on_trashed: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let can_edit = ctx.can_in(space, Permission::Edit) && !trashed && ctx.space(space).is_some();
    let can_delete = ctx.can_in(space, Permission::Delete) && !trashed;

    let on_duplicate = move |_| {
        menu.run_as("duplicate it", api::diagrams::duplicate_diagram(board, diagram), move |copy| {
            ctx.refresh_nav();
            navigator().push(Route::DiagramPage { id: board, diagram: copy });
        });
    };
    let on_trash = move |_| {
        menu.run_as("move it to the trash", api::diagrams::trash_diagram(board, diagram), move |()| {
            ctx.refresh_nav();
            on_trashed.call(());
        });
    };
    rsx! {
        Dropdown {
            id: menu_id(place, diagram),
            class: "page-action",
            label: format!("Rename, duplicate and more: {title}"),
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            // Not in its own header, where it's open already. Trashing
            // brings its own line.
            if place != "head" {
                DropdownNewTab { to: Route::DiagramPage { id: board, diagram } }
                if can_edit || download {
                    DropdownSeparator {}
                }
            }
            if can_edit {
                DropdownAction { onclick: move |_| on_rename.call(()),
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Rename" }
                }
                DropdownAction { onclick: on_duplicate,
                    Icon { paths: icon::COPY, size: 16 }
                    span { class: "dropdown-item-text", "Duplicate" }
                }
            }
            if download {
                DropdownAction { onclick: { let title = title.clone(); move |_| export(board, diagram, &title, Export::Png, menu) },
                    Icon { paths: icon::DOWNLOAD, size: 16 }
                    span { class: "dropdown-item-text", "Download as PNG" }
                }
                DropdownAction { onclick: { let title = title.clone(); move |_| export(board, diagram, &title, Export::Svg, menu) },
                    Icon { paths: icon::DOWNLOAD, size: 16 }
                    span { class: "dropdown-item-text", "Download as SVG" }
                }
                DropdownAction { onclick: { let title = title.clone(); move |_| export(board, diagram, &title, Export::Drawio, menu) },
                    Icon { paths: icon::DOWNLOAD, size: 16 }
                    span { class: "dropdown-item-text", "Download for draw.io" }
                }
            }
            if can_delete {
                DropdownSeparator {}
                DropdownAction { danger: true, onclick: on_trash,
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "dropdown-item-text", "Move to trash" }
                }
            }
        }
    }
}

/// Downloads the diagram as `format`, failing into `menu`. A picture is
/// what's drawn on the editor's canvas; a draw.io file is what's saved.
fn export(board: Uuid, diagram: Uuid, title: &str, format: Export, menu: Mutation) {
    let name = file_name(title, format.extension());
    spawn(async move {
        let done = match format {
            Export::Drawio => match api::diagrams::get_diagram(board, diagram).await {
                Ok(found) => download::save_text(&name, "application/xml", to_drawio(&found.doc, &found.title)).await,
                Err(err) => Err(format!("Couldn't get the diagram: {}", error_text(&err))),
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

/// Saves a diagram's new title, shown at once through `title_now`, which
/// goes back to what it was if the save fails (into `menu`'s error).
fn save_title(board: Uuid, diagram: Uuid, next: String, mut title_now: Signal<Option<String>>, menu: Mutation) {
    let before = title_now.peek().clone();
    title_now.set(Some(next.clone()));
    spawn(async move {
        if let Err(err) = api::diagrams::rename_diagram(board, diagram, next).await {
            title_now.set(before);
            menu.fail(format!("Couldn't rename it: {}", error_text(&err)));
        }
    });
}

/// `/boards/<id>/diagrams/<diagram>`: a diagram, to draw on.
#[component]
pub fn DiagramPage(id: Uuid, diagram: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    // Bumped when it's put back from the trash, so the editor starts over.
    let mut reload = use_signal(|| 0u32);
    // A diagram seen before shows at once, from the cache. The editor then
    // looks for a newer drawing straight away (`stale`); if what's around
    // it changed (renamed, trashed, moved), it loads again.
    let cache = use_cache();
    let loaded = use_cached(
        (id, diagram),
        |(_, diagram)| CacheKey::Diagram(*diagram),
        |_| true,
        |(id, diagram)| async move { api::diagrams::get_diagram(id, diagram).await.map_err(|err| error_text(&err)) },
    )?;
    let restart = loaded.restarter();
    let stale = loaded.stale;
    let shown = match &loaded.result {
        Some(Ok(found)) => Some((found.title.clone(), found.space_id, found.trashed_at)),
        _ => None,
    };
    use_effect(use_reactive!(|stale, diagram, shown| {
        let restart = restart.clone();
        if stale && let Some(shown) = shown {
            spawn(async move {
                if let Ok(fresh) = api::diagrams::get_diagram(id, diagram).await
                    && (fresh.title, fresh.space_id, fresh.trashed_at) != shown
                {
                    restart.restart();
                }
            });
        }
    }));
    let status = use_signal(String::new);
    // The ⋯ menu's duplicate, trash and restore; it and the rest fail into
    // the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let title_now = use_signal(|| None::<String>);

    // A new title, kept for coming back.
    use_effect(move || {
        if let Some(title) = title_now() {
            cache.update::<Diagram>(&CacheKey::Diagram(diagram), |kept| kept.title = title);
        }
    });

    let found = loaded.result.clone();
    let found = match found {
        None => {
            return rsx! {
                PaneHeader { span { "Diagram" } }
                div { class: "bw-scroll", Loading {} }
            };
        }
        Some(Err(err)) => {
            return rsx! {
                PaneHeader { span { "Diagram" } }
                div { class: "bw-scroll", LoadError { what: "open this diagram", err } }
            };
        }
        Some(Ok(found)) => found,
    };
    let trashed = found.trashed_at.is_some();
    let space_live = ctx.space(found.space_id).is_some();
    let can_edit = ctx.can_in(found.space_id, Permission::Edit) && !trashed && space_live;
    let can_delete = ctx.can_in(found.space_id, Permission::Delete);
    let title = title_now().unwrap_or_else(|| found.title.clone());
    let diagram_id = found.id;
    let space_id = found.space_id;

    let on_restore = move |_| {
        let restart = loaded.restarter();
        menu.run_as("put it back", api::diagrams::restore_diagram(id, diagram_id), move |()| {
            ctx.refresh_nav();
            restart.restart();
            reload += 1;
        });
    };
    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if !status().is_empty() {
                    span { class: if status().starts_with("Couldn't") { "dg-status dg-status-error" } else { "dg-status" },
                        role: "status",
                        "{status}"
                    }
                }
                DiagramMenu {
                    board: id,
                    diagram: diagram_id,
                    space: space_id,
                    title: title.clone(),
                    place: "head",
                    trashed,
                    download: true,
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| {
                        let to = match ctx.space(space_id) {
                            Some(space) => super::space::space_route(&space),
                            None => Route::BoardPage { id },
                        };
                        navigator().push(to);
                    },
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            if renaming() {
                TitleField {
                    title: title.clone(),
                    label: "Diagram title",
                    max: MAX_TITLE,
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        if let Some(next) = next {
                            save_title(id, diagram_id, next, title_now, menu);
                        }
                    },
                }
            } else if can_edit {
                button { class: "dg-title", r#type: "button", title: "Rename", onclick: move |_| renaming.set(true), "{title}" }
            } else {
                span { class: "dg-title", "{title}" }
            }
        }
        if trashed {
            div { class: "dg-banner",
                span { "This diagram is in the trash. Put it back to change it." }
                if can_delete {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: on_restore, "Put it back" }
                }
            }
        }
        if let Some(err) = menu.error() {
            div { class: "dg-banner dg-banner-error", role: "alert",
                span { "{err}" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| menu.clear(), "Dismiss" }
            }
        }
        // Keyed by version too when it's reloaded, so the editor starts
        // over from what was loaded.
        {keyed(rsx! { DiagramEditor { key: "{diagram_id}-{reload}", board: id, diagram: found, can_edit, stale, status_out: status } })}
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
    fn extension(self) -> &'static str {
        match self {
            Export::Png => "png",
            Export::Svg => "svg",
            Export::Drawio => "drawio",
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
