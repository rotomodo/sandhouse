//! `/messages/<id>`: one conversation, oldest message at the top. While it's
//! open it checks for new messages whenever the gateway says there are
//! (every few seconds while it can't), and marks them read.
//!
//! A request from someone who isn't your friend shows Accept and Decline
//! above it; replying accepts it too. A request you sent shows that you're
//! waiting, and the box stays disabled until they accept.

use chrono::TimeDelta;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{InboxState, use_inbox};
use api::{self, conversations::PAGE_SIZE};
use models::{
    conversation::{ConversationSummary, Folder, Message},
    gateway::Topic,
    safety::ReportTarget,
    user::PublicUser,
};
use crate::{
    Route,
    components::{Avatar, Loading, ReportButton, ago},
    error_text,
    gateway::use_topic,
    keyed,
};

/// How often an open conversation checks for new messages while the gateway
/// isn't saying, in milliseconds.
const POLL_MS: u32 = 4_000;

#[component]
pub fn Thread(id: Uuid) -> Element {
    let loaded = use_server_future(use_reactive!(|id| async move {
        let summary = api::conversations::get_conversation(id).await.map_err(|err| error_text(&err))?;
        let messages = api::conversations::list_messages(id, None).await.map_err(|err| error_text(&err))?;
        Ok::<_, String>((summary, messages))
    }))?;

    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! {
            div { class: "dm-placeholder",
                p { "Couldn't open this conversation: {err}" }
                Link { to: Route::Inbox {}, "Back to your messages" }
            }
        },
        // Keyed, so moving to another conversation starts fresh.
        Some(Ok((summary, messages))) => keyed(rsx! {
            ThreadView { key: "{id}", summary: summary.clone(), newest_first: messages.clone() }
        }),
    }
}

