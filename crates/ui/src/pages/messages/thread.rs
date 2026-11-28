//! `/messages/<id>`: a direct chat, the same chat as a board's channels
//! (`components::chat`: runs by author, files, reactions, pins, threads),
//! between two people on no board. `/messages/<id>/t/<thread>` opens one of
//! its threads beside it.
//!
//! A request from someone who isn't your friend shows Accept and Decline
//! above the box; replying accepts it too. A request you sent says you're
//! waiting, and the box stays shut until they accept, though you can still
//! edit your message, or delete it to take the request back. Until a
//! request is accepted, either way, there's only writing: no reactions,
//! pins, files or threads (`ConversationSummary::is_request`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{InboxState, use_inbox};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cached},
    components::{
        Avatar, BackLink, ErrorLine, Loading,
        chat::{ChatCtx, ChatPlace, ChatView, PinsButton},
        use_mutation,
    },
    error_text, history, keyed,
    shell::use_me,
};
use chrono::{DateTime, Utc};
use models::{
    channel::{ChannelMessage, ChannelThread},
    conversation::{ConversationSummary, Folder},
    user::PublicUser,
};

#[component]
pub fn Thread(id: Uuid) -> Element {
    rsx! { DirectPage { id, thread: None } }
}

/// A direct chat with `thread` open beside it.
#[component]
pub fn DirectThread(id: Uuid, thread: Uuid) -> Element {
    rsx! { DirectPage { id, thread: Some(thread) } }
}

/// The chat's messages, from the cache when it's been open before (as a
/// board's channels are), and where it stands for you: from the inbox's
/// list, or asked for when it isn't there yet (just started).
#[component]
fn DirectPage(id: Uuid, thread: Option<Uuid>) -> Element {
    let inbox = use_inbox();
    let loaded = use_cached(
        (id, thread),
        |(id, _)| CacheKey::Channel(*id),
        |_| true,
        |(id, thread)| async move { api::chats::open_chat(id, thread).await.map_err(|err| error_text(&err)) },
    )?;
    let stale = loaded.stale;

    let listed = inbox.list.read().iter().find(|row| row.id == id).cloned();
    let mut fetched = use_signal(|| None::<Result<ConversationSummary, String>>);
    use_effect(use_reactive!(|id| {
        if inbox.list.peek().iter().any(|row| row.id == id) {
            return;
        }
        spawn(async move {
            let found = api::chats::direct_chat(id).await.map(|chat| chat.summary).map_err(|err| error_text(&err));
            fetched.set(Some(found));
        });
    }));
    let summary = match (listed, fetched()) {
        (Some(summary), _) | (None, Some(Ok(summary))) if summary.id == id => Ok(summary),
        (None, Some(Err(err))) => Err(err),
        _ => return rsx! { Loading {} },
    };

    match (&loaded.result, &summary) {
        // Keyed, so moving to another chat starts fresh.
        (Some(Ok(opened)), Ok(summary)) => keyed(rsx! {
            DirectView {
                key: "{id}",
                summary: summary.clone(),
                newest_first: opened.messages.clone(),
                read_at: opened.read_at,
                opened_thread: opened.thread.clone(),
                stale,
                thread,
            }
        }),
        (Some(Err(err)), _) | (_, Err(err)) => rsx! {
            div { class: "dm-placeholder",
                p { "Couldn't open this conversation: {err}" }
                Link { to: Route::Inbox {}, "Back to your messages" }
            }
        },
        (None, _) => rsx! { Loading {} },
    }
}

