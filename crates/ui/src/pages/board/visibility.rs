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
        Avatar, ErrorLine, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    error_text, keyed,
    shell::use_me,
};
use models::{
    board::Permission,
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
