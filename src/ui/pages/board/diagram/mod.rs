//! Diagram spaces: boxes and arrows, drawn together, draw.io style.
//!
//! - `/boards/<id>/s/<space>` (`DiagramSpace`, here): the space's diagrams,
//!   each as a card with a thumbnail of it.
//! - `/boards/<id>/diagrams/<diagram>` (`DiagramPage`, here): one, in the
//!   editor (`editor.rs`), which saves by itself and takes in what others
//!   draw at the same time.
//!
//! Drawing is `canvas.rs`, shared by the editor and the thumbnails.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use crate::{
    api,
    models::{
        board::Permission,
        diagram::{DiagramSummary, MAX_TITLE, validate_title},
        space::Space,
    },
    ui::{
        Route,
        components::{
            Dropdown, DropdownAction, DropdownSeparator, ago,
            icon::{self, Icon},
        },
        copy_link, error_text, keyed,
    },
};

mod canvas;
mod editor;

pub(crate) use canvas::DiagramThumb;
pub(crate) use editor::{DiagramCanvas, DiagramState, use_diagram_state};
use editor::DiagramEditor;

/// `/boards/<id>/s/<space>` for a diagram space: its diagrams.
#[component]
pub fn DiagramSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();

    let loaded = use_server_future(use_reactive!(|(board, space_id)| async move {
        api::diagrams::diagram_space(board, space_id).await.map_err(|err| error_text(&err))
    }))?;

    let mut add = move || {
        if busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match api::diagrams::create_diagram(board, space_id, String::new()).await {
                Ok(diagram) => {
                    ctx.refresh_nav();
                    navigator().push(Route::DiagramPage { id: board, diagram });
                }
                Err(err) => {
                    error.set(Some(format!("Couldn't add a diagram: {}", error_text(&err))));
                    busy.set(false);
                }
            }
        });
    };

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't open this space: {err}" } },
        Some(Ok(diagrams)) if diagrams.is_empty() => rsx! {
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::DIAGRAM, size: 24 } }
                h2 { "No diagrams yet" }
                p {
                    "Draw flowcharts, system maps, org charts and sketches together: drop in boxes, "
                    "join them with arrows, write in them. Everyone on the board sees changes as they're made."
                }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| add(),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New diagram"
                    }
                }
            }
        },
        Some(Ok(diagrams)) => rsx! {
            div { class: "dg-cards",
                for diagram in diagrams.clone() {
                    DiagramCard { key: "{diagram.id}", diagram }
                }
            }
        },
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| error.set(Some(err)) }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(),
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
            if let Some(err) = error() {
                p { class: "feed-note feed-error", role: "alert", "{err}" }
            }
            {body}
        }
    }
}

#[component]
fn DiagramCard(diagram: DiagramSummary) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let edited = when_edited(&ago(diagram.updated_at));
    let by = diagram.updated_by.as_ref().and_then(|user| user.username.clone());
    rsx! {
        Link { class: "card dg-card", to: Route::DiagramPage { id: board, diagram: diagram.id },
            div { class: "dg-card-thumb", DiagramThumb { doc: diagram.doc.clone() } }
            div { class: "dg-card-text",
                span { class: "dg-card-title", "{diagram.title}" }
                span { class: "dg-card-meta",
                    "Edited {edited}"
                    if let Some(by) = by { " by {by}" }
                }
            }
        }
    }
}

