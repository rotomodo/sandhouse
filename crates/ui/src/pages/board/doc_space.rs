//! What the document spaces share (diagrams, presentations, LaTeX
//! documents, and study decks and quizzes for the menu): a space's list of
//! one kind of document as on this device, its header and New button, a
//! document's card and ⋯, and on a document's own page its title, the
//! banners atop it, and what shows while it comes or once it's gone.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader,
    folders::{self, MoveTo},
    pages_space::when_edited,
    space::{SpaceIcon, space_route},
    space_dialog::SpaceActions,
    use_board,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator, DropdownShare, ErrorLine, Loading, Mutation,
        NotHere, TitleField, TrashedBanner, ago,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
    device_docs::{DeviceDocs, use_device_docs},
    history,
};
use models::{space::Space, space_doc::Kind, sync::DocMeta};

/// One kind of document in a space, as on this device: what its page
/// lists.
pub(super) struct SpaceDocs {
    /// The board's list of documents has come; until then there's nothing
    /// to show.
    pub listed: bool,
    /// There are none at all, and no folders: the space's empty state.
    pub empty: bool,
    /// Those in the open folder, in their order.
    pub here: Vec<DocMeta>,
}

/// `kind`'s documents in `space`, out of the trash, with those in `folder`
/// (the top level if `None`) to list.
pub(super) fn use_space_docs(space: Uuid, kind: &dyn Kind, folder: Option<Uuid>) -> SpaceDocs {
    let ctx = use_board();
    let board = ctx.id();
    let docs = ctx.docs;
    let mut here: Vec<DocMeta> =
        space_docs(docs, board, space).into_iter().filter(|meta| meta.kind == kind.name()).collect();
    let any = !here.is_empty();
    here.retain(|meta| meta.parent == folder);
    let bare = folder.is_none() && folders::folders_in(ctx, space).is_empty();
    SpaceDocs { listed: docs.listed(board), empty: !any && bare, here }
}

/// Every document in `space` on this device, but those in the trash, in
/// their order.
pub(super) fn space_docs(docs: DeviceDocs, board: Uuid, space: Uuid) -> Vec<DocMeta> {
    let mut metas: Vec<DocMeta> =
        docs.metas(board).into_iter().filter(|meta| meta.space == space && meta.trashed_at.is_none()).collect();
    metas.sort_by_key(|meta| meta.position);
    metas
}

/// Makes a `kind` document holding `file` in `space` (in `folder`), on
/// this device: its id. It goes to the server with the board's next push.
pub(super) fn create_doc(
    docs: DeviceDocs,
    board: Uuid,
    space: Uuid,
    folder: Option<Uuid>,
    kind: &'static dyn Kind,
    file: &impl Serialize,
) -> Result<Uuid, String> {
    let value = serde_json::to_value(file).map_err(|err| err.to_string())?;
    docs.create(board, space, folder, kind, &value)
}

/// Gives document `doc` a new title, on this device, failing into `menu`.
/// Every kind's file keeps its title as `title`.
pub(super) fn rename_doc(docs: DeviceDocs, board: Uuid, doc: Uuid, title: String, menu: Mutation) {
    let renamed = docs.change::<Value, _>(board, doc, |file| {
        if let Some(file) = file.as_object_mut() {
            file.insert("title".to_owned(), Value::String(title));
        }
    });
    if let Err(err) = renamed {
        menu.fail(format!("Couldn't rename it: {err}"));
    }
}

/// Leaves a document's page for its space (or the board, if that's gone),
/// once it's been trashed or moved, in its place, so Back skips it.
pub(super) fn back_to_space(ctx: BoardCtx, space: Uuid) {
    history::leave_for(match ctx.space(space) {
        Some(space) => space_route(&space),
        None => Route::BoardPage { id: ctx.id() },
    });
}

/// A space's header: its icon and title, its ⋯ (failing into `errors`),
/// then `actions` (a New button).
#[component]
pub(super) fn SpaceHead(space: Space, errors: Mutation, #[props(default)] actions: Option<Element>) -> Element {
    let board_name = use_board().board.read().name.clone();
    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| errors.fail(err) }
                {actions}
            },
            SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
            span { "{space.title}" }
        }
    }
}

