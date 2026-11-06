//! "maya is typing…", as in Slack and Discord. The channel's box says
//! you're typing (`ping`) at most every `TYPING_PING_SECS` while you write,
//! and sending stops it. The line above the box fetches who's typing when
//! the gateway says it changed (`Topic::ChannelTyping`), and lets each go
//! `TYPING_SECS` after it heard of them, unless it hears of them again.

use chrono::Utc;
use dioxus::prelude::*;
use futures_util::future::{Either, select};
use uuid::Uuid;

use super::{channel_dialog::member_name, use_board};
use crate::{gateway::use_topic, sleep};
use models::{
    channel::{TYPING_PING_SECS, TYPING_SECS},
    gateway::Topic,
};

/// How often the line asks while the gateway isn't saying, in
/// milliseconds: rarely, as it's only worth showing live.
const POLL_MS: u32 = 15_000;

/// Says you're typing in `channel` on `board`, unless it was said less than
/// `TYPING_PING_SECS` ago (`last`, in milliseconds, kept by the box).
pub(super) fn ping(board: Uuid, channel: Uuid, mut last: Signal<i64>) {
    let now = Utc::now().timestamp_millis();
    if now - *last.peek() < TYPING_PING_SECS * 1000 {
        return;
    }
    last.set(now);
    spawn(async move {
        let _ = api::channels::set_channel_typing(board, channel).await;
    });
}

/// Who's typing in `channel` but you, just above its box. It takes no room:
/// it sits over the space under the last message.
#[component]
pub(super) fn TypingLine(board: Uuid, channel: Uuid) -> Element {
    let ctx = use_board();
    // Who, and until when (in milliseconds) they count as typing.
    let mut typing = use_signal(Vec::<(Uuid, i64)>::new);
    let news = use_topic(Topic::ChannelTyping(channel));
    use_future(move || async move {
        loop {
            // Until it changes, or the next one's time is up.
            let soonest = typing.peek().iter().map(|(_, until)| *until).min();
            if let Some(until) = soonest {
                let left = (until - Utc::now().timestamp_millis()).max(0);
                let wait = Box::pin(sleep(u32::try_from(left).unwrap_or(u32::MAX)));
                if let Either::Right(_) = select(Box::pin(news.changed(POLL_MS)), wait).await {
                    let now = Utc::now().timestamp_millis();
                    typing.write().retain(|(_, until)| *until > now);
                    continue;
                }
            } else {
                news.changed(POLL_MS).await;
            }
            let Ok(now_typing) = api::channels::channel_typing(board, channel).await else {
                continue;
            };
            let until = Utc::now().timestamp_millis() + TYPING_SECS * 1000;
            typing.set(now_typing.into_iter().map(|person| (person, until)).collect());
        }
    });

    let names: Vec<String> =
        typing.read().iter().map(|(person, _)| member_name(ctx, *person).unwrap_or_else(|| "Someone".into())).collect();
    rsx! {
        div { class: "ch-typing", "aria-live": "polite",
            if !names.is_empty() {
                span { class: "ch-typing-text",
                    span { class: "ch-typing-dots", "aria-hidden": "true", span {} span {} span {} }
                    "{who_is_typing(&names)}"
                }
            }
        }
    }
}

/// "maya is typing…", "maya and jonah are typing…", and so on.
fn who_is_typing(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one} is typing…"),
        [one, two] => format!("{one} and {two} are typing…"),
        [one, two, three] => format!("{one}, {two} and {three} are typing…"),
        _ => "Several people are typing…".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_names_who() {
        let names = |list: &[&str]| who_is_typing(&list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
        assert_eq!(names(&["maya"]), "maya is typing…");
        assert_eq!(names(&["maya", "jonah"]), "maya and jonah are typing…");
        assert_eq!(names(&["maya", "jonah", "priya"]), "maya, jonah and priya are typing…");
        assert_eq!(names(&["a", "b", "c", "d"]), "Several people are typing…");
    }
}
