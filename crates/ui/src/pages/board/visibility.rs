//! Who sees a space (`Visibility`): only whoever added it, chosen members,
//! the whole board, or anyone with the link. `VisibilityChoice` picks one
//! (with the members, for chosen members), for the space dialog and for
//! `VisibilityDialog`, which a space's ⋯ menu opens at the level picked
//! there (`open`). What's offered follows the server's rules
//! (`actions::spaces::set_visibility`), which decide in the end.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, use_board};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine, LoadingInline, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    error_text, keyed,
    shell::use_me,
};
use models::{
    board::Permission,
    page::{PageLimit, PageSummary, PageVisibility},
    space::{Space, SpaceKind, Visibility},
};

const DIALOG: &str = "space-visibility";

/// The levels, fewest who see it first; public only for kinds that can be.
pub(super) fn levels(kind: SpaceKind, me: Option<Uuid>) -> Vec<Visibility> {
    let mut levels = vec![Visibility::Private, Visibility::Members(me.into_iter().collect()), Visibility::Board];
    if kind.can_be_public() {
        levels.push(Visibility::Public);
    }
    levels
}

/// The icon for a level.
pub(super) fn level_icon(level: &Visibility) -> &'static [&'static str] {
    match level {
        Visibility::Private => icon::LOCK,
        Visibility::Members(_) => icon::PEOPLE,
        Visibility::Board => icon::HOME,
        Visibility::Public => icon::GLOBE,
    }
}

/// Why you can't change `space` (`None`: a new one) of `kind` to `to`'s
/// level, if you can't. The current level is always fine (a new list of
/// members is checked like choosing them).
pub(super) fn why_not(
    ctx: BoardCtx,
    space: Option<&Space>,
    kind: SpaceKind,
    me: Option<Uuid>,
    to: &Visibility,
) -> Option<&'static str> {
    let was = space.map(Space::visibility);
    if was.as_ref().is_some_and(|was| was.same_level(to)) && !matches!(to, Visibility::Members(_)) {
        return None;
    }
    let creator = space.is_none_or(|space| space.created_by.is_some() && space.created_by == me);
    if was == Some(Visibility::Public) && !ctx.can(Permission::Publish) {
        return Some("Only members who can publish spaces can stop it being public.");
    }
    match to {
        Visibility::Private if !creator => Some("Only whoever added it can make it private."),
        Visibility::Members(_) if !creator && !ctx.can(Permission::Spaces) => {
            Some("Choosing members takes the Manage spaces permission, unless you added it.")
        }
        Visibility::Board if !ctx.can(Permission::Spaces) => {
            Some("Sharing with the whole board takes the Manage spaces permission.")
        }
        Visibility::Public if !kind.can_be_public() => Some("This kind of space can't be public."),
        Visibility::Public if !ctx.can(Permission::Publish) => {
            Some("Making it public takes the Publish spaces permission.")
        }
        Visibility::Public
            if !matches!(was, Some(Visibility::Board | Visibility::Public)) && !ctx.can(Permission::Spaces) =>
        {
            Some("Making it public takes the Manage spaces permission too.")
        }
        _ => None,
    }
}

/// What a level means, for the choice's description.
fn meaning(level: &Visibility, kind: SpaceKind) -> String {
    match level {
        Visibility::Private => "Only you. Nobody else on the board sees it or anything in it.".into(),
        Visibility::Members(_) => "Only the members you choose, and you. They work in it as their roles allow.".into(),
        Visibility::Board => "Every member sees it, and works in it as their role allows.".into(),
        Visibility::Public => {
            let what = match kind {
                SpaceKind::Diagram => "see its diagrams",
                SpaceKind::Slides => "see its presentations",
                SpaceKind::Study => "see its decks and notes, and flip through the cards",
                _ => "read it",
            };
            format!(
                "Anyone with the link can {what}, signed in or not, and search engines can find it. Only the board's members can edit it."
            )
        }
    }
}

