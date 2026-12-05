//! Draw spaces: freehand sketches, drawn together.
//!
//! - `/boards/<id>/s/<space>` (`DrawSpace`, here): the space's sketches,
//!   each as a card with a thumbnail, and the ⋯ menu (`DocMenu`) on
//!   hovering or right-clicking it.
//! - `/boards/<id>/sketches/<sketch>` (`SketchPage`, here): one, in the
//!   editor (`editor.rs`), which keeps it on the device as it goes
//!   (`device_docs`) and takes in what others draw at the same time.
//!
//! Drawing strokes and paper is `canvas.rs`, shared by the editor and the
//! thumbnails.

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
    device_docs::{DocHere, SaveLine, use_device_doc, use_device_docs, use_doc_meta},
    keyed,
};
use models::{
    board::Permission,
    sketch::{MAX_TITLE, NEW_TITLE, SKETCH, SketchFile},
    space::Space,
    space_doc::Kind,
    sync::DocMeta,
};

mod canvas;
mod editor;

pub(crate) use canvas::SketchThumb;
use editor::SketchEditor;

/// What a sketch's ⋯ says it holds.
const MENU_LABEL: &str = "Rename, duplicate and more";

/// `/boards/<id>/s/<space>` for a draw space: its sketches, in `folder`
/// if one's open.
#[component]
pub fn DrawSpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menus.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let docs = use_device_docs();
    let sketches = use_space_docs(space_id, &SKETCH, folder);

    let add = move |_: MouseEvent| {
        let file = SketchFile { title: NEW_TITLE.into(), ..SketchFile::default() };
        match create_doc(docs, board, space_id, folder, &SKETCH, &file) {
            Ok(sketch) => {
                navigator().push(Route::SketchPage { id: board, sketch });
            }
            Err(err) => adding.fail(format!("Couldn't add a sketch: {err}")),
        }
    };

    let body = if !sketches.listed {
        rsx! { Loading {} }
    } else if sketches.empty {
        rsx! {
            EmptyState { icon: icon::DRAW, title: "No sketches yet",
                action: rsx! {
                    if can_edit {
                        NewButton { label: "New sketch", onclick: add }
                    }
                },
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            div { class: "dg-cards",
                for sketch in sketches.here {
                    SketchCard { key: "{sketch.id}", sketch, errors: adding, on_change: move |_| docs.refresh(board) }
                }
            }
        }
    };

    rsx! {
        SpaceHead { space: space.clone(), errors: adding,
            actions: rsx! {
                if can_edit {
                    NewButton { label: "New sketch", onclick: add }
                }
            },
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A sketch in the space's list, with its ⋯ (`DocMenu`) in the corner on
/// hovering it, and on right-clicking it.
#[component]
fn SketchCard(sketch: DocMeta, errors: Mutation, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = sketch.id;
    let mut renaming = use_signal(|| false);
    let file = use_device_doc::<SketchFile>(board, id);
    let title = sketch.title.clone();
    let edited = when_edited(&ago(sketch.updated_at));
    let by = sketch.updated_by.and_then(|user| ctx.member_name(user));
    rsx! {
        DocCard {
            doc: id,
            route: Route::SketchPage { id: board, sketch: id },
            class: "card dg-card",
            renaming: renaming(),
            inside: rsx! {
                div { class: "dg-card-thumb sk-card-thumb",
                    if let Some(file) = file {
                        SketchThumb { doc: file.doc }
                    }
                }
                div { class: "dg-card-text",
                    if renaming() {
                        TitleField {
                            title: title.clone(),
                            label: "Sketch title",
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
                    space: sketch.space,
                    parent: sketch.parent,
                    title: title.clone(),
                    route: Route::SketchPage { id: board, sketch: id },
                    place: "card",
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::SketchPage { id: board, sketch: copy });
                    },
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            },
        }
    }
}

/// `/boards/<id>/sketches/<sketch>`: a sketch, to draw on.
#[component]
pub fn SketchPage(id: Uuid, sketch: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let docs = use_device_docs();
    let here = use_doc_meta(id, sketch);
    let status = use_signal(SaveLine::default);
    // The ⋯ menu's duplicate, and the rest; they fail into the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);

    let found = match here {
        DocHere::Here(found) if found.kind == SKETCH.name() => found,
        here => {
            let gone = !matches!(here, DocHere::Waiting);
            return rsx! { DocPageMissing { heading: "Sketch", noun: "sketch", icon: icon::DRAW, gone } };
        }
    };
    let can_edit = ctx.can_change(&found);
    let can_delete = ctx.can_bin(&found);
    let title = found.title.clone();
    let space_id = found.space;
    let download = rsx! {
        DropdownAction {
            icon: icon::DOWNLOAD,
            label: "Download as PNG",
            onclick: {
                let title = title.clone();
                move |_| export_png(sketch, &title, menu)
            },
        }
    };

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SaveStatusBadge { line: status(), class: "dg-status" }
                DocMenu {
                    doc: sketch,
                    space: space_id,
                    title: title.clone(),
                    route: Route::SketchPage { id, sketch },
                    place: "head",
                    trashed: found.trashed_at.is_some(),
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::SketchPage { id, sketch: copy });
                    },
                    extra: download,
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| back_to_space(ctx, space_id),
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            DocTitle {
                title: title.clone(),
                label: "Sketch title",
                max: MAX_TITLE,
                can_edit,
                renaming,
                on_rename: move |next| rename_doc(docs, id, sketch, next, menu),
            }
        }
        if let Some(at) = found.trashed_at {
            DocTrashed { board: id, doc: sketch, at, can_delete, noun: "sketch", delete_prompt: "Delete it for good?" }
        }
        ErrorBanner { mutation: menu }
        // Keyed by whether it can be changed too, so the editor starts over
        // once it's out of the trash.
        {keyed(rsx! { SketchEditor { key: "{sketch}-{can_edit}", board: id, sketch, can_edit, status_out: status } })}
    }
}

/// Downloads what's drawn as a PNG, on white, fitted to the strokes,
/// failing into `menu`.
fn export_png(sketch: Uuid, title: &str, menu: Mutation) {
    let name = download::file_name(title, "png");
    spawn(async move {
        let script = document::eval(EXPORT_JS);
        let made = match script.send(editor::canvas_id(sketch)) {
            Ok(()) => script.join::<Option<String>>().await.ok().flatten(),
            Err(_) => None,
        };
        let done = match made {
            Some(png) => download::save_base64(&name, "image/png", png).await,
            None => Err("Nothing's drawn yet".to_owned()),
        };
        if let Err(err) = done {
            menu.fail(err);
        }
    });
}

/// A script that answers with the strokes on the canvas (whose id it's
/// sent) as a PNG's base64, on white, without the paper's lines; `null`
/// if there's nothing drawn.
const EXPORT_JS: &str = r#"
const id = await dioxus.recv();
const live = document.getElementById(id);
if (!live) return null;
const NS = 'http://www.w3.org/2000/svg';
const svg = live.cloneNode(true);
svg.querySelectorAll('.sk-paper, defs').forEach(n => n.remove());
const g = svg.querySelector(':scope > g');
if (!g || !g.querySelector('path')) return null;
g.removeAttribute('transform');
svg.removeAttribute('id');
svg.removeAttribute('class');
svg.setAttribute('xmlns', NS);
svg.style.cssText = 'position:absolute;left:-99999px;top:0;visibility:hidden';
document.body.appendChild(svg);
const box = g.getBBox();
svg.remove();
svg.style.cssText = '';
// The stylesheet's look, written in.
for (const path of svg.querySelectorAll('path')) {
  path.setAttribute('fill', 'none');
  path.setAttribute('stroke-linecap', 'round');
  path.setAttribute('stroke-linejoin', 'round');
}
for (const group of svg.querySelectorAll('.sk-markers')) {
  group.setAttribute('opacity', '0.4');
}
const pad = 24;
const width = Math.ceil(box.width + 2 * pad), height = Math.ceil(box.height + 2 * pad);
svg.setAttribute('viewBox', `${box.x - pad} ${box.y - pad} ${box.width + 2 * pad} ${box.height + 2 * pad}`);
svg.setAttribute('width', width);
svg.setAttribute('height', height);
const text = new XMLSerializer().serializeToString(svg);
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
ctx.fillStyle = '#ffffff';
ctx.fillRect(0, 0, out.width, out.height);
ctx.drawImage(image, 0, 0, out.width, out.height);
URL.revokeObjectURL(url);
return out.toDataURL('image/png').split(',')[1];
"#;
