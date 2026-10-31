//! Making a project space, and changing one: a dialog with the kinds to
//! pick from (new spaces only), a title, and an emoji to show in place of
//! the kind's icon. Who sees it: the whole board, or (private) only whoever
//! made it; any member can make a private one, only the creator can make a
//! shared one private, and sharing takes `Permission::Spaces`. For a wiki,
//! whether it's public; for editors, a way to the trash. Opened from the overview's + tile, the side panel's +, and a
//! space's ⋯ menu (`SpaceActions`).
//!
//! It's a `popover`, like the footer's contact form: drawn above the page,
//! closed by Esc or a click outside. There's one per board, told what it's
//! for by `BoardCtx::dialog`.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, space::{SpaceIcon, space_route}, use_board};
use models::{
    board::Permission,
    space::{EMOJI_CHOICES, Space, SpaceKind, clean_emoji},
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, ErrorLine, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    copy_link, error_text, keyed,
    shell::use_me,
};

const DIALOG: &str = "space-dialog";

/// Opens the dialog: for a new space (`None`), or to change `space`.
pub(super) fn open(ctx: BoardCtx, space: Option<Space>) {
    let mut dialog = ctx.dialog;
    let opened = dialog.peek().0 + 1;
    dialog.set((opened, space));
    popover::show(DIALOG);
}

fn close() {
    popover::hide(DIALOG);
}

/// Moves a space, with everything in it, to the trash. If what's open
/// (`open`) was in it, goes to the overview.
pub(super) async fn trash(ctx: BoardCtx, id: Uuid, open: Route) -> Result<(), String> {
    let board = ctx.id();
    api::spaces::trash_space(board, id).await.map_err(|err| error_text(&err))?;
    let inside = {
        let nav = ctx.nav.peek();
        match open {
            Route::SpacePage { space, .. } => space == id,
            Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => {
                nav.pages.iter().any(|p| p.id == page && p.space_id == id)
            }
            _ => false,
        }
    };
    ctx.fetch_nav().await;
    if inside {
        navigator().push(Route::BoardPage { id: board });
    }
    Ok(())
}

#[component]
pub(super) fn SpaceDialog() -> Element {
    let ctx = use_board();
    let (opened, space) = ctx.dialog.read().clone();
    let title = if space.is_some() { "Space settings" } else { "New project space" };
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog", title,
            // Keyed, so each opening starts with a fresh form.
            {keyed(rsx! { SpaceForm { key: "{opened}", space } })}
        }
    }
}