#[component]
fn DirectView(
    summary: ConversationSummary,
    newest_first: Vec<ChannelMessage>,
    read_at: Option<DateTime<Utc>>,
    opened_thread: Option<ChannelThread>,
    stale: bool,
    thread: Option<Uuid>,
) -> Element {
    let inbox = use_inbox();
    let id = summary.id;
    let mut summary = use_signal(|| summary);
    // The list's copy is kept fresh (the gateway's `Inbox`: their reply, an
    // accepted request): follow it. While it's open it's read.
    use_effect(move || {
        let row = inbox.list.read().iter().find(|row| row.id == id).cloned();
        let Some(row) = row else {
            return;
        };
        if row.unread_count > 0 {
            mark_read(inbox, id);
        }
        let row = ConversationSummary { unread_count: 0, ..row };
        if *summary.peek() != row {
            summary.set(row);
        }
    });

    let me = inbox.me;
    let mine: PublicUser = use_me().map_or_else(|| PublicUser::new(me, None, None), Into::into);
    use_context_provider(|| {
        let people = move || vec![mine.clone(), summary.read().with.clone()];
        ChatCtx {
            channel: id,
            place: ChatPlace::Direct,
            me,
            people: Memo::new(people.clone()),
            mentionable: Memo::new(people),
            can_send: Memo::new(move || summary.read().can_send()),
            can_act: Memo::new(move || !summary.read().is_request()),
            reportable: true,
            pins_opened: Signal::new(0),
        }
    });

    let answer = use_mutation();
    let accept = move |_| answer.run(api::conversations::accept_request(id), move |()| inbox.refresh());
    let decline = move |_| {
        answer.run(api::conversations::decline_request(id), move |()| {
            inbox.remove(id);
            history::leave_for(Route::Requests {});
        });
    };

    let current = summary.read().clone();
    let with = current.with.clone();
    let name = with.display_name().to_owned();
    let back = if current.folder == Folder::Requests { Route::Requests {} } else { Route::Inbox {} };
    let start = {
        let (name, with) = (name.clone(), with.clone());
        move |empty: bool| {
            rsx! {
                span { class: "ch-start-icon", Avatar { user_id: with.id, url: with.avatar_url.clone(), size: 56 } }
                h2 { "{name}" }
                p {
                    if empty {
                        "This is the start of your conversation with {name}. Say hi."
                    } else {
                        "This is the start of your conversation with {name}."
                    }
                }
            }
        }
    };
    let banner = if current.folder == Folder::Requests {
        Some(rsx! {
            div { class: "dm-request",
                p {
                    strong { "{name}" }
                    " isn't your friend. Accept to move this to your messages and let them send more. Decline to hide it; they won't be told."
                }
                div { class: "dm-request-actions",
                    button { class: "button button-primary button-small", r#type: "button", disabled: answer.busy(), onclick: accept, "Accept" }
                    button { class: "button button-ghost button-small", r#type: "button", disabled: answer.busy(), onclick: decline, "Decline" }
                }
                ErrorLine { error: answer.error() }
            }
        })
    } else if current.request_pending {
        Some(rsx! {
            p { class: "dm-waiting",
                "Message request sent. You can send more once {name} accepts it. Until then you can edit your message, or delete it to take the request back."
            }
        })
    } else {
        None
    };
    let placeholder =
        if current.folder == Folder::Requests { "Reply to accept…".to_owned() } else { format!("Message {name}") };

    rsx! {
        document::Title { "{name} · Messages · SandHouse" }
        ThreadHead {
            with,
            friends: current.friends,
            back,
            actions: (!current.is_request()).then(|| rsx! { PinsButton {} }),
        }
        ChatView {
            name,
            placeholder,
            newest_first,
            read_at,
            stale,
            thread,
            opened_thread,
            start,
            banner,
        }
    }
}

/// Clears the conversation's unread count here and on the server.
fn mark_read(inbox: InboxState, id: Uuid) {
    inbox.mark_read(id);
    spawn(async move {
        let _ = api::conversations::mark_read(id).await;
    });
}

/// Who the conversation is with, above it, and `actions` at its end. Also
/// used by `NewMessage`.
#[component]
pub(super) fn ThreadHead(with: PublicUser, friends: bool, back: Route, actions: Option<Element>) -> Element {
    let name = with.display_name().to_owned();
    rsx! {
        header { class: "dm-thread-head",
            BackLink { class: "dm-back", fallback: back, label: "Back to the list", "‹" }
            Link { class: "dm-thread-who", to: Route::Profile { handle: with.handle() },
                Avatar { user_id: with.id, url: with.avatar_url.clone(), size: 36 }
                span { class: "dm-thread-name", "{name}" }
            }
            if friends {
                span { class: "dm-friend-tag", "Friends" }
            }
            if let Some(actions) = actions {
                div { class: "dm-thread-actions", {actions} }
            }
        }
    }
}
