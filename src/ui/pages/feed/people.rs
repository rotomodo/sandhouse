//! Discover's People view (`?view=people`): people nearest you, as cards,
//! each with a ⋯ menu to message them, ask them to be friends, or invite
//! them onto a board of yours (`api::people::discover_people`).

use dioxus::prelude::*;

use super::FeedQuery;
use crate::{
    api,
    models::{
        friend::Friendship,
        inbox::Invited,
        matching::fit::Reason,
        person::{People, Person},
    },
    ui::{
        Route,
        components::{
            Avatar, BoardTile, Dropdown, DropdownAction, DropdownLabel, DropdownLink, DropdownSeparator, LoadError, Loading,
            icon::{self, Icon},
        },
        error_text,
        shell::use_my_boards,
    },
};

#[component]
pub(super) fn PeopleList(query: FeedQuery) -> Element {
    let loaded = {
        let query = query.clone();
        use_server_future(move || {
            let query = query.clone();
            async move {
                let text = Some(query.text.trim().to_owned()).filter(|text| !text.is_empty());
                api::people::discover_people(query.kind, text).await.map_err(|err| error_text(&err))
            }
        })?
    };
    let signed_in = use_my_boards().boards.read().is_some();

    let People { people, ranked } = match &*loaded.read() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load people", err } },
        Some(Ok(people)) => people.clone(),
    };
    if people.is_empty() {
        return rsx! {
            div { class: "feed-empty",
                p { if query.is_filtered() { "No one matches that yet." } else { "No one here yet." } }
                if query.is_filtered() {
                    Link { to: Route::Feed { query: FeedQuery { view: query.view, ..Default::default() } }, "Clear search and filters" }
                }
            }
        };
    }

    rsx! {
        // Signed in with nothing to rank by: say how to get people like you
        // first.
        if signed_in && !ranked && !query.is_filtered() {
            p { class: "people-note",
                "The newest people first. "
                Link { to: Route::Account { notice: String::new() }, "Add a bio" }
                " or post what you're after to see people like you first."
            }
        }
        ul { class: "people-grid",
            for person in people {
                PersonCard { key: "{person.user.id}", person, signed_in }
            }
        }
    }
}

