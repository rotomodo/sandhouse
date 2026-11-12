//! `/messages/new/<handle>`: a first message to someone, where their
//! profile's Message button goes. If the two already have a conversation,
//! it goes there instead. Text only: files and the rest come once there's a
//! chat (`thread.rs`), and, with someone who isn't your friend, once they
//! accept.

use dioxus::prelude::*;

use super::{thread::ThreadHead, use_inbox};
use models::{
    channel::ChannelMessage,
    friend::Friendship,
    matching::MatchProfile,
    user::PublicUser,
};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        Avatar, ErrorLine, Loading, Redirect, capitalized,
        icon::{self, Icon},
        use_mutation,
    },
    error_text, keyed,
};

#[component]
pub fn NewMessage(handle: String, about: String) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|handle| async move {
        let Some(profile) = api::profiles::profile(handle).await.map_err(|err| error_text(&err))? else {
            return Ok(None);
        };
        let user = profile.user;
        let existing = api::conversations::conversation_with(user.id).await.map_err(|err| error_text(&err))?;
        let friendship = api::friends::friendship(user.id).await.map_err(|err| error_text(&err))?;
        Ok::<_, String>(Some((user, existing, friendship.unwrap_or_default())))
    }))?
    else {
        return rsx! { Loading {} };
    };
    let inbox = use_inbox();

    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { div { class: "dm-placeholder", p { "Couldn't load this person: {err}" } } },
        Some(Ok(None)) => rsx! { div { class: "dm-placeholder", p { "Nobody here goes by that name." } } },
        Some(Ok(Some((user, _, _)))) if user.id == inbox.me => rsx! {
            div { class: "dm-placeholder", p { "That's you." } }
        },
        // Already talking: their conversation instead.
        Some(Ok(Some((_, Some(existing), _)))) => rsx! {
            Redirect { to: Route::Thread { id: *existing },
                p { class: "feed-note", "Opening your conversation…" }
            }
        },
        Some(Ok(Some((user, None, friendship)))) => keyed(rsx! {
            FirstMessage { key: "{user.id}", to: user.clone(), friendship: *friendship, partner: about == "partner" }
        }),
    }
}

#[component]
fn FirstMessage(to: PublicUser, friendship: Friendship, partner: bool) -> Element {
    let inbox = use_inbox();
    let mut draft = use_signal(String::new);
    // "Ask to team up": a first draft from your Find people profile, to
    // edit.
    let their_name = to.display_name().to_owned();
    use_future(move || {
        let their_name = their_name.clone();
        async move {
            if !partner {
                return;
            }
            if let Ok(Some(mine)) = api::matching::my_match_card().await
                && draft.peek().is_empty()
            {
                draft.set(partner_request(&their_name, &mine.card));
            }
        }
    });
    let sending = use_mutation();
    let name = to.display_name().to_owned();
    let friends = friendship == Friendship::Friends;
    let to_id = to.id;

    let send = move || {
        let body = draft.read().trim().to_owned();
        if body.is_empty() || sending.busy() {
            return;
        }
        if let Err(err) = ChannelMessage::validate(&body, 0) {
            sending.fail(capitalized(&err));
            return;
        }
        sending.run(api::conversations::start_conversation(to_id, body), move |id| {
            inbox.refresh();
            navigator().replace(Route::Thread { id });
        });
    };

    // Before the wasm loads, a submit would reload the page.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    let empty = draft.read().trim().is_empty();

    rsx! {
        document::Title { "Message {name} · SandHouse" }
        ThreadHead { with: to.clone(), friends, back: Route::Inbox {} }
        div { class: "ch",
            div { class: "ch-messages",
                div { class: "ch-list",
                    div { class: "ch-start",
                        span { class: "ch-start-icon", Avatar { user_id: to.id, url: to.avatar_url.clone(), size: 56 } }
                        h2 { "{name}" }
                        if friends {
                            p { "Start a conversation with {name}." }
                        } else {
                            p { "You and {name} aren't friends, so this goes to their message requests." }
                            p { "You can send one message until they accept it, so make it count: say who you are and why you're writing." }
                        }
                    }
                }
            }
            form {
                class: "ch-composer",
                onsubmit: move |evt: FormEvent| {
                    evt.prevent_default();
                    send();
                },
                ErrorLine { error: sending.error(), class: "form-error ch-error" }
                div { class: "ch-box",
                    textarea {
                        class: "ch-input",
                        rows: "1",
                        placeholder: "Message {name}",
                        maxlength: "{ChannelMessage::MAX_BODY}",
                        "aria-label": "Message {name}",
                        disabled: sending.busy(),
                        value: "{draft}",
                        oninput: move |evt| draft.set(evt.value()),
                        onkeydown: move |evt: KeyboardEvent| {
                            if evt.key() == Key::Named(NamedKey::Enter) && !evt.modifiers().contains(Modifiers::SHIFT) && !evt.is_composing() {
                                evt.prevent_default();
                                send();
                            }
                        },
                    }
                    button {
                        class: "ch-send",
                        r#type: "submit",
                        title: "Send",
                        "aria-label": "Send",
                        disabled: sending.busy() || empty || !hydrated(),
                        Icon { paths: icon::SEND, size: 18 }
                    }
                }
            }
        }
    }
}

/// The first message "Ask to team up" starts with: what you want to work
/// on and what you're good at, from your Find people profile.
fn partner_request(name: &str, card: &MatchProfile) -> String {
    let mut lines = vec![format!("Hi {name}! I found you on SandHouse and wanted to reach out.")];
    if !card.works_on.is_empty() {
        lines.push(format!("I want to work on {}", sentence(&card.works_on)));
    }
    if !card.good_at.is_empty() {
        lines.push(format!("I'm good at {}", sentence(&card.good_at)));
    }
    lines.push("Want to talk about teaming up?".to_owned());
    lines.join(" ")
}

/// An answer as the rest of a sentence: lowercase start (unless it's an
/// acronym, like "AI"), ending in a full stop.
fn sentence(answer: &str) -> String {
    let answer = answer.trim();
    let first = answer.split_whitespace().next().unwrap_or_default();
    let acronym = first.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !first.chars().any(char::is_lowercase);
    let mut text = if acronym {
        answer.to_owned()
    } else {
        let mut chars = answer.chars();
        chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
    };
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_says_what_you_want_to_work_on_and_are_good_at() {
        let card = MatchProfile {
            works_on: "A budgeting app for students".into(),
            good_at: "AI and back-end code.".into(),
            ..Default::default()
        };
        assert_eq!(
            partner_request("leo", &card),
            "Hi leo! I found you on SandHouse and wanted to reach out. I want to work on a budgeting app for students. \
             I'm good at AI and back-end code. Want to talk about teaming up?"
        );
        assert_eq!(
            partner_request("leo", &MatchProfile::default()),
            "Hi leo! I found you on SandHouse and wanted to reach out. Want to talk about teaming up?"
        );
    }
}