#[component]
fn ThreadView(summary: ConversationSummary, newest_first: Vec<Message>) -> Element {
    let inbox = use_inbox();
    let id = summary.id;
    let summary = use_signal(|| summary);
    // Oldest first, as shown.
    let mut messages = use_signal(|| newest_first.iter().rev().cloned().collect::<Vec<_>>());
    let mut has_older = use_signal(|| newest_first.len() as i64 == PAGE_SIZE);
    let mut loading_older = use_signal(|| false);
    let draft = use_signal(String::new);
    let mut sending = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || mark_read(inbox, id));

    // Down to the newest message on open and when one arrives (but not when
    // older ones are added above).
    use_effect(move || {
        let _newest = messages.read().last().map(|message| message.id);
        document::eval(
            "requestAnimationFrame(() => {
                const el = document.querySelector('.dm-messages');
                if (el) el.scrollTop = el.scrollHeight;
            })",
        );
    });

    let news = use_topic(Topic::Conversation(id));
    use_future(move || async move {
        loop {
            news.changed(POLL_MS).await;
            let Ok(latest) = api::conversations::list_messages(id, None).await else {
                continue;
            };
            let new: Vec<Message> = {
                let shown = messages.read();
                latest.into_iter().rev().filter(|message| !shown.iter().any(|seen| seen.id == message.id)).collect()
            };
            if new.is_empty() {
                continue;
            }
            let from_them = new.iter().any(|message| message.sender_id != inbox.me);
            messages.write().extend(new);
            // Their reply may have accepted your request.
            refresh_summary(inbox, summary).await;
            if from_them {
                mark_read(inbox, id);
            }
        }
    });

    let load_older = move |_| {
        let Some(oldest) = messages.read().first().map(|message| message.created_at) else {
            return;
        };
        loading_older.set(true);
        spawn(async move {
            match api::conversations::list_messages(id, Some(oldest)).await {
                Ok(page) => {
                    has_older.set(page.len() as i64 == PAGE_SIZE);
                    messages.write().splice(0..0, page.into_iter().rev());
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            loading_older.set(false);
        });
    };

    let send = move |_| {
        let body = draft.read().trim().to_owned();
        if body.is_empty() || sending() {
            return;
        }
        if let Err(err) = Message::validate_body(&body) {
            error.set(Some(err));
            return;
        }
        sending.set(true);
        let mut draft = draft;
        spawn(async move {
            match api::conversations::send_message(id, body).await {
                Ok(message) => {
                    crate::haptics::play(crate::haptics::Haptic::Light);
                    messages.write().push(message);
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => {
                    crate::haptics::play(crate::haptics::Haptic::Error);
                    error.set(Some(error_text(&err)));
                }
            }
            sending.set(false);
            // Replying moves a request to Messages; a first message to a
            // stranger makes it a pending request.
            refresh_summary(inbox, summary).await;
        });
    };

    let accept = move |_| {
        spawn(async move {
            match api::conversations::accept_request(id).await {
                Ok(()) => refresh_summary(inbox, summary).await,
                Err(err) => error.set(Some(error_text(&err))),
            }
        });
    };
    let decline = move |_| {
        spawn(async move {
            match api::conversations::decline_request(id).await {
                Ok(()) => {
                    inbox.remove(id);
                    navigator().push(Route::Requests {});
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
        });
    };

    let current = summary.read().clone();
    let name = current.with.display_name().to_owned();
    let back = if current.folder == Folder::Requests { Route::Requests {} } else { Route::Inbox {} };
    let shown = messages.read().clone();

    rsx! {
        document::Title { "{name} · Messages · SandHouse" }
        ThreadHead { with: current.with.clone(), friends: current.friends, back }

        div { class: "dm-messages",
            if has_older() {
                button {
                    class: "button button-ghost button-small dm-older",
                    r#type: "button",
                    disabled: loading_older(),
                    onclick: load_older,
                    if loading_older() { "Loading…" } else { "Show earlier messages" }
                }
            }
            if shown.is_empty() {
                p { class: "dm-thread-empty", "No messages yet. Say hi to {name}." }
            }
            for (i, message) in shown.iter().enumerate() {
                MessageBubble {
                    key: "{message.id}",
                    message: message.clone(),
                    mine: message.sender_id == inbox.me,
                    last_of_run: ends_run(message, shown.get(i + 1)),
                }
            }
        }

        if current.folder == Folder::Requests {
            div { class: "dm-request",
                p {
                    strong { "{name}" }
                    " isn't your friend. Accept to move this to your messages and let them send more. Decline to hide it; they won't be told."
                }
                div { class: "dm-request-actions",
                    button { class: "button button-primary button-small", r#type: "button", onclick: accept, "Accept" }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: decline, "Decline" }
                }
            }
        }
        if current.request_pending {
            p { class: "dm-waiting",
                "Message request sent. You can send more once {name} accepts it."
            }
        }
        if let Some(err) = error() {
            p { class: "form-error dm-error", role: "alert", "{err}" }
        }
        Composer {
            draft,
            disabled: !current.can_send(),
            sending: sending(),
            placeholder: if current.folder == Folder::Requests { "Reply to accept…".to_owned() } else { format!("Message {name}") },
            onsend: send,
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

async fn refresh_summary(inbox: InboxState, mut summary: Signal<ConversationSummary>) {
    let id = summary.peek().id;
    if let Ok(fresh) = api::conversations::get_conversation(id).await {
        summary.set(fresh.clone());
        inbox.update(fresh);
    }
}

/// Messages from one person close together share a timestamp, under the
/// last of them.
fn ends_run(message: &Message, next: Option<&Message>) -> bool {
    next.is_none_or(|next| {
        next.sender_id != message.sender_id || next.created_at - message.created_at > TimeDelta::minutes(5)
    })
}

#[component]
fn MessageBubble(message: Message, mine: bool, last_of_run: bool) -> Element {
    let sent = message.created_at.format("%b %-d, %H:%M UTC").to_string();
    rsx! {
        div { class: if mine { "dm-msg dm-msg-mine" } else { "dm-msg" },
            p { class: "dm-bubble", title: "{sent}", "{message.body}" }
            if last_of_run {
                span { class: "dm-msg-time", "{ago(message.created_at)}" }
            }
            if !mine {
                div { class: "dm-msg-report",
                    ReportButton { kind: ReportTarget::Message, target: message.id }
                }
            }
        }
    }
}

/// Who the conversation is with, above it. Also used by `NewMessage`.
#[component]
pub(super) fn ThreadHead(with: PublicUser, friends: bool, back: Route) -> Element {
    let name = with.display_name().to_owned();
    rsx! {
        header { class: "dm-thread-head",
            Link { class: "dm-back", to: back, "aria-label": "Back to the list", "‹" }
            Link { class: "dm-thread-who", to: Route::Profile { handle: with.handle() },
                Avatar { user_id: with.id, url: with.avatar_url.clone(), size: 36 }
                span { class: "dm-thread-name", "{name}" }
            }
            if friends {
                span { class: "dm-friend-tag", "Friends" }
            }
        }
    }
}

/// The message box. Enter sends; Shift+Enter starts a new line. Also used
/// by `NewMessage`.
#[component]
pub(super) fn Composer(
    draft: Signal<String>,
    disabled: bool,
    sending: bool,
    placeholder: String,
    onsend: EventHandler<()>,
) -> Element {
    let mut draft = draft;
    // Before the wasm loads, a submit would reload the page.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    let empty = draft.read().trim().is_empty();

    rsx! {
        form {
            class: "dm-composer",
            onsubmit: move |evt: FormEvent| {
                evt.prevent_default();
                onsend.call(());
            },
            textarea {
                class: "dm-input",
                rows: "1",
                placeholder,
                disabled,
                maxlength: "{Message::MAX_BODY}",
                "aria-label": "Message",
                value: "{draft}",
                oninput: move |evt| draft.set(evt.value()),
                onkeydown: move |evt: KeyboardEvent| {
                    if evt.key() == Key::Enter && !evt.modifiers().contains(Modifiers::SHIFT) {
                        evt.prevent_default();
                        onsend.call(());
                    }
                },
            }
            button {
                class: "button button-primary",
                r#type: "submit",
                disabled: disabled || sending || empty || !hydrated(),
                if sending { "Sending…" } else { "Send" }
            }
        }
    }
}