/// Someone to meet: who they are and what they're into, opening their
/// profile, with the ⋯ menu. On the Matches view, with why they're there
/// (`reasons`, what doesn't line up marked apart) and Ask to partner.
#[component]
pub(super) fn PersonCard(
    person: Person,
    signed_in: bool,
    #[props(default)] reasons: Vec<Reason>,
    #[props(default)] verified: bool,
    #[props(default)] partner: bool,
) -> Element {
    let user = person.user.clone();
    let name = user.display_name().to_owned();
    let mut friendship = use_signal(|| person.friendship);
    let mut status = use_signal(|| None::<String>);
    let my_boards = use_my_boards();
    // Boards you can invite people onto: yours, and those you're an admin of.
    let owned: Vec<(uuid::Uuid, String)> = my_boards
        .boards
        .read()
        .as_ref()
        .map(|mine| {
            mine.boards
                .iter()
                .filter(|board| board.manages)
                .map(|board| (board.id, board.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let id = user.id;
    let tags: Vec<String> =
        person.kinds.iter().map(|kind| kind.label().to_owned()).chain(person.tags.iter().cloned()).take(5).collect();

    let befriend = move |_| {
        spawn(async move {
            let result = match friendship() {
                Friendship::None => api::friends::add_friend(id).await,
                Friendship::Incoming => api::friends::accept_friend(id).await,
                Friendship::Requested => api::friends::remove_friend(id).await,
                Friendship::Friends => return,
            };
            match result {
                Ok(now) => {
                    status.set(Some(
                        match now {
                            Friendship::Requested => "Friend request sent",
                            Friendship::Friends => "You're friends now",
                            Friendship::None => "Friend request taken back",
                            Friendship::Incoming => "They've asked you",
                        }
                        .to_owned(),
                    ));
                    friendship.set(now);
                }
                Err(err) => status.set(Some(error_text(&err))),
            }
        });
    };
    let friend_label = match friendship() {
        Friendship::None => Some("Add friend"),
        Friendship::Incoming => Some("Accept friend request"),
        Friendship::Requested => Some("Cancel friend request"),
        Friendship::Friends => None,
    };

    rsx! {
        li { class: "person-card",
            Link { class: "person-who", to: Route::Profile { handle: user.handle() },
                Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 48 }
                span { class: "person-names",
                    span { class: "person-name", "{name}" }
                    span { class: "person-meta",
                        if friendship() == Friendship::Friends {
                            "Friends · "
                        }
                        match person.open_posts {
                            0 => "No open posts".to_owned(),
                            1 => "1 open post".to_owned(),
                            n => format!("{n} open posts"),
                        }
                    }
                }
            }
            Dropdown {
                id: format!("person-{id}"),
                class: "person-more",
                label: format!("Message, add or invite {name}"),
                align_end: true,
                trigger: rsx! { Icon { paths: icon::DOTS, size: 18 } },
                if signed_in {
                    DropdownLink { to: Route::NewMessage { handle: user.handle(), about: String::new() },
                        Icon { paths: icon::CHAT, size: 16 }
                        span { class: "dropdown-item-text", "Message" }
                    }
                    if let Some(label) = friend_label {
                        DropdownAction { onclick: befriend,
                            Icon { paths: icon::PERSON, size: 16 }
                            span { class: "dropdown-item-text", "{label}" }
                        }
                    }
                    DropdownSeparator {}
                    DropdownLabel { "Invite to a board" }
                    if owned.is_empty() {
                        DropdownLink { to: Route::NewBoard {},
                            Icon { paths: icon::PLUS, size: 16 }
                            span { class: "dropdown-item-text", "Start a board first" }
                        }
                    }
                    for (board, board_name) in owned {
                        DropdownAction { key: "{board}",
                            onclick: {
                                let board_name = board_name.clone();
                                let name = name.clone();
                                move |_| {
                                    let (board_name, name) = (board_name.clone(), name.clone());
                                    spawn(async move {
                                        let said = match api::boards::invite_to_board(board, id).await {
                                            Ok(Invited::Sent) => format!("Invited to {board_name}"),
                                            Ok(Invited::AlreadyInvited) => format!("Already invited to {board_name}"),
                                            Ok(Invited::Joined) => format!("{name} is on {board_name} now"),
                                            Ok(Invited::AlreadyMember) => format!("Already on {board_name}"),
                                            Err(err) => error_text(&err),
                                        };
                                        status.set(Some(said));
                                    });
                                }
                            },
                            BoardTile { id: board, name: board_name.clone(), size: 20 }
                            span { class: "dropdown-item-text", "{board_name}" }
                        }
                    }
                } else {
                    DropdownLink { to: Route::sign_in(),
                        Icon { paths: icon::PERSON, size: 16 }
                        span { class: "dropdown-item-text", "Sign in to connect" }
                    }
                }
            }
            if verified {
                p { class: "person-verified", "✓ Verified student" }
            }
            if !reasons.is_empty() {
                ul { class: "person-reasons",
                    for reason in reasons {
                        li { key: "{reason.text}", class: if reason.fits { "person-reason-fits" } else { "person-reason-off" }, "{reason.text}" }
                    }
                }
            }
            if let Some(bio) = &person.bio {
                p { class: "person-bio", "{bio}" }
            }
            if !tags.is_empty() {
                ul { class: "person-tags",
                    for tag in tags {
                        li { key: "{tag}", "{tag}" }
                    }
                }
            }
            if partner && signed_in {
                div { class: "person-partner",
                    Link {
                        class: "button button-primary button-small",
                        to: Route::NewMessage { handle: user.handle(), about: "partner".to_owned() },
                        "Ask to partner"
                    }
                    span { class: "person-partner-hint", "Starts a message with what you bring and need. You can edit it first." }
                }
            }
            if let Some(said) = status() {
                p { class: "person-status", role: "status", "{said}" }
            }
        }
    }
}