/// "New diagram" and the like: a + and `label`, or with `compact`, just the
/// + on a phone's header (`wk-head-label`).
#[component]
pub(super) fn NewButton(
    label: &'static str,
    #[props(default)] compact: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    if compact {
        return rsx! {
            button { class: "button button-primary button-small wk-head-button", r#type: "button",
                title: label,
                disabled,
                onclick: move |event| onclick.call(event),
                Icon { paths: icon::PLUS, size: 14 }
                span { class: "wk-head-label", "{label}" }
            }
        };
    }
    rsx! {
        button { class: "button button-primary button-small", r#type: "button",
            disabled,
            onclick: move |event| onclick.call(event),
            Icon { paths: icon::PLUS, size: 14 }
            "{label}"
        }
    }
}

/// A document's card in its space's list (`class`: `card dg-card`): `inside`
/// as a link to `route` (a box, not a link, while `renaming`, so clicking in
/// the title's box stays there), and its ⋯ (`menu`, a `DocMenu` at `"card"`)
/// in the corner on hovering it, and on right-clicking it.
#[component]
pub(super) fn DocCard(
    doc: Uuid,
    route: Route,
    class: &'static str,
    renaming: bool,
    inside: Element,
    menu: Element,
) -> Element {
    rsx! {
        div {
            class: "item-card",
            oncontextmenu: move |event| {
                event.prevent_default();
                open_menu(&doc_menu_id("card", doc));
            },
            if renaming {
                div { class, {inside} }
            } else {
                Link { class, to: route, {inside} }
            }
            span { class: "page-actions item-card-actions", {menu} }
        }
    }
}

/// Which `DocMenu` is whose: `place` tells its page's header's from a
/// list's.
pub(super) fn doc_menu_id(place: &str, doc: Uuid) -> String {
    format!("doc-{place}-{doc}")
}

/// A document's ⋯: open in a new tab (not in its own header, `place`
/// `"head"`, where it's open already), share (on a board with a public
/// overview, `BoardCtx::shareable`), rename, duplicate (with
/// `on_duplicated`, which opens the copy), `extra`, move to another folder
/// (from a list, if `movable`), move to the trash. The same in its page's
/// header and on its card or row. Renaming is up to where it is
/// (`on_rename`, then `TitleField` or `DocTitle`), as is what follows
/// trashing or moving it (`on_trashed`). Calls run on `menu`, and fail into
/// its error.
#[component]
pub(super) fn DocMenu(
    doc: Uuid,
    space: Uuid,
    /// The folder it's in, for moving it.
    #[props(default)]
    parent: Option<Uuid>,
    title: String,
    /// Where it opens.
    route: Route,
    place: &'static str,
    #[props(default)] trashed: bool,
    /// What the menu holds, for its label: "Rename and more: {title}".
    #[props(default = "Rename and more")]
    label: &'static str,
    #[props(default)] on_duplicated: Option<EventHandler<Uuid>>,
    #[props(default = true)] movable: bool,
    /// After Rename and Duplicate, for anyone who sees the menu.
    #[props(default)]
    extra: Option<Element>,
    menu: Mutation,
    on_rename: EventHandler<()>,
    on_trashed: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = ctx.docs;
    let can_edit = ctx.can_change_in(space, trashed);
    let can_delete = ctx.can_bin_id(space, doc) && !trashed;
    let head = place == "head";
    let has_extra = extra.is_some();
    let shareable = ctx.shareable() && !trashed;

    let on_trash = move |()| {
        docs.trash(board, doc, true);
        on_trashed.call(());
    };
    rsx! {
        Dropdown {
            id: doc_menu_id(place, doc),
            class: "page-action",
            label: format!("{label}: {title}"),
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            // Trashing brings its own line.
            if !head {
                DropdownNewTab { to: route.clone() }
            }
            if shareable {
                DropdownShare { to: route, title: title.clone() }
            }
            if (!head || shareable) && (can_edit || has_extra) {
                DropdownSeparator {}
            }
            if can_edit {
                DropdownAction { icon: icon::PENCIL, label: "Rename", onclick: move |()| on_rename.call(()) }
                if let Some(on_duplicated) = on_duplicated {
                    DropdownAction {
                        icon: icon::COPY,
                        label: "Duplicate",
                        onclick: move |()| menu.run_as("duplicate it", docs.duplicate(board, doc, None), move |copy| on_duplicated.call(copy)),
                    }
                }
            }
            {extra}
            if can_edit && movable && !head {
                MoveTo { space, doc, parent, on_moved: move |()| on_trashed.call(()) }
            }
            if can_delete {
                DropdownSeparator {}
                DropdownAction { danger: true, icon: icon::TRASH, label: "Move to trash", onclick: on_trash }
            }
        }
    }
}