/// `/boards/<id>/diagrams/<diagram>`: a diagram, to draw on.
#[component]
pub fn DiagramPage(id: Uuid, diagram: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let mut reload = use_signal(|| 0u32);
    let loaded = use_server_future(use_reactive!(|(id, diagram)| async move {
        let _ = reload();
        api::diagrams::get_diagram(id, diagram).await.map_err(|err| error_text(&err))
    }))?;
    let status = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut renaming = use_signal(|| false);
    let mut title_now = use_signal(|| None::<String>);

    let found = loaded.read().clone();
    let found = match found {
        None => {
            return rsx! {
                PaneHeader { span { "Diagram" } }
                div { class: "bw-scroll", p { class: "feed-note", "Loading…" } }
            };
        }
        Some(Err(err)) => {
            return rsx! {
                PaneHeader { span { "Diagram" } }
                div { class: "bw-scroll", p { class: "feed-note feed-error", "Couldn't open this diagram: {err}" } }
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

    let on_duplicate = move |_| {
        spawn(async move {
            match api::diagrams::duplicate_diagram(id, diagram_id).await {
                Ok(copy) => {
                    navigator().push(Route::DiagramPage { id, diagram: copy });
                }
                Err(err) => error.set(Some(format!("Couldn't duplicate it: {}", error_text(&err)))),
            }
        });
    };
    let on_trash = move |_| {
        spawn(async move {
            match api::diagrams::trash_diagram(id, diagram_id).await {
                Ok(()) => {
                    ctx.refresh_nav();
                    let to = match ctx.space(space_id) {
                        Some(space) => super::space::space_route(&space),
                        None => Route::BoardPage { id },
                    };
                    navigator().push(to);
                }
                Err(err) => error.set(Some(format!("Couldn't move it to the trash: {}", error_text(&err)))),
            }
        });
    };
    let on_restore = move |_| {
        spawn(async move {
            match api::diagrams::restore_diagram(id, diagram_id).await {
                Ok(()) => {
                    ctx.refresh_nav();
                    reload += 1;
                }
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
        });
    };
    let mut copied = use_signal(|| false);
    let on_copy = move |_| {
        spawn(async move {
            if copy_link(&Route::DiagramPage { id, diagram: diagram_id }).await {
                copied.set(true);
            } else {
                error.set(Some("Couldn't copy the link; copy it from the address bar instead".into()));
            }
        });
    };
    let download_name = title.clone();
    let on_download = move |_| {
        let name = download_name.clone();
        spawn(async move {
            let ok = document::eval(&download_svg_script(&name, &editor::canvas_id(diagram_id))).join::<bool>().await.unwrap_or(false);
            if !ok {
                error.set(Some("Couldn't make the picture; try again".into()));
            }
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
                Dropdown {
                    id: format!("diagram-{diagram_id}"),
                    class: "page-action",
                    label: if copied() { "Link copied".to_owned() } else { format!("Rename, duplicate and more: {title}") },
                    align_end: true,
                    trigger: rsx! { Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 } },
                    if can_edit {
                        DropdownAction { onclick: move |_| renaming.set(true),
                            Icon { paths: icon::PENCIL, size: 16 }
                            span { class: "dropdown-item-text", "Rename" }
                        }
                        DropdownAction { onclick: on_duplicate,
                            Icon { paths: icon::COPY, size: 16 }
                            span { class: "dropdown-item-text", "Duplicate" }
                        }
                    }
                    DropdownAction { onclick: on_download,
                        Icon { paths: icon::DOWNLOAD, size: 16 }
                        span { class: "dropdown-item-text", "Download as SVG" }
                    }
                    DropdownAction { onclick: on_copy,
                        Icon { paths: icon::LINK, size: 16 }
                        span { class: "dropdown-item-text", "Copy link" }
                    }
                    if can_delete && !trashed {
                        DropdownSeparator {}
                        DropdownAction { danger: true, onclick: on_trash,
                            Icon { paths: icon::TRASH, size: 16 }
                            span { class: "dropdown-item-text", "Move to trash" }
                        }
                    }
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            if renaming() {
                TitleField {
                    title: title.clone(),
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        let Some(next) = next else { return };
                        let before = title_now.peek().clone();
                        title_now.set(Some(next.clone()));
                        spawn(async move {
                            if let Err(err) = api::diagrams::rename_diagram(id, diagram_id, next).await {
                                title_now.set(before);
                                error.set(Some(format!("Couldn't rename it: {}", error_text(&err))));
                            }
                        });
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
        if let Some(err) = error() {
            div { class: "dg-banner dg-banner-error", role: "alert",
                span { "{err}" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| error.set(None), "Dismiss" }
            }
        }
        // Keyed by version too when it's reloaded, so the editor starts
        // over from what was loaded.
        {keyed(rsx! { DiagramEditor { key: "{diagram_id}-{reload}", board: id, diagram: found, can_edit, status_out: status } })}
    }
}

/// A box to type a diagram's new title in: Enter or clicking away saves
/// (`Some`), Esc doesn't (`None`).
#[component]
fn TitleField(title: String, on_done: EventHandler<Option<String>>) -> Element {
    let mut draft = use_signal(|| title.clone());
    let mut finished = use_signal(|| false);
    let original = use_signal(|| title.clone());
    let mut finish = move |save: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let next = draft.peek().trim().to_owned();
        if save && next != *original.peek() && validate_title(&next).is_ok() {
            on_done.call(Some(next));
        } else {
            on_done.call(None);
        }
    };
    rsx! {
        input {
            class: "dg-title-input",
            "aria-label": "Diagram title",
            maxlength: MAX_TITLE as i64,
            value: "{draft}",
            oninput: move |event| draft.set(event.value()),
            onkeydown: move |event| match event.key() {
                Key::Enter => finish(true),
                Key::Escape => finish(false),
                _ => {}
            },
            onblur: move |_| finish(true),
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
            },
        }
    }
}

/// A script that saves what's on the canvas as an SVG file named after
/// the diagram: without handles, fitted to the drawing, with the theme's
/// colors written in so it looks the same anywhere.
fn download_svg_script(title: &str, canvas: &str) -> String {
    let name: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let name = format!("{}.svg", name.trim());
    format!(
        r#"
const src = document.getElementById({canvas:?});
if (!src) return false;
const svg = src.cloneNode(true);
svg.querySelectorAll('.dg-selection,.dg-handle,.dg-quick,.dg-target,.dg-preview,.dg-marquee').forEach(n => n.remove());
const g = svg.querySelector(':scope > g');
g.removeAttribute('transform');
svg.removeAttribute('id');
svg.removeAttribute('class');
svg.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
svg.style.cssText = 'position:absolute;left:-99999px;top:0;visibility:hidden';
document.body.appendChild(svg);
const box = g.getBBox();
svg.remove();
svg.style.cssText = '';
const pad = 20;
svg.setAttribute('viewBox', `${{box.x - pad}} ${{box.y - pad}} ${{box.width + 2 * pad}} ${{box.height + 2 * pad}}`);
svg.setAttribute('width', Math.ceil(box.width + 2 * pad));
svg.setAttribute('height', Math.ceil(box.height + 2 * pad));
const probe = document.createElement('span');
document.querySelector('.dg-editor').appendChild(probe);
const resolve = name => {{ probe.style.color = `var(${{name}})`; return getComputedStyle(probe).color; }};
let text = new XMLSerializer().serializeToString(svg);
const names = new Set([...text.matchAll(/var\((--[\w-]+)\)/g)].map(m => m[1]));
const bg = resolve('--bg');
for (const n of names) text = text.split(`var(${{n}})`).join(resolve(n));
probe.remove();
const style = `<style>.dg-text{{display:flex;align-items:center;justify-content:center;text-align:center;width:100%;height:100%;padding:6px;box-sizing:border-box;white-space:pre-wrap;overflow-wrap:anywhere;font-family:system-ui,sans-serif;line-height:1.3}}.dg-text-top{{align-items:flex-start;justify-content:flex-start;text-align:left;padding:10px}}.dg-edge-label-box{{display:flex;align-items:center;justify-content:center;width:100%;height:100%}}.dg-edge-label-box span{{background:${{bg}};padding:1px 4px;font:12px/1.3 system-ui,sans-serif;white-space:pre-wrap;text-align:center}}</style>`;
text = text.replace(/^<svg[^>]*>/, m => m + style);
const url = URL.createObjectURL(new Blob([text], {{ type: 'image/svg+xml' }}));
const a = document.createElement('a');
a.href = url;
a.download = {name:?};
document.body.appendChild(a);
a.click();
a.remove();
setTimeout(() => URL.revokeObjectURL(url), 1000);
return true;
"#
    )
}
