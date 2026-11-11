//! Discover's Find people view (`?view=people`): everyone who's here to
//! find people to build with and has put anything on their profile (it
//! needn't be finished), nearest you first (`api::people::find_people`). Each card has a ⋯ menu
//! to message them, ask them to be friends, or invite them onto a board of
//! yours, and Ask to team up.

use dioxus::prelude::*;

use super::FeedQuery;
use models::{
    friend::Friendship,
    inbox::Invited,
    matching::{FindPeople, Listed, You},
};
use crate::{
    Route,
    components::{
        Avatar, BoardTile, Dropdown, DropdownAction, DropdownLabel, DropdownLink, DropdownSeparator, LoadError, Loading, LoadingBoundary,
        icon::{self, Icon},
    },
    error_text,
    shell::use_my_boards,
};

/// Who's found. Only the list waits for them: the bar and heading above
/// are up already.
#[component]
pub(super) fn PeopleList(query: FeedQuery) -> Element {
    rsx! { LoadingBoundary { FoundPeople { query } } }
}

#[component]
fn FoundPeople(query: FeedQuery) -> Element {
    let loaded = {
        let query = query.clone();
        use_server_future(move || {
            let query = query.clone();
            async move {
                let text = Some(query.text.trim().to_owned()).filter(|text| !text.is_empty());
                api::people::find_people(query.kind, text).await.map_err(|err| error_text(&err))
            }
        })?
    };
    let signed_in = use_my_boards().boards.read().is_some();

    let FindPeople { people, ranked, filtered, you } = match &*loaded.read() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load people", err } },
        Some(Ok(found)) => found.clone(),
    };

    rsx! {
        YouNote { you }
        if filtered {
            p { class: "people-note",
                "Your filters are on. "
                Link { to: Route::MatchSettings {}, "Change them" }
            }
        }
        if people.is_empty() {
            div { class: "feed-empty",
                p {
                    if query.is_filtered() || filtered {
                        "No one matches that yet."
                    } else {
                        "No one has set up a profile yet."
                    }
                }
                if query.is_filtered() {
                    Link { to: Route::Feed { query: FeedQuery { view: query.view, ..Default::default() } }, "Clear search and filters" }
                }
            }
        } else {
            // Listed, with nothing to rank by yet: say how to get people
            // like you first.
            if you == You::Listed && !ranked && !query.is_filtered() {
                p { class: "people-note", "The newest people first, until your profile has been read." }
            }
            ul { class: "people-grid",
                for listed in people {
                    PersonCard { key: "{listed.person.user.id}", listed, signed_in }
                }
            }
        }
    }
}

/// Above the list: whether you're in it, and the way in when you aren't.
#[component]
fn YouNote(you: You) -> Element {
    let welcome = Route::Welcome { notice: String::new() };
    match you {
        You::Listed => rsx! {},
        You::SignedOut => rsx! {
            section { class: "people-you card",
                p { "Looking for people to build with? Say what you want to work on and what you're good at, and they'll find you here too." }
                div { class: "people-you-actions",
                    Link { class: "button button-primary", to: Route::sign_up(), "Join free" }
                    Link { class: "button button-ghost", to: Route::sign_in(), "Sign in" }
                }
            }
        },
        You::NotListed => rsx! {
            section { class: "people-you card",
                p { "You're not listed here. Say what you want to work on and what you're good at, and the people who fit will find you too. It takes a minute." }
                div { class: "people-you-actions",
                    Link { class: "button button-primary", to: welcome, "Set up your profile" }
                }
            }
        },
        You::Hidden => rsx! {
            p { class: "people-note",
                "You're hidden from Find people. "
                Link { to: Route::MatchSettings {}, "Show me again" }
            }
        },
    }
}

/// Someone to meet: who they are, what they want to work on and what
/// they're good at (whichever they've said), opening their profile, with
/// the ⋯ menu and Ask to team up.
#[component]
fn PersonCard(listed: Listed, signed_in: bool) -> Element {
    let Listed { person, card, verified_student } = listed;
    let who = card.who_line();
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
            if verified_student {
                p { class: "person-verified", "✓ Verified student" }
            }
            if !who.is_empty() {
                p { class: "person-who-line", "{who}" }
            }
            if !card.works_on.is_empty() || !card.good_at.is_empty() {
                dl { class: "person-answers",
                    if !card.works_on.is_empty() {
                        dt { "Wants to work on" }
                        dd { "{card.works_on}" }
                    }
                    if !card.good_at.is_empty() {
                        dt { "Good at" }
                        dd { "{card.good_at}" }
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
            if signed_in {
                div { class: "person-partner",
                    Link {
                        class: "button button-primary button-small",
                        to: Route::NewMessage { handle: user.handle(), about: "partner".to_owned() },
                        "Ask to team up"
                    }
                    span { class: "person-partner-hint", "Starts a message with what you want to work on." }
                }
            }
            if let Some(said) = status() {
                p { class: "person-status", role: "status", "{said}" }
            }
        }
    }
}
