//! `/messages/new/<handle>`: a first message to someone, where their
//! profile's Message button goes. If the two already have a conversation,
//! it goes there instead.

use dioxus::prelude::*;

use super::{
    thread::{Composer, ThreadHead},
    use_inbox,
};
use crate::{
    api,
    models::{
        conversation::Message,
        friend::Friendship,
        matching::{Hours, MatchProfile},
        user::PublicUser,
    },
    ui::{
        Route,
        components::{ErrorLine, Loading, Redirect, use_mutation},
        error_text, keyed,
    },
};

#[component]
pub fn NewMessage(handle: String, about: String) -> Element {
    let loaded = use_server_future(use_reactive!(|handle| async move {
        let Some(profile) = api::profiles::profile(handle).await.map_err(|err| error_text(&err))? else {
            return Ok(None);
        };
        let user = profile.user;
        let existing = api::conversations::conversation_with(user.id).await.map_err(|err| error_text(&err))?;
        let friendship = api::friends::friendship(user.id).await.map_err(|err| error_text(&err))?;
        Ok::<_, String>(Some((user, existing, friendship.unwrap_or_default())))
    }))?;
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
    // "Ask to partner": a first draft from your match card, to edit.
    let their_name = to.display_name().to_owned();
    use_future(move || {
        let their_name = their_name.clone();
        async move {
            if !partner {
                return;
            }
            if let Ok(Some((card, _))) = api::matching::my_match_card().await
                && draft.peek().is_empty()
            {
                draft.set(partner_request(&their_name, &card));
            }
        }
    });
    let sending = use_mutation();
    let name = to.display_name().to_owned();
    let friends = friendship == Friendship::Friends;
    let to_id = to.id;

    let send = move |_| {
        let body = draft.read().trim().to_owned();
        if body.is_empty() || sending.busy() {
            return;
        }
        if let Err(err) = Message::validate_body(&body) {
            sending.fail(err);
            return;
        }
        sending.run(api::conversations::start_conversation(to_id, body), move |id| {
            inbox.refresh();
            navigator().replace(Route::Thread { id });
        });
    };

    rsx! {
        document::Title { "Message {name} · SandHouse" }
        ThreadHead { with: to.clone(), friends, back: Route::Inbox {} }
        div { class: "dm-messages",
            div { class: "dm-thread-empty",
                if friends {
                    p { "Start a conversation with {name}." }
                } else {
                    p { "You and {name} aren't friends, so this goes to their message requests." }
                    p { "You can send one message until they accept it, so make it count: say who you are and why you're writing." }
                }
            }
        }
        ErrorLine { error: sending.error(), class: "form-error dm-error" }
        Composer {
            draft,
            disabled: false,
            sending: sending.busy(),
            placeholder: format!("Message {name}"),
            onsend: send,
        }
    }
}

/// The partner request "Ask to partner" starts with: what you bring and
/// need, your time and what you want it to become, from your match card.
fn partner_request(name: &str, card: &MatchProfile) -> String {
    let list = |labels: Vec<String>| labels.iter().map(|label| label.to_lowercase()).collect::<Vec<_>>().join(", ");
    let mut lines = vec![format!("Hi {name}! SandHouse matched us, so I wanted to reach out.")];
    if card.brings_count() > 0 {
        lines.push(format!("I bring {}.", list(card.brings_labels())));
    }
    if card.seeks_count() > 0 {
        lines.push(format!("I'm looking for {}.", list(card.seeks_labels())));
    }
    match card.hours {
        Some(Hours::FullTime) => lines.push("I can work on it full time.".to_owned()),
        Some(hours) => lines.push(format!("I can give {}.", hours.label().to_lowercase())),
        None => {}
    }
    if let Some(ambition) = card.ambition {
        lines.push(format!("I'd like it to become {}.", ambition.label().to_lowercase()));
    }
    lines.push("Want to talk about teaming up?".to_owned());
    lines.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::matching::{Ambition, Skill};

    #[test]
    fn the_partner_request_says_what_you_bring_and_need() {
        let card = MatchProfile {
            brings: vec![Skill::Design],
            seeks: vec![Skill::Marketing],
            seeks_other: "Video editing".into(),
            hours: Some(Hours::From10To20),
            ambition: Some(Ambition::Venture),
            ..Default::default()
        };
        assert_eq!(
            partner_request("leo", &card),
            "Hi leo! SandHouse matched us, so I wanted to reach out. I bring design. I'm looking for marketing, video editing. \
             I can give 10–20 hours a week. I'd like it to become a venture-scale startup. Want to talk about teaming up?"
        );
        assert_eq!(
            partner_request("leo", &MatchProfile::default()),
            "Hi leo! SandHouse matched us, so I wanted to reach out. Want to talk about teaming up?"
        );
    }
}