#[component]
fn SpaceForm(space: Option<Space>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let editing = space.clone();
    let mut kind = use_signal(|| space.as_ref().map_or(SpaceKind::Pages, |space| space.kind));
    // A new space starts named after its kind, so nobody has to think of a
    // title; picking another kind renames it too, until they type their own.
    let default_title = move |kind: SpaceKind| kind.default_title(&ctx.nav.peek().spaces);
    let mut title = use_signal(|| match &space {
        Some(space) => space.title.clone(),
        None => default_title(SpaceKind::Pages),
    });
    let mut emoji = use_signal(|| space.as_ref().and_then(|space| space.emoji.clone()));
    let mut public = use_signal(|| space.as_ref().is_some_and(|space| space.is_public));
    // Whether only its creator sees it. A new one starts private for members
    // whose role can't add shared spaces, since that's all they can add.
    let can_share = ctx.can(Permission::Spaces);
    let mut private = use_signal(|| space.as_ref().map_or(!can_share, |space| space.private));
    let me = use_me().map(|me| me.id);
    // Who can change it: the creator, to make it private; with the role for
    // it, to share their private one.
    let can_set_private = match &space {
        None => true,
        Some(space) if space.private => can_share,
        Some(space) => space.created_by.is_some() && space.created_by == me,
    };
    let mut picking = use_signal(|| false);
    let mut typed = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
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
                error.set(Some(capitalized(&err)));
                return;
            }
            busy.set(true);
            error.set(None);
            let editing = editing.clone();
            spawn(async move {
                let result = match &editing {
                    None => match api::spaces::create_space(board, kind(), name, emoji(), private()).await {
                        Ok(created) => {
                            let mut nav = ctx.nav;
                            nav.write().spaces.push(created.clone());
                            close();
                            navigator().push(space_route(&created));
                            Ok(())
                        }
                        Err(err) => Err(err),
                    },
                    Some(space) => {
                        let private = private();
                        // Made private first and shared last, so that in
                        // between it's theirs and they may rename it.
                        let mut result = Ok(());
                        if private && !space.private {
                            result = api::spaces::set_space_private(board, space.id, true).await;
                        }
                        if result.is_ok() && (name != space.title || emoji() != space.emoji) {
                            result = api::spaces::update_space(board, space.id, name, emoji()).await;
                        }
                        if result.is_ok() && !private && public() != space.is_public {
                            result = api::spaces::set_space_public(board, space.id, public()).await;
                        }
                        if result.is_ok() && !private && space.private {
                            result = api::spaces::set_space_private(board, space.id, false).await;
                        }
                        if result.is_ok() {
                            ctx.fetch_nav().await;
                            close();
                        }
                        result
                    }
                };
                if let Err(err) = result {
                    error.set(Some(capitalized(&error_text(&err))));
                }
                busy.set(false);
            });
        }
    };
    let to_trash = {
        let editing = editing.clone();
        move |_| {
            let Some(space) = editing.clone() else {
                return;
            };
            busy.set(true);
            let route = route.clone();
            spawn(async move {
                match trash(ctx, space.id, route).await {
                    Ok(()) => close(),
                    Err(err) => error.set(Some(capitalized(&err))),
                }
                busy.set(false);
            });
        }
    };
    let mut use_typed = move |_: ()| {
        let cleaned = clean_emoji(&typed.peek());
        match cleaned {
        Ok(picked) => {
            emoji.set(Some(picked));
            typed.set(String::new());
            picking.set(false);
            error.set(None);
        }
        Err(err) => error.set(Some(capitalized(&err))),
        }
    };

    // What the icon button shows: the emoji picked, or the kind's icon.
    let preview = Space {
        id: Uuid::nil(),
        board_id: board,
        kind: kind(),
        title: String::new(),
        emoji: emoji(),
        is_public: false,
        private: false,
        created_by: None,
        count: 0,
    };
    let can_be_public = editing.as_ref().is_some_and(|space| space.kind.can_be_public());
    let public_link = editing.as_ref().map(|space| Route::PublicWiki { space: space.id }.to_string());
    let what_public = match editing.as_ref().map(|space| space.kind) {
        Some(SpaceKind::Diagram) => "see its diagrams",
        Some(SpaceKind::Slides) => "see its presentations",
        Some(SpaceKind::Study) => "see its decks and notes, and flip through the cards",
        _ => "read it",
    };
    // What the change picked would hide, before it's saved: links and
    // embeds elsewhere of what's in it that would stop showing.
    let change = editing.as_ref().and_then(|space| {
        if private() && !space.private {
            Some(api::items::VisibilityChange::MakePrivate)
        } else if space.is_public && (!public() || private()) {
            Some(api::items::VisibilityChange::Unpublish)
        } else {
            None
        }
    });
    let editing_id = editing.as_ref().map(|space| space.id);
    let hidden = use_resource(use_reactive!(|(change, editing_id)| async move {
        match (change, editing_id) {
            (Some(change), Some(space)) => api::items::hidden_links(board, space, change).await.ok(),
            _ => None,
        }
    }));
    let warning = (*hidden.read()).flatten().filter(|hidden| hidden.any()).map(hidden_text);

    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            if editing.is_none() {
                p { class: "space-form-label", id: "space-kind-label", "What's it for?" }
                div { class: "space-kinds", role: "radiogroup", "aria-labelledby": "space-kind-label",
                    for option in SpaceKind::ALL {
                        button {
                            key: "{option.slug()}",
                            class: if kind() == option { "space-kind space-kind-on" } else { "space-kind" },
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
                    SpaceIcon { space: preview, size: 20 }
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
                div { class: "emoji-picker",
                    div { class: "emoji-grid", role: "listbox", "aria-label": "Emoji",
                        for choice in EMOJI_CHOICES.iter().copied() {
                            button {
                                key: "{choice}",
                                class: if emoji().as_deref() == Some(choice) { "emoji-choice emoji-choice-on" } else { "emoji-choice" },
                                r#type: "button",
                                role: "option",
                                "aria-selected": emoji().as_deref() == Some(choice),
                                onclick: move |_| {
                                    emoji.set(Some(choice.to_owned()));
                                    picking.set(false);
                                },
                                "{choice}"
                            }
                        }
                    }
                    div { class: "emoji-other",
                        input {
                            r#type: "text",
                            placeholder: "Or paste any emoji",
                            "aria-label": "Any other emoji",
                            value: "{typed}",
                            oninput: move |event| typed.set(event.value()),
                            onkeydown: move |event| {
                                if event.key() == Key::Enter {
                                    event.prevent_default();
                                    use_typed(());
                                }
                            },
                        }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| use_typed(()), "Use it" }
                        if emoji().is_some() {
                            button {
                                class: "button button-ghost button-small",
                                r#type: "button",
                                onclick: move |_| {
                                    emoji.set(None);
                                    picking.set(false);
                                },
                                "Use the {kind().label().to_lowercase()} icon"
                            }
                        }
                    }
                }
            }
            if can_set_private {
                fieldset { class: "space-who",
                    legend { class: "space-form-label", "Who can see it?" }
                    label { class: "space-public",
                        input {
                            r#type: "radio",
                            name: "space-who",
                            checked: !private(),
                            disabled: !can_share,
                            onchange: move |_| private.set(false),
                        }
                        span {
                            strong { "The whole board" }
                            if can_share {
                                " Every member sees it, and works in it as their role allows."
                            } else {
                                " Your role can't add shared spaces; someone who manages spaces can."
                            }
                        }
                    }
                    label { class: "space-public",
                        input {
                            r#type: "radio",
                            name: "space-who",
                            checked: private(),
                            onchange: move |_| private.set(true),
                        }
                        span {
                            strong { "Only me" }
                            if editing.as_ref().is_some_and(|space| !space.private) {
                                " Private: nobody else on the board can see it or anything in it, from the moment you save."
                            } else {
                                " Private: nobody else on the board can see it or anything in it. Good for your own notes."
                            }
                        }
                    }
                }
            } else if editing.as_ref().is_some_and(|space| space.private) {
                p { class: "form-hint", "Private: only you can see it. Your role can't share spaces with the board." }
            }
            if can_be_public && !private() && ctx.can(Permission::Publish) {
                label { class: "space-public",
                    input { r#type: "checkbox", checked: public(), onchange: move |event| public.set(event.checked()) }
                    span {
                        strong { "Public" }
                        " Anyone with the link can {what_public}, signed in or not, and search engines can find it. Only the board's members can edit it."
                    }
                }
                if public() {
                    if let Some(link) = public_link {
                        p { class: "form-hint space-public-link", "Its address: "
                            a { href: "{link}", target: "_blank", "{link}" }
                        }
                    }
                }
            }
            if let Some(warning) = warning {
                p { class: "form-hint space-hidden-links", role: "status",
                    Icon { paths: icon::ALERT, size: 14 }
                    span { "{warning}" }
                }
            }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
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
                    button { class: "button button-ghost button-small space-trash", r#type: "button", disabled: busy(), onclick: to_trash,
                        Icon { paths: icon::TRASH, size: 14 }
                        "Move to trash"
                    }
                }
            }
        }
    }
}

