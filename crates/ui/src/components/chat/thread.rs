//! A thread, as in Slack: the replies to a message, in a pane beside the
//! channel (over it, on phones). The message is at the top, its replies
//! under it, and a box for another along the bottom. Opening it (and each
//! fetch while it's open) marks it read, so its replies leave your inbox.
//! Like the channel, it fetches again whenever the gateway says the
//! channel has changed.

use chrono::{FixedOffset, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    POLL_MS,
    composer::Composer,
    day_label_of,
    message::{MessageList, MessageRow},
    starts_run, toggle, use_chat,
};
use crate::{
    components::{
        LoadError, Loading,
        icon::{self, Icon},
    },
    error_text,
    gateway::use_topic,
};
use models::{
    channel::{ChannelMessage, ChannelThread},
    gateway::Topic,
};

/// Down to the newest reply (the scroller's class is sent), once it's on
/// screen; or with `true` sent after, only for a reader near it already.
const SCROLL_END: &str = "const el = document.querySelector(await dioxus.recv());
const follow = await dioxus.recv();
if (el && (!follow || el.scrollHeight - el.scrollTop - el.clientHeight < 240))
    requestAnimationFrame(() => { el.scrollTop = el.scrollHeight; });";

fn scroll_end(follow: bool) {
    let eval = document::eval(SCROLL_END);
    let _ = eval.send(".ch-thread-scroll");
    let _ = eval.send(follow);
}

/// The thread under `root`, a message in the chat called `name`, starting
/// on `first` if it's this thread (as it came with the chat), which it
/// takes. `onpick` hears that the reaction picker (the chat's) was opened
/// for one of its messages; `onclose`, that it was closed.
#[component]
pub(super) fn ThreadPane(
    name: String,
    root: Uuid,
    first: CopyValue<Option<ChannelThread>>,
    offset: FixedOffset,
    onpick: EventHandler<(Uuid, MessageList)>,
    onitem: Option<EventHandler<ChannelMessage>>,
    onclose: EventHandler<()>,
) -> Element {
    let chat = use_chat();
    let (id, me) = (chat.channel, chat.me);
    // The message the thread is under, then its replies; `None` while
    // loading, and an error if it couldn't.
    let given = use_hook(move || {
        let mut first = first;
        first.write().take().filter(|thread| thread.root.id == root)
    });
    let had = given.is_some();
    let messages = use_signal(move || {
        given.map(|thread| std::iter::once(thread.root).chain(thread.replies).collect()).unwrap_or_default()
    });
    let mut loaded = use_signal(|| had.then_some(Ok::<(), String>(())));
    let error = use_signal(|| None::<String>);
    let gone = use_signal(Vec::<Uuid>::new);
    let editing = use_signal(|| None::<Uuid>);
    let list = MessageList { list: messages, gone, editing, error, chat };
    let mut active = use_signal(|| None::<Uuid>);

    let news = use_topic(Topic::Channel(id));
    use_future(move || async move {
        let mut now = !had;
        loop {
            if !std::mem::take(&mut now) {
                news.changed(POLL_MS).await;
            }
            match api::chats::chat_thread(id, root).await {
                Ok(thread) => {
                    let mut fresh = vec![thread.root];
                    fresh.extend(thread.replies);
                    fresh.retain(|message| !gone.peek().contains(&message.id));
                    let mut messages = messages;
                    if *messages.peek() != fresh {
                        messages.set(fresh);
                    }
                    loaded.set(Some(Ok(())));
                }
                // Once shown, a failed fetch leaves it as it was.
                Err(err) if loaded.peek().is_none() => loaded.set(Some(Err(error_text(&err)))),
                Err(_) => {}
            }
        }
    });

    // Down to the newest on open and when you reply; someone else's only
    // if you're already near the end.
    let newest = use_memo(move || messages.read().last().map(|message| (message.id, message.author.id == me)));
    let mut opened = use_signal(|| false);
    use_effect(move || {
        let Some((_, mine)) = newest() else {
            return;
        };
        let first = !*opened.peek();
        opened.set(true);
        scroll_end(!(first || mine));
    });
    let close = move |_| onclose.call(());

    let shown = messages.read();
    let today = Utc::now().with_timezone(&offset).date_naive();
    let body = match loaded() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load this thread", err } },
        Some(Ok(())) if shown.is_empty() => rsx! {
            p { class: "ch-thread-gone", "This thread is gone: its message and replies were deleted." }
        },
        Some(Ok(())) => {
            let (first, replies) = (shown[0].clone(), shown[1..].to_vec());
            let count = replies.len();
            rsx! {
                MessageRow {
                    key: "{first.id}",
                    message: first.clone(),
                    head: true,
                    day: Some(day_label_of(&first, offset, today)),
                    offset,
                    list,
                    active: active() == Some(first.id),
                    onpick: move |message| onpick.call((message, list)),
                    onselect: move |message| toggle(active, message),
                    onitem,
                }
                div { class: "ch-thread-count-line", role: "separator",
                    span { if count == 1 { "1 reply" } else { "{count} replies" } }
                }
                for (i, message) in replies.iter().enumerate() {
                    MessageRow {
                        key: "{message.id}",
                        message: message.clone(),
                        head: starts_run(i.checked_sub(1).map(|prev| &replies[prev]), message, offset),
                        day: None,
                        offset,
                        list,
                        active: active() == Some(message.id),
                        onpick: move |message| onpick.call((message, list)),
                        onselect: move |message| toggle(active, message),
                        onitem,
                    }
                }
            }
        }
    };
    let can_reply = matches!(loaded(), Some(Ok(()))) && shown.first().is_some_and(|first| first.id == root);

    rsx! {
        aside { class: "ch-thread", "aria-label": "Thread", onclick: move |_| active.set(None),
            div { class: "ch-thread-head",
                h2 { class: "ch-thread-title", "Thread" }
                span { class: "ch-thread-place", "{name}" }
                button {
                    class: "ch-thread-close",
                    r#type: "button",
                    title: "Close thread",
                    "aria-label": "Close thread",
                    onclick: close,
                    Icon { paths: icon::CLOSE, size: 18 }
                }
            }
            div { class: "ch-thread-scroll", role: "log", "aria-label": "Replies",
                div { class: "ch-list", {body} }
            }
            if can_reply {
                Composer {
                    thread: Some(root),
                    input: "ch-thread-input",
                    placeholder: "Reply…",
                    error,
                    onsent: move |message| list.add(message),
                    onup: move |_| list.edit_last(),
                }
            }
        }
    }
}
