//! Making a project space, and changing one: a dialog with the kinds to
//! pick from (new spaces only), a title, an emoji to show in place of the
//! kind's icon, and who sees it (`visibility::VisibilityChoice`); for
//! editors, a way to the trash. Opened from the overview's + tile, the
//! side panel's +, and a space's ⋯ menu (`SpaceActions`), which also
//! changes who sees it, and its icon (`IconDialog`, which a page's ⋯ menu
//! opens too), on their own.
//!
//! It's a `popover`, like the footer's contact form: drawn above the page,
//! closed by Esc or a click outside. There's one per board, told what it's
//! for by `BoardCtx::dialog`.

use std::future::Future;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx, folders,
    space::{SpaceIcon, space_route},
    templates::TemplateFor,
    use_board,
    visibility::{VisibilityChoice, level_icon, levels, why_not},
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownItem, DropdownNewTab, DropdownSeparator, EmojiPicker, ErrorLine,
        PopoverDialog, capitalized,
        icon::{self, Icon},
        share::{Shared, share},
        use_mutation,
    },
    error_text,
    shell::use_me,
};
use models::{
    board::Permission,
    folder::FOLDER,
    page::{PageFile, PageSummary},
    space::{MENU_KINDS, Space, SpaceKind, Visibility},
    space_doc::Kind,
};

pub(super) const DIALOG: &str = "space-dialog";
pub(super) const ICON_DIALOG: &str = "space-icon-dialog";

/// What `IconDialog` changes the icon of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum IconFor {
    Space(Space),
    Page(PageSummary),
}

/// The id of `space`'s ⋯ menu (`SpaceActions`) at `place`, to open it from
/// elsewhere (`dropdown::open`).
pub(super) fn menu_id(place: &str, space: Uuid) -> String {
    format!("{place}-space-{space}")
}

/// Moves a space, with everything in it, to the trash. If what's open
/// (`open`) was in it, goes to the overview.
pub(super) async fn trash(ctx: BoardCtx, id: Uuid, open: Route) -> Result<(), String> {
    let board = ctx.id();
    api::spaces::trash_space(board, id).await.map_err(|err| error_text(&err))?;
    let inside = match open {
        Route::SpacePage { space, .. } => space == id,
        Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => {
            ctx.pages.peek().iter().any(|p| p.id == page && p.space_id == id)
        }
        _ => false,
    };
    ctx.fetch_nav().await;
    ctx.docs.refresh(board);
    if inside {
        navigator().push(Route::BoardPage { id: board });
    }
    Ok(())
}

/// The new space menu's kinds: the first `MENU_KINDS` of `order` (the
/// board's), and the others in `ALL`'s order. `ALL`'s order throughout if
/// `order` is empty or leaves some out.
fn kinds_for_menu(order: &[SpaceKind]) -> (Vec<SpaceKind>, Vec<SpaceKind>) {
    let mut ranked: Vec<SpaceKind> = order.iter().copied().filter(|kind| SpaceKind::ALL.contains(kind)).collect();
    ranked.dedup();
    ranked.extend(SpaceKind::ALL.iter().copied().filter(|kind| !order.contains(kind)));
    let top: Vec<SpaceKind> = ranked.iter().copied().take(MENU_KINDS).collect();
    let rest = SpaceKind::ALL.iter().copied().filter(|kind| !top.contains(kind)).collect();
    (top, rest)
}

#[component]
pub(super) fn SpaceDialog() -> Element {
    let ctx = use_board();
    let title = if ctx.dialog.value().flatten().is_some() { "Space settings" } else { "New project space" };
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog", title,
            {ctx.dialog.render(|space| rsx! { SpaceForm { space } })}
        }
    }
}

