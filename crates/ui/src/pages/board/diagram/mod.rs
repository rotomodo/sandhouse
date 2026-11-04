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

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, refresh::use_refreshed, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use models::{
    board::Permission,
    diagram::{Diagram, DiagramSummary, MAX_TITLE, validate_title},
    space::Space,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Dropdown, DropdownAction, DropdownSeparator, EmptyState, ErrorLine, LoadError, Loading, Mutation, ago,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
    copy_link, error_text, keyed, sleep,
};

mod canvas;
mod editor;

pub(crate) use canvas::DiagramThumb;
pub(crate) use editor::{DiagramCanvas, DiagramState, use_diagram_state};
use editor::DiagramEditor;

/// How long the ⋯ shows a tick after Copy link, in milliseconds.
const COPIED_MS: u32 = 1_500;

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
    let fetch = |(board, space_id)| async move { api::diagrams::diagram_space(board, space_id).await.map_err(|err| error_text(&err)) };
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
    let mut copied = use_signal(|| false);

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
    let on_copy = move |_| {
        spawn(async move {
            if copy_link(&Route::DiagramPage { id: board, diagram }).await {
                copied.set(true);
                sleep(COPIED_MS).await;
                copied.set(false);
            } else {
                menu.fail("Couldn't copy the link; copy it from the address bar instead");
            }
        });
    };
    let download_name = title.clone();
    let on_download = move |_| {
        let name = download_name.clone();
        spawn(async move {
            let ok = document::eval(&download_svg_script(&name, &editor::canvas_id(diagram))).join::<bool>().await.unwrap_or(false);
            if !ok {
                menu.fail("Couldn't make the picture; try again");
            }
        });
    };

    rsx! {
        Dropdown {
            id: menu_id(place, diagram),
            class: if copied() { "page-action page-action-done" } else { "page-action" },
            label: if copied() { "Link copied".to_owned() } else { format!("Rename, duplicate and more: {title}") },
            align_end: true,
            trigger: rsx! { Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 } },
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
                DropdownAction { onclick: on_download,
                    Icon { paths: icon::DOWNLOAD, size: 16 }
                    span { class: "dropdown-item-text", "Download as SVG" }
                }
            }
            DropdownAction { onclick: on_copy,
                Icon { paths: icon::LINK, size: 16 }
                span { class: "dropdown-item-text", "Copy link" }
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