/// A document's title in its page's header: a button that renames it
/// (`renaming`, which its ⋯ sets too) for those who can edit it, then a box
/// to type in, and just the title for the rest.
#[component]
pub(super) fn DocTitle(
    title: String,
    /// What it's the title of, for the box's label: "Diagram title".
    label: &'static str,
    max: usize,
    can_edit: bool,
    renaming: Signal<bool>,
    #[props(default = "dg-title")] class: &'static str,
    #[props(default = "dg-title-input")] input_class: &'static str,
    on_rename: EventHandler<String>,
) -> Element {
    let mut renaming = renaming;
    if renaming() {
        return rsx! {
            TitleField {
                title,
                label,
                max,
                class: input_class,
                on_done: move |next: Option<String>| {
                    renaming.set(false);
                    if let Some(next) = next {
                        on_rename.call(next);
                    }
                },
            }
        };
    }
    if can_edit {
        rsx! { button { class, r#type: "button", title: "Rename", onclick: move |_| renaming.set(true), "{title}" } }
    } else {
        rsx! { span { class, "{title}" } }
    }
}

/// What went wrong on a document's page (its ⋯, renaming it, downloading
/// it), atop it until dismissed.
#[component]
pub(super) fn ErrorBanner(
    mutation: Mutation,
    #[props(default = "dg-banner dg-banner-error")] class: &'static str,
) -> Element {
    let Some(err) = mutation.error() else {
        return rsx! {};
    };
    rsx! {
        div { class, role: "alert",
            span { "{err}" }
            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| mutation.clear(), "Dismiss" }
        }
    }
}

/// A document's page while it comes, or once it's not there (`gone`): its
/// header says `heading` ("Diagram"); then "This {noun} isn't here".
#[component]
pub(super) fn DocPageMissing(
    heading: &'static str,
    noun: &'static str,
    icon: &'static [&'static str],
    gone: bool,
) -> Element {
    let board = use_board().id();
    rsx! {
        PaneHeader { span { "{heading}" } }
        div { class: "bw-scroll",
            if gone {
                NotHere { icon, noun, back: Route::BoardPage { id: board },
                    hint: "It may have been deleted, or moved somewhere you can't see."
                }
            } else {
                Loading {}
            }
        }
    }
}

/// Atop a document opened from the trash (`at`): Restore, or Delete for
/// good, which asks `delete_prompt` first and then goes to the board's
/// trash.
#[component]
pub(super) fn DocTrashed(
    board: Uuid,
    doc: Uuid,
    at: DateTime<Utc>,
    can_delete: bool,
    /// "This {noun} was moved to the trash …"
    noun: &'static str,
    delete_prompt: &'static str,
) -> Element {
    let docs = use_device_docs();
    let action = use_mutation();
    rsx! {
        TrashedBanner {
            noun,
            when: when_edited(&ago(at)),
            can_delete,
            delete_prompt,
            mutation: action,
            on_restore: move |()| docs.trash(board, doc, false),
            on_delete: move |()| {
                action.run_as("delete it", docs.delete(board, doc), move |()| {
                    navigator().replace(Route::Trash { id: board });
                });
            },
        }
        ErrorLine { error: action.error(), class: "form-error wk-list-error" }
    }
}