#[component]
fn SpaceForm(space: Option<Space>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let editing = space.clone();
    // The kinds, those this board most likely wants first (see
    // `backend::space_order`): the first `MENU_KINDS`, then the rest behind
    // "More", in their usual order. Taken as the dialog opens, so they don't
    // move about while it's open. No custom apps in the iOS app for now:
    // they're made at a keyboard (and hidden on phone-sized screens,
    // spaces.css).
    let (top, rest) = use_hook(|| {
        let (mut top, mut rest) = kinds_for_menu(&ctx.nav.peek().space_order);
        if cfg!(target_os = "ios") {
            top.retain(|kind| *kind != SpaceKind::App);
            rest.retain(|kind| *kind != SpaceKind::App);
        }
        (top, rest)
    });
    let kind = use_signal(|| space.as_ref().map_or(top[0], |space| space.kind));
    // A new space starts named after its kind, so nobody has to think of a
    // title; picking another kind renames it too, until they type their own.
    let default_title = move |kind: SpaceKind| kind.default_title(&ctx.nav.peek().spaces);
    let mut title = use_signal(|| match &space {
        Some(space) => space.title.clone(),
        None => default_title(top[0]),
    });
    let mut emoji = use_signal(|| space.as_ref().and_then(|space| space.emoji.clone()));
    // Who sees it. A new one starts private for members whose role can't
    // add shared spaces, since that's all they can add.
    let can_share = ctx.can(Permission::Spaces);
    let choice = use_signal(|| match &space {
        Some(space) => space.visibility(),
        None if can_share => Visibility::Board,
        None => Visibility::Private,
    });
    let mut picking = use_signal(|| false);
    let save = use_mutation();
    let board = ctx.id();

    let submit = {
        let editing = editing.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut name = title.peek().trim().to_owned();
            if name.is_empty() && editing.is_none() {
                name = default_title(kind());
            }
            if let Err(err) = Space::validate_title(&name) {
                save.fail(capitalized(&err));
                return;
            }
            // One call either way, so a failure leaves nothing half
            // changed, and is shown while the dialog's still open.
            save.clear();
            let to = choice();
            match &editing {
                None => save.run_then(
                    sentence(api::spaces::create_space_as(board, kind(), name, emoji(), to)),
                    move |created| async move {
                        ctx.fetch_nav().await;
                        ctx.dialog.close();
                        navigator().push(space_route(&created));
                    },
                ),
                Some(space) => save.run_then(
                    sentence(api::spaces::save_space(board, space.id, name, emoji(), to)),
                    move |_| async move {
                        ctx.fetch_nav().await;
                        ctx.dialog.close();
                    },
                ),
            }
        }
    };
    let to_trash = {
        let editing = editing.clone();
        move |_| {
            let Some(space) = editing.clone() else {
                return;
            };
            let gone = trash(ctx, space.id, route.clone());
            save.run(async move { gone.await.map_err(|err| capitalized(&err)) }, move |()| ctx.dialog.close());
        }
    };
    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            if editing.is_none() {
                KindPicker { top: top.clone(), rest: rest.clone(), kind, title }
            }
            label { r#for: "space-title", "Title" }
            div { class: "space-title-row",
                button {
                    class: "space-icon-button",
                    r#type: "button",
                    title: "Choose an emoji",
                    "aria-label": "Choose an emoji",
                    "aria-expanded": picking(),
                    onclick: move |_| picking.toggle(),
                    SpaceIcon { kind: kind(), emoji: emoji(), size: 20 }
                }
                input {
                    id: "space-title",
                    r#type: "text",
                    required: editing.is_some(),
                    autocomplete: "off",
                    maxlength: Space::MAX_TITLE as i64,
                    placeholder: "{kind().placeholder()}",
                    value: "{title}",
                    oninput: move |event| title.set(event.value()),
                }
            }
            if picking() {
                EmojiPicker {
                    current: emoji(),
                    reset: format!("Use the {} icon", kind().label().to_lowercase()),
                    onpick: move |picked| {
                        emoji.set(picked);
                        picking.set(false);
                    },
                }
            }
            VisibilityChoice { space: editing.clone(), kind: kind(), choice }
            ErrorLine { error: save.error() }
            // Not `DialogActions`: Move to trash sits in the same row.
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: save.busy(),
                    if editing.is_none() { "Create" } else { "Save" }
                }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": DIALOG,
                    "popovertargetaction": "hide",
                    "Cancel"
                }
                if editing.as_ref().is_some_and(|space| ctx.can_in(space.id, Permission::Delete)) {
                    button { class: "button button-ghost button-small space-trash", r#type: "button", disabled: save.busy(), onclick: to_trash,
                        Icon { paths: icon::TRASH, size: 14 }
                        "Move to trash"
                    }
                }
            }
        }
    }
}

