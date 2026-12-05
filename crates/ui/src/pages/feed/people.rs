//! Discover's Find people view (`?view=people`): everyone who's here to
//! find people to build with and has put anything on their profile (it
//! needn't be finished), nearest you first (`api::people::find_people`). Each card has a ⋯ menu
//! to message them, ask them to be friends, or invite them onto a board of
//! yours, and Ask to team up.

use dioxus::prelude::*;

use super::{FeedQuery, discover_key};
use crate::{
    Route,
    cache::{use_cached, use_refreshed},
    components::{
        Avatar, Dropdown, DropdownAction, DropdownLabel, DropdownLink, DropdownSeparator, FriendAction, InviteItems,
        LoadError, Loading, LoadingBoundary,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
    shell::use_my_boards,
};
use models::{
    friend::Friendship,
    matching::{FindPeople, Listed, You},
};

/// Who's found. Only the list waits for them: the bar and heading above
/// are up already.
#[component]
pub(super) fn PeopleList(query: FeedQuery) -> Element {
    rsx! { LoadingBoundary { FoundPeople { query } } }
}

/// Seen before, they show at once, from the cache, while they're fetched
/// again.
#[component]
fn FoundPeople(query: FeedQuery) -> Element {
    let loaded = use_cached(query.clone(), discover_key, |_| true, fetch_people)?;
    let shown = use_refreshed(&loaded, query.clone(), |_| false, fetch_people);
    let signed_in = use_my_boards().boards.read().is_some();

    let FindPeople { people, ranked, filtered, you } = match shown.result {
        Some(Ok(found)) => found,
        Some(Err(err)) => return rsx! { LoadError { what: "load people", err } },
        None => return rsx! { Loading {} },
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
            section { class: "people-you",
                p { "Join to show up here." }
                div { class: "people-you-actions",
                    Link { class: "button button-primary button-small", to: Route::sign_up(), "Join free" }
                    Link { class: "button button-ghost button-small", to: Route::sign_in(), "Sign in" }
                }
            }
        },
        You::NotListed => rsx! {
            section { class: "people-you",
                p { "You're not listed here yet." }
                div { class: "people-you-actions",
                    Link { class: "button button-primary button-small", to: welcome, "Set up your profile" }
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
    let id = user.id;
    let tags: Vec<String> =
        person.kinds.iter().map(|kind| kind.label().to_owned()).chain(person.tags.iter().cloned()).take(5).collect();

    // What a click on the menu's friend item does, and what it says.
    let step = FriendAction::next(friendship());
    let befriending = use_mutation();
    let befriend = move |_| {
        let Some((action, _)) = step else {
            return;
        };
        let on_ok = move |now| {
            let said = match now {
                Friendship::Requested => "Friend request sent",
                Friendship::Friends => "You're friends now",
                Friendship::None => "Friend request taken back",
                Friendship::Incoming => "They've asked you",
            };
            status.set(Some(said.to_owned()));
            friendship.set(now);
        };
        let on_err = move |err: HttpError| {
            status.set(Some(error_text(&err)));
            None
        };
        befriending.run_with(action.send(id), on_ok, on_err);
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
                    DropdownLink {
                        to: Route::NewMessage { handle: user.handle(), about: String::new() },
                        icon: icon::CHAT,
                        label: "Message",
                    }
                    if let Some((_, label)) = step {
                        DropdownAction { icon: icon::PERSON, label, onclick: befriend }
                    }
                    DropdownSeparator {}
                    DropdownLabel { "Invite to a board" }
                    InviteItems { user_id: id, name: name.clone(), said: status }
                } else {
                    DropdownLink { to: Route::sign_in(), icon: icon::PERSON, label: "Sign in to connect" }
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
            if let Some(said) = status() {
                p { class: "person-status", role: "status", "{said}" }
            }
            // Last, so it sits at the same height on every card in a row.
            if signed_in {
                div { class: "person-partner",
                    Link {
                        class: "button button-primary button-small",
                        to: Route::NewMessage { handle: user.handle(), about: "partner".to_owned() },
                        "Ask to team up"
                    }
                }
            }
        }
    }
}

async fn fetch_people(query: FeedQuery) -> Result<FindPeople, String> {
    api::people::find_people(query.kind, query.search()).await.map_err(|err| error_text(&err))
}
