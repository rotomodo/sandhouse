//! The Invite dialog, from the members card (`members.rs`): every way to
//! get someone onto the board in one place. Friends already on SandHouse
//! get the app's invite (their inbox); anyone else a link, copied (a new
//! one each time) or emailed (one that works once), both working for
//! `INVITE_EXPIRY_DAYS` (`models::invite`); and a public board can be
//! posted on Discover for people to find.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route,
    components::{
        Avatar, DialogSlot, ErrorLine, LoadingInline, PopoverDialog,
        icon::{self, Icon},
        share::{copy_link_shown, copy_text},
        use_dialog_slot, use_mutation,
    },
    error_text, sleep,
};
use models::{
    board::{Board, Permission, Visibility},
    inbox::Invited,
    invite::INVITE_EXPIRY_DAYS,
    user::PublicUser,
};

const DIALOG: &str = "board-invite";

/// How long "Copied" shows, in milliseconds.
const COPIED_MS: u32 = 2_000;

/// The dialog's slot, for the Invite button to open (afresh each time).
pub(super) fn use_invite_dialog() -> DialogSlot<()> {
    use_dialog_slot(DIALOG)
}

#[component]
pub(super) fn InviteDialog(slot: DialogSlot<()>, board: Board) -> Element {
    rsx! {
        PopoverDialog { id: DIALOG, class: "invite-dialog", title: "Invite to {board.name}",
            {slot.render(|()| rsx! { InviteForm { board: board.clone() } })}
        }
    }
}