/// The server's answer, its error a sentence as the checks here make them.
async fn sentence<T>(call: impl Future<Output = Result<T, HttpError>>) -> Result<T, String> {
    call.await.map_err(|err| capitalized(&error_text(&err)))
}

/// A new space's kinds to pick from: `top`, then `rest` behind "More
/// kinds". Picking one renames the space after it, unless its title was
/// typed.
#[component]
fn KindPicker(top: Vec<SpaceKind>, rest: Vec<SpaceKind>, kind: Signal<SpaceKind>, title: Signal<String>) -> Element {
    let ctx = use_board();
    let mut more = use_signal(|| false);
    let default_title = move |kind: SpaceKind| kind.default_title(&ctx.nav.peek().spaces);
    let shown: Vec<SpaceKind> = if more() { top.iter().chain(&rest).copied().collect() } else { top.clone() };
    rsx! {
        p { class: "space-form-label", id: "space-kind-label", "What's it for?" }
        div { class: "space-kinds", role: "radiogroup", "aria-labelledby": "space-kind-label",
            for option in shown {
                button {
                    key: "{option.slug()}",
                    class: if kind() == option { "space-kind space-kind-on" } else { "space-kind" },
                    "data-kind": option.slug(),
                    r#type: "button",
                    role: "radio",
                    "aria-checked": kind() == option,
                    onclick: move |_| {
                        let renamed = *title.peek() == default_title(kind());
                        kind.set(option);
                        if renamed || title.peek().trim().is_empty() {
                            title.set(default_title(option));
                        }
                    },
                    span { class: "space-kind-icon", Icon { paths: icon::space_kind(option), size: 20 } }
                    span { class: "space-kind-text",
                        strong { "{option.label()}" }
                        span { "{option.description()}" }
                    }
                }
            }
        }
        if !rest.is_empty() {
            button {
                class: "wk-text-button space-kinds-more",
                r#type: "button",
                "aria-expanded": more(),
                onclick: move |_| more.toggle(),
                if more() { "Fewer kinds" } else { "More kinds ({rest.len()})" }
            }
        }
    }
}