/// Picks who sees `space` (`None`: a new one, of `kind`) into `choice`,
/// with the board's members to tick for chosen members, and what the
/// change would hide.
#[component]
pub(super) fn VisibilityChoice(space: Option<Space>, kind: SpaceKind, choice: Signal<Visibility>) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let board = ctx.id();
    let current = choice();
    // What the change would hide, before it's saved: links and embeds
    // elsewhere of what's in it that would stop showing.
    let space_id = space.as_ref().map(|space| space.id);
    let changed = space.as_ref().is_some_and(|space| space.visibility() != current).then(|| current.clone());
    let hidden = use_resource(use_reactive!(|(changed, space_id)| async move {
        match (changed, space_id) {
            (Some(to), Some(space)) => api::items::hidden_links(board, space, to).await.ok(),
            _ => None,
        }
    }));
    let warning = (*hidden.read()).flatten().filter(|hidden| hidden.any()).map(hidden_text);
    let public_link = space.as_ref().map(|space| Route::PublicWiki { space: space.id }.to_string());

    rsx! {
        fieldset { class: "space-who",
            legend { class: "space-form-label", "Who can see it?" }
            for level in levels(kind, me) {
                {
                    let refused = why_not(ctx, space.as_ref(), kind, me, &level);
                    let on = current.same_level(&level);
                    let picked = level.clone();
                    let start = space.as_ref().and_then(|space| space.members.clone());
                    rsx! {
                        label { key: "{level.slug()}", class: if refused.is_some() && !on { "space-public space-who-off" } else { "space-public" },
                            input {
                                r#type: "radio",
                                name: "space-who",
                                checked: on,
                                disabled: refused.is_some() && !on,
                                onchange: move |_| {
                                    let mut picked = picked.clone();
                                    // Chosen members start as they were, or just you.
                                    if let (Visibility::Members(list), Some(start)) = (&mut picked, start.clone()) {
                                        *list = start;
                                    }
                                    choice.set(picked);
                                },
                            }
                            span { class: "space-who-icon", Icon { paths: level_icon(&level), size: 16 } }
                            span {
                                strong { "{level.label()}" }
                                " "
                                if let Some(refused) = refused.filter(|_| !on) {
                                    "{refused}"
                                } else {
                                    "{meaning(&level, kind)}"
                                }
                            }
                        }
                    }
                }
            }
            if let Visibility::Members(chosen) = current.clone() {
                MemberChecklist {
                    label: "Members who can see it",
                    chosen,
                    on_change: move |list| choice.set(Visibility::Members(list)),
                }
            }
            if current == Visibility::Public {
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
    }
}

/// The board's members to tick, with you ticked and fixed (whoever
/// chooses is always in), less those in `leave_out`. `on_change` hears the
/// ticked list, you not included.
#[component]
pub(super) fn MemberChecklist(
    label: &'static str,
    chosen: Vec<Uuid>,
    #[props(default)] leave_out: Vec<Uuid>,
    on_change: EventHandler<Vec<Uuid>>,
) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let members: Vec<_> =
        ctx.board.read().members.iter().filter(|member| !leave_out.contains(&member.id)).cloned().collect();
    rsx! {
        div { class: "space-members", role: "group", "aria-label": label,
            if members.iter().all(|member| Some(member.id) == me) {
                p { class: "form-hint", "Nobody else is on the board yet." }
            }
            for member in members {
                {
                    let you = Some(member.id) == me;
                    let ticked = you || chosen.contains(&member.id);
                    let id = member.id;
                    let chosen = chosen.clone();
                    rsx! {
                        label { key: "{member.id}", class: "space-member",
                            input {
                                r#type: "checkbox",
                                checked: ticked,
                                disabled: you,
                                onchange: move |event| {
                                    let mut list: Vec<Uuid> = chosen.iter().copied().filter(|it| *it != id && Some(*it) != me).collect();
                                    if event.checked() {
                                        list.push(id);
                                    }
                                    on_change.call(list);
                                },
                            }
                            Avatar { user_id: member.id, url: member.avatar_url.clone(), size: 22 }
                            span { class: "space-member-name", "{member.display_name()}" }
                            if you {
                                span { class: "space-member-you", "you" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Opens `VisibilityDialog` for `space`, starting at `to`.
pub(super) fn open(ctx: BoardCtx, space: Space, to: Visibility) {
    let mut visibility = ctx.visibility;
    let opened = visibility.peek().0 + 1;
    visibility.set((opened, Some((space, to))));
    popover::show(DIALOG);
}

/// Who sees a space, on its own: what its ⋯ menu's Visibility opens. One
/// per board, like the space dialog.
#[component]
pub(super) fn VisibilityDialog() -> Element {
    let ctx = use_board();
    let (opened, picked) = ctx.visibility.read().clone();
    let title = match &picked {
        Some((space, _)) => format!("Who sees {}", space.title),
        None => "Who sees it".to_owned(),
    };
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog", title,
            if let Some((space, to)) = picked {
                {keyed(rsx! { VisibilityForm { key: "{opened}", space, to } })}
            }
        }
    }
}

#[component]
fn VisibilityForm(space: Space, to: Visibility) -> Element {
    let ctx = use_board();
    let choice = use_signal(|| to);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let board = ctx.id();
    let id = space.id;
    let unchanged = choice() == space.visibility();
    let submit = move |event: FormEvent| {
        event.prevent_default();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::spaces::set_space_visibility(board, id, choice()).await {
                Ok(_) => {
                    ctx.fetch_nav().await;
                    popover::hide(DIALOG);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
    };
    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            VisibilityChoice { space: space.clone(), kind: space.kind, choice }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy() || unchanged, "Save" }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": DIALOG,
                    "popovertargetaction": "hide",
                    "Cancel"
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

// ------------------------------------------------------------------ pages

const PAGE_DIALOG: &str = "page-visibility";

/// Whether `page`'s ⋯ menu offers Visibility: there's someone fewer to
/// limit it to (its space, and every page above it, is seen by more than
/// one person), or it has a limit to take away; and you may edit it.
pub(super) fn can_limit(ctx: BoardCtx, page: &PageSummary) -> bool {
    if !ctx.can_in(page.space_id, Permission::Edit) {
        return false;
    }
    if page.limit.is_some() {
        return true;
    }
    let Some(space) = ctx.space(page.space_id) else {
        return false;
    };
    if space.visibility() == Visibility::Private {
        return false;
    }
    let nav = ctx.nav.read();
    let mut at = page.parent_id;
    for _ in 0..64 {
        let Some(parent) = at.and_then(|id| nav.pages.iter().find(|p| p.id == id)) else {
            break;
        };
        if parent.limit == Some(PageLimit::Private) {
            return false;
        }
        at = parent.parent_id;
    }
    true
}

/// Opens `PageVisibilityDialog` for `page`.
pub(super) fn open_page(ctx: BoardCtx, page: PageSummary) {
    let mut dialog = ctx.page_visibility;
    let opened = dialog.peek().0 + 1;
    dialog.set((opened, Some(page)));
    popover::show(PAGE_DIALOG);
}

/// Who sees a page, when it's fewer than see what it's in (`PageLimit`):
/// what a page's ⋯ menu's Visibility, and its badge, open. One per board.
#[component]
pub(super) fn PageVisibilityDialog() -> Element {
    let ctx = use_board();
    let (opened, page) = ctx.page_visibility.read().clone();
    let title = match &page {
        Some(page) => format!("Who sees {}", page.display_title()),
        None => "Who sees it".to_owned(),
    };
    rsx! {
        PopoverDialog { id: PAGE_DIALOG, class: "space-dialog", title,
            if let Some(page) = page {
                {keyed(rsx! { PageVisibilityLoader { key: "{opened}", page } })}
            }
        }
    }
}

#[component]
fn PageVisibilityLoader(page: PageSummary) -> Element {
    let board = use_board().id();
    let id = page.id;
    let found = use_resource(move || async move { api::pages::page_visibility(board, id).await });
    match &*found.read() {
        None => rsx! { p { class: "form-hint", LoadingInline {} } },
        Some(Err(err)) => rsx! { ErrorLine { error: Some(error_text(err)) } },
        Some(Ok(found)) => rsx! { PageVisibilityForm { page: page.clone(), found: found.clone() } },
    }
}

/// What a page's limit is called, in its settings.
fn page_label(level: Option<&Visibility>) -> &'static str {
    match level {
        None => "Same as what it's in",
        Some(Visibility::Private) => PageLimit::Private.label(),
        Some(Visibility::Members(_)) => PageLimit::Members.label(),
        Some(Visibility::Board | Visibility::Public) => "Not public",
    }
}

/// What it means.
fn page_meaning(level: Option<&Visibility>, above: &Visibility) -> String {
    match level {
        None => match above {
            Visibility::Public => "Anyone with the wiki's link can read it, like the rest of the wiki.".into(),
            Visibility::Board => "Everyone on the board sees it, as they see what it's in.".into(),
            Visibility::Members(_) => "Whoever sees what it's in sees it.".into(),
            Visibility::Private => "Only the one person who sees what it's in.".into(),
        },
        Some(Visibility::Private) => "Only you. Nobody else sees it, or the pages inside it.".into(),
        Some(Visibility::Members(_)) => match above {
            Visibility::Members(_) => {
                "Only some of those who see what it's in, whom you choose, with you and whoever added it.".into()
            }
            _ => "Only the people you choose, with you and whoever added it. The pages inside it go with it.".into(),
        },
        Some(Visibility::Board | Visibility::Public) => {
            "The board's members see it, but it's left out of the public wiki, with the pages inside it.".into()
        }
    }
}

/// Why you can't give the page `to`, if you can't (`actions::pages::
/// set_visibility` decides in the end).
fn page_why_not(ctx: BoardCtx, found: &PageVisibility, me: Option<Uuid>, to: Option<&Visibility>) -> Option<&'static str> {
    if found.own.as_ref() == to {
        return None;
    }
    let creator = me.is_some() && found.created_by == me;
    if to == Some(&Visibility::Private) && !creator {
        return Some("Only whoever added the page can make it theirs alone.");
    }
    if creator || found.own == Some(Visibility::Private) || ctx.can(Permission::Spaces) {
        return None;
    }
    let publishing = matches!((&found.own, to), (Some(Visibility::Board), None) | (None, Some(Visibility::Board)));
    if publishing && ctx.can(Permission::Publish) {
        return None;
    }
    Some("Changing who sees a page takes the Manage spaces permission, unless you added it.")
}

#[component]
fn PageVisibilityForm(page: PageSummary, found: PageVisibility) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let board = ctx.id();
    let id = page.id;
    let mut choice = use_signal(|| found.own.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let current = choice();
    let unchanged = current == found.own;
    let mut levels: Vec<Option<Visibility>> = found.choices().into_iter().map(Some).collect();
    levels.push(None);
    // People to choose from: those who see what it's in.
    let leave_out: Vec<Uuid> = match &found.above {
        Visibility::Members(above) => {
            ctx.board.read().members.iter().map(|member| member.id).filter(|member| !above.contains(member)).collect()
        }
        _ => Vec::new(),
    };
    let submit = move |event: FormEvent| {
        event.prevent_default();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::pages::set_page_visibility(board, id, choice()).await {
                Ok(_) => {
                    ctx.fetch_nav().await;
                    popover::hide(PAGE_DIALOG);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
    };
    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            fieldset { class: "space-who",
                legend { class: "space-form-label", "Who can see this page?" }
                if found.choices().is_empty() {
                    p { class: "form-hint", "Only one person sees what it's in, so there's nobody fewer to limit it to." }
                }
                for level in levels {
                    {
                        let refused = page_why_not(ctx, &found, me, level.as_ref());
                        let on = match (&current, &level) {
                            (Some(current), Some(level)) => current.same_level(level),
                            (None, None) => true,
                            _ => false,
                        };
                        let picked = level.clone();
                        let start = match &found.own {
                            Some(Visibility::Members(list)) => list.clone(),
                            _ => me.into_iter().collect(),
                        };
                        let key = level.as_ref().map_or("none", Visibility::slug);
                        let icon = level.as_ref().map_or(icon::FOLDER, level_icon);
                        rsx! {
                            label { key: "{key}", class: if refused.is_some() && !on { "space-public space-who-off" } else { "space-public" },
                                input {
                                    r#type: "radio",
                                    name: "page-who",
                                    checked: on,
                                    disabled: refused.is_some() && !on,
                                    onchange: move |_| {
                                        let mut picked = picked.clone();
                                        if let Some(Visibility::Members(list)) = &mut picked {
                                            *list = start.clone();
                                        }
                                        choice.set(picked);
                                    },
                                }
                                span { class: "space-who-icon", Icon { paths: icon, size: 16 } }
                                span {
                                    strong { "{page_label(level.as_ref())}" }
                                    " "
                                    if let Some(refused) = refused.filter(|_| !on) {
                                        "{refused}"
                                    } else {
                                        "{page_meaning(level.as_ref(), &found.above)}"
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(Visibility::Members(chosen)) = current.clone() {
                    MemberChecklist {
                        label: "People who can see it",
                        chosen,
                        leave_out,
                        on_change: move |list| choice.set(Some(Visibility::Members(list))),
                    }
                }
            }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy() || unchanged, "Save" }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": PAGE_DIALOG,
                    "popovertargetaction": "hide",
                    "Cancel"
                }
            }
        }
    }
}