#[component]
fn InviteForm(board: Board) -> Element {
    let id = board.id;
    let posting = board.can(Permission::Post);
    rsx! {
        div { class: "invite-sections",
            Friends { board: id, members: board.members.iter().map(|member| member.id).collect::<Vec<_>>() }
            LinkSection { board: id }
            EmailSection { board: id }
            if posting {
                section { class: "invite-section",
                    h3 { "Discover" }
                    if board.visibility == Visibility::Public {
                        p { class: "settings-hint", "Post about the board so people can find it and ask to join." }
                        Link { class: "button button-ghost button-small invite-discover", to: Route::NewPost { board: id.to_string() },
                            Icon { paths: icon::POSTS, size: 14 }
                            "Post on Discover"
                        }
                    } else {
                        p { class: "settings-hint",
                            "Only public boards can be posted. "
                            if board.can(Permission::Settings) {
                                Link { to: Route::BoardSettingsPage { id, tab: "access".into() }, "Change who can see it" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Your friends, to search, each with Invite.
#[component]
fn Friends(board: Uuid, members: Vec<Uuid>) -> Element {
    let friends = use_resource(|| async { api::friends::friends().await.map(|lists| lists.friends) });
    let mut search = use_signal(String::new);

    let body = match &*friends.read() {
        None => rsx! { p { class: "settings-hint", LoadingInline {} } },
        Some(Err(err)) => {
            rsx! { ErrorLine { error: Some(format!("Couldn't load your friends: {}", error_text(err))) } }
        }
        Some(Ok(list)) if list.is_empty() => rsx! { p { class: "settings-hint", "No friends on SandHouse yet." } },
        Some(Ok(list)) => {
            let typed = search().trim().to_lowercase();
            let shown: Vec<PublicUser> = list
                .iter()
                .map(|friend| friend.user.clone())
                .filter(|user| typed.is_empty() || user.display_name().to_lowercase().contains(&typed))
                .collect();
            rsx! {
                if list.len() > 5 {
                    input {
                        class: "input invite-search",
                        r#type: "search",
                        placeholder: "Search friends",
                        "aria-label": "Search friends",
                        value: "{search}",
                        oninput: move |event| search.set(event.value()),
                    }
                }
                ul { class: "invite-friends",
                    for user in shown {
                        FriendRow { key: "{user.id}", board, on_board: members.contains(&user.id), user }
                    }
                }
            }
        }
    };
    rsx! {
        section { class: "invite-section",
            h3 { "Friends" }
            {body}
        }
    }
}

#[component]
fn FriendRow(board: Uuid, user: PublicUser, on_board: bool) -> Element {
    let inviting = use_mutation();
    let mut invited = use_signal(|| on_board.then_some(Invited::AlreadyMember));
    let member = user.id;
    let name = user.display_name().to_owned();

    rsx! {
        li { class: "invite-friend",
            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 28 }
            span { class: "board-person-name", "{name}" }
            match invited() {
                Some(done) => rsx! { span { class: "invite-done", "{invited_label(done)}" } },
                None => rsx! {
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        disabled: inviting.busy(),
                        "aria-label": "Invite {name}",
                        onclick: move |_| inviting.run(api::boards::invite_to_board(board, member), move |done| invited.set(Some(done))),
                        "Invite"
                    }
                },
            }
        }
        ErrorLine { error: inviting.error() }
    }
}

/// What a friend's row says once they're invited, or on the board.
fn invited_label(done: Invited) -> &'static str {
    match done {
        Invited::Sent | Invited::AlreadyInvited => "Invited",
        // They'd asked to join, so the invite let them in.
        Invited::Joined | Invited::AlreadyMember => "On the board",
    }
}

/// A new link each time, copied and shown. Copying after the server
/// answers can be refused (Safari wants it straight from a click), so the
/// link shown has a Copy of its own.
#[component]
fn LinkSection(board: Uuid) -> Element {
    let making = use_mutation();
    let mut made = use_signal(|| None::<String>);
    let mut copied = use_signal(|| false);

    let flash = move || async move {
        copied.set(true);
        sleep(COPIED_MS).await;
        copied.set(false);
    };
    let make = move |_| {
        copied.set(false);
        making.run(api::invites::create_invite_link(board), move |link| {
            spawn(async move {
                let shown = copy_link_shown(&Route::InvitePage { code: link.code }).await;
                made.set(Some(shown.link));
                if shown.copied {
                    flash().await;
                }
            });
        });
    };
    let copy_again = move |_| {
        let Some(link) = made() else {
            return;
        };
        spawn(async move {
            if copy_text(&link).await {
                flash().await;
            }
        });
    };

    rsx! {
        section { class: "invite-section",
            h3 { "Invite link" }
            p { class: "settings-hint", "Anyone with the link can join for {INVITE_EXPIRY_DAYS} days." }
            if let Some(link) = made() {
                div { class: "invite-row",
                    input { class: "input invite-link", readonly: true, value: "{link}", "aria-label": "Invite link" }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: copy_again,
                        Icon { paths: if copied() { icon::CHECK } else { icon::COPY }, size: 14 }
                        if copied() { "Copied" } else { "Copy" }
                    }
                }
            }
            if made().is_none() || !copied() {
                button {
                    class: if made().is_some() { "button button-ghost button-small invite-new-link" } else { "button button-primary button-small invite-new-link" },
                    r#type: "button",
                    disabled: making.busy(),
                    onclick: make,
                    Icon { paths: icon::LINK, size: 14 }
                    if made().is_some() { "New link" } else { "Copy invite link" }
                }
            }
            if copied() {
                span { class: "visually-hidden", role: "status", "Link copied" }
            }
            ErrorLine { error: making.error() }
        }
    }
}

/// An email with a link that works once.
#[component]
fn EmailSection(board: Uuid) -> Element {
    let sending = use_mutation();
    let mut email = use_signal(String::new);
    let mut sent = use_signal(|| None::<String>);

    let send = move |event: FormEvent| {
        event.prevent_default();
        let to = email.peek().trim().to_owned();
        if to.is_empty() {
            return;
        }
        sent.set(None);
        let shown = to.clone();
        sending.run(api::invites::invite_by_email(board, to), move |()| {
            sent.set(Some(shown));
            email.set(String::new());
        });
    };

    rsx! {
        section { class: "invite-section",
            h3 { "Email" }
            form { class: "invite-row", onsubmit: send,
                input {
                    class: "input",
                    r#type: "email",
                    placeholder: "name@example.com",
                    "aria-label": "Email address",
                    autocomplete: "off",
                    value: "{email}",
                    oninput: move |event| email.set(event.value()),
                }
                button {
                    class: "button button-primary button-small",
                    r#type: "submit",
                    disabled: sending.busy() || email().trim().is_empty(),
                    Icon { paths: icon::SEND, size: 14 }
                    if sending.busy() { "Sending…" } else { "Send" }
                }
            }
            if let Some(to) = sent() {
                p { class: "form-saved", role: "status", "Invite sent to {to}." }
            }
            ErrorLine { error: sending.error() }
        }
    }
}