/// A space's ⋯ menu: its settings, its public link, the trash. Nothing for
/// viewers, unless there's a public link to copy or it's theirs (to make
/// private).
#[component]
pub(super) fn SpaceActions(space: Space, place: &'static str, onerror: EventHandler<String>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let me = use_me().map(|me| me.id);
    let mine = space.created_by.is_some() && space.created_by == me;
    let can_edit = ctx.can_in(space.id, Permission::Spaces) || mine;
    let can_delete = ctx.can_in(space.id, Permission::Delete);
    if !can_edit && !can_delete && !space.is_public {
        return rsx! {};
    }
    let id = space.id;
    let title = space.title.clone();
    let settings = space.clone();
    let on_copy = move |_| {
        spawn(async move {
            if !copy_link(&Route::PublicWiki { space: id }).await {
                onerror.call("Couldn't copy the link; open the space's settings to see it".to_owned());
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
            id: format!("{place}-space-{id}"),
            class: "page-action",
            label: format!("Settings and more: {title}"),
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            if can_edit {
                DropdownAction { onclick: move |_| open(ctx, Some(settings.clone())),
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Settings" }
                }
            }
            if space.is_public {
                DropdownAction { onclick: on_copy,
                    Icon { paths: icon::LINK, size: 16 }
                    span { class: "dropdown-item-text", "Copy public link" }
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

/// What the settings say a change would hide.
fn hidden_text(hidden: models::item::HiddenLinks) -> String {
    let count = |n: i64, where_: &str| match n {
        1 => format!("1 page or other text {where_}"),
        n => format!("{n} pages or other texts {where_}"),
    };
    let texts = match (hidden.here, hidden.elsewhere) {
        (here, 0) => count(here, "on this board"),
        (0, elsewhere) => count(elsewhere, "on other boards"),
        (here, elsewhere) => format!("{} and {elsewhere} on other boards", count(here, "on this board")),
    };
    let verb = if hidden.here + hidden.elsewhere == 1 { "links to or embeds" } else { "link to or embed" };
    format!("{texts} {verb} what's in it. Once you save, they'll say \"No longer visible\" instead.")
}

/// Errors read as lowercase phrases; on their own in the form, they start
/// with a capital.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