/// A space's ⋯ menu, on every space: who sees it (Visibility, which opens
/// to the levels, each opening `visibility::VisibilityDialog`), a new page
/// from a template (spaces with a page tree), its settings, its public
/// link, the trash.
#[component]
pub(super) fn SpaceActions(space: Space, place: &'static str, onerror: EventHandler<String>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let me = use_me().map(|me| me.id);
    let mine = space.created_by.is_some() && space.created_by == me;
    let can_edit = ctx.can_in(space.id, Permission::Spaces) || mine;
    let can_delete = ctx.can_in(space.id, Permission::Delete);
    let from_template = space.kind.has_page_tree() && ctx.can_in(space.id, Permission::Edit);
    let takes_folders = FOLDER.spaces().contains(&space.kind) && ctx.can_in(space.id, Permission::Edit);
    let mut showing = use_signal(|| false);
    let id = space.id;
    // A new folder goes in the one open, if this space's is, and is named
    // where it's made: the side panel's tree, or the space's own list.
    let new_in = if place == "side" && space.kind.has_page_tree() { "tree" } else { "list" };
    let open_folder = match &route {
        Route::SpacePage { space, folder, .. } if *space == id => *folder,
        _ => None,
    };
    let title = space.title.clone();
    let settings = space.clone();
    let icon_of = space.clone();
    let current = space.visibility();
    let shared_title = space.title.clone();
    let on_share = move |_| {
        let title = shared_title.clone();
        spawn(async move {
            if share(&Route::PublicWiki { space: id }, &title, None).await == Shared::Failed {
                onerror.call("Couldn't share the link; open the space's settings to see it".to_owned());
            }
        });
    };
    let on_trash = move |_| {
        let route = route.clone();
        spawn(async move {
            if let Err(err) = trash(ctx, id, route).await {
                onerror.call(format!("Couldn't move it to the trash: {err}"));
            }
        });
    };

    rsx! {
        Dropdown {
            id: menu_id(place, id),
            class: "page-action",
            label: format!("Settings and more: {title}"),
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            // Not in the space's own header, where it's open already.
            if place != "head" {
                DropdownNewTab { to: space_route(&space) }
                DropdownSeparator {}
            }
            // Stays open, to show the levels under it.
            button {
                class: "dropdown-item",
                r#type: "button",
                role: "menuitem",
                "aria-expanded": showing(),
                onclick: move |_| showing.toggle(),
                Icon { paths: icon::EYE, size: 16 }
                span { class: "dropdown-item-text", "Visibility" }
                span { class: "dropdown-item-hint", "{current.label()}" }
                Icon { paths: if showing() { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, size: 14 }
            }
            if showing() {
                for level in levels(space.kind, me) {
                    {
                        let refused = why_not(ctx, Some(&space), space.kind, me, &level);
                        let on = current.same_level(&level);
                        let space = space.clone();
                        // Chosen members start as they are, or just you.
                        let to = match (&level, &space.members) {
                            (Visibility::Members(_), Some(members)) => Visibility::Members(members.clone()),
                            _ => level.clone(),
                        };
                        rsx! {
                            if refused.is_some() && !on {
                                button {
                                    key: "{level.slug()}",
                                    class: "dropdown-item dropdown-sub",
                                    r#type: "button",
                                    role: "menuitemradio",
                                    "aria-checked": "false",
                                    disabled: true,
                                    title: refused,
                                    Icon { paths: level_icon(&level), size: 16 }
                                    span { class: "dropdown-item-text", "{level.label()}" }
                                }
                            } else {
                                DropdownItem {
                                    key: "{level.slug()}",
                                    selected: on,
                                    onclick: move |_| {
                                        // The same level again is nothing to change,
                                        // but a list to pick again.
                                        if !on || matches!(to, Visibility::Members(_)) {
                                            ctx.visibility.open((space.clone(), to.clone()));
                                        }
                                    },
                                    span { class: "dropdown-sub-icon", Icon { paths: level_icon(&level), size: 16 } }
                                    span { class: "dropdown-item-text",
                                        if on && matches!(level, Visibility::Members(_)) { "Chosen members…" } else { "{level.label()}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if from_template || takes_folders {
                DropdownSeparator {}
            }
            if takes_folders {
                DropdownAction { onclick: move |_| folders::new_folder(ctx, id, open_folder, new_in, onerror), icon: icon::FOLDER, label: "New folder" }
            }
            if from_template {
                DropdownAction { onclick: move |_| ctx.template.open(TemplateFor { space: id, parent: None }), icon: icon::TEMPLATE, label: "New page from template…" }
            }
            if can_edit {
                DropdownSeparator {}
                DropdownAction { onclick: move |_| ctx.icon.open(IconFor::Space(icon_of.clone())), icon: icon::SMILE, label: "Change icon" }
                DropdownAction { onclick: move |_| ctx.dialog.open(Some(settings.clone())), icon: icon::PENCIL, label: "Settings" }
            }
            if space.is_public {
                DropdownAction { onclick: on_share, icon: icon::SHARE, label: "Share public link" }
            }
            if can_delete {
                DropdownSeparator {}
                DropdownAction { danger: true, onclick: on_trash, icon: icon::TRASH, label: "Move to trash" }
            }
        }
    }
}

/// A space's or a page's icon on its own: what their ⋯ menus' Change icon
/// opens. Picking one saves it. One per board, like the space dialog.
#[component]
pub(super) fn IconDialog() -> Element {
    let ctx = use_board();
    let title = match ctx.icon.value() {
        Some(IconFor::Space(space)) => format!("Icon for {}", space.title),
        Some(IconFor::Page(page)) => format!("Icon for {}", page.display_title()),
        None => "Icon".to_owned(),
    };
    rsx! {
        PopoverDialog { id: ICON_DIALOG, class: "space-dialog", title,
            {ctx.icon.render(|of| match of {
                IconFor::Space(space) => rsx! { IconForm { space } },
                IconFor::Page(page) => rsx! { PageIconForm { page } },
            })}
        }
    }
}

#[component]
fn IconForm(space: Space) -> Element {
    let ctx = use_board();
    let saving = use_mutation();
    let board = ctx.id();
    let pick = {
        let space = space.clone();
        move |picked: Option<String>| {
            if saving.busy() {
                return;
            }
            if picked == space.emoji {
                ctx.icon.close();
                return;
            }
            let (id, title) = (space.id, space.title.clone());
            saving.run_then(sentence(api::spaces::update_space(board, id, title, picked)), move |()| async move {
                ctx.fetch_nav().await;
                ctx.icon.close();
            });
        }
    };
    rsx! {
        div { class: "form space-form",
            EmojiPicker {
                current: space.emoji.clone(),
                reset: format!("Use the {} icon", space.kind.label().to_lowercase()),
                onpick: pick,
            }
            ErrorLine { error: saving.error() }
        }
    }
}

/// A page's icon, as the page's own icon button picks it: written to its
/// document on this device, so it shows at once in the side panel (and the
/// page, if it's open).
#[component]
fn PageIconForm(page: PageSummary) -> Element {
    let ctx = use_board();
    let mut error = use_signal(|| None::<String>);
    let board = ctx.id();
    let id = page.id;
    let before = page.emoji.clone();
    let pick = move |picked: Option<String>| {
        if picked == before {
            ctx.icon.close();
            return;
        }
        error.set(None);
        match ctx.docs.change::<PageFile, _>(board, id, |page| page.emoji = picked) {
            Ok(()) => ctx.icon.close(),
            Err(err) => error.set(Some(capitalized(&err))),
        }
    };
    rsx! {
        div { class: "form space-form",
            EmojiPicker { current: page.emoji.clone(), reset: "Remove icon", onpick: pick }
            ErrorLine { error: error() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_leads_with_the_boards_order_and_keeps_the_rest_in_theirs() {
        let order = [SpaceKind::Latex, SpaceKind::Study, SpaceKind::Slides, SpaceKind::Pages, SpaceKind::Todo];
        let (top, rest) = kinds_for_menu(&order);
        assert_eq!(top, [SpaceKind::Latex, SpaceKind::Study, SpaceKind::Slides, SpaceKind::Pages]);
        let usual: Vec<SpaceKind> = SpaceKind::ALL.iter().copied().filter(|kind| !top.contains(kind)).collect();
        assert_eq!(rest, usual);
        assert_eq!(top.len() + rest.len(), SpaceKind::ALL.len());
    }

    #[test]
    fn without_an_order_its_the_usual_one() {
        let (top, rest) = kinds_for_menu(&[]);
        assert_eq!(top, SpaceKind::ALL[..MENU_KINDS]);
        assert_eq!(rest, SpaceKind::ALL[MENU_KINDS..]);
    }
}
