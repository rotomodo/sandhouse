//! `/messages/…`: direct messages. The inbox list sits on the left with two
//! tabs, Messages and Requests (see `models::conversation::Folder`); the
//! open conversation fills the right. On phones it's one or the other: the
//! list at `/messages` and `/messages/requests`, the conversation at
//! `/messages/<id>`.
//!
//! - `/messages`, `/messages/requests`: a folder, nothing open.
//! - `/messages/<id>`: a conversation (`thread.rs`), and
//!   `/messages/<id>/t/<thread>` with one of its threads open.
//! - `/messages/new/<handle>`: a first message to someone (`new.rs`); goes
//!   to their conversation instead if there is one.
//!
//! Friends live here too, above the list (`friends.rs`); `/friends` just
//! comes here. Wide screens also open the list in the side panel from the
//! top bar (`MessagesPanel`, in `ui::panels`).
//!
//! The list is loaded once by the layout and shared (`InboxState`), so
//! opening a conversation doesn't reload it; it's kept in the cache too, so
//! coming back to Messages shows it at once. It's fetched again whenever
//! the gateway says your inbox changed (`Topic::Inbox`: a message, a read,
//! an accepted request), and the open conversation follows it.

use dioxus::prelude::*;
use uuid::Uuid;

mod friends;
mod new;
mod thread;

use friends::FriendsSection;
pub use new::NewMessage;
pub use thread::{DirectThread, Thread};

use models::{
    conversation::{ConversationSummary, Folder},
    gateway::Topic,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{Avatar, LoadError, Loading, LoadingBoundary, Redirect, RequireSignIn, ScreenBar, TopBar, ago},
    error_text,
    gateway::use_topic,
    shell::{use_me, use_my_boards},
};

/// How often the list checks for new messages while the gateway isn't
/// saying (a new message, read or request changes your badges: `Inbox`),
/// in milliseconds.
const LIST_POLL_MS: u32 = 10_000;

/// The signed-in user's conversations, shared by the list and the page on
/// the right.
#[derive(Clone, Copy)]
pub(crate) struct InboxState {
    pub me: Uuid,
    pub list: Signal<Vec<ConversationSummary>>,
}

impl InboxState {
    /// Refetches the list.
    pub fn refresh(self) {
        let mut list = self.list;
        spawn(async move {
            if let Ok(fresh) = api::conversations::list_conversations().await {
                list.set(fresh);
            }
        });
    }

    /// Drops a conversation from the list (a declined request).
    pub fn remove(self, id: Uuid) {
        let mut list = self.list;
        list.write().retain(|row| row.id != id);
    }

    /// Clears a conversation's unread count, once it's been read.
    pub fn mark_read(self, id: Uuid) {
        let mut list = self.list;
        if let Some(row) = list.write().iter_mut().find(|row| row.id == id) {
            row.unread_count = 0;
        }
    }
}

pub(crate) fn use_inbox() -> InboxState {
    use_context()
}

/// The inbox, when one is on screen. The top bar's badge counts from it so
/// it agrees with the list.
pub(crate) fn try_use_inbox() -> Option<InboxState> {
    try_use_context()
}

#[component]
pub fn MessagesLayout() -> Element {
    match use_me() {
        // Keyed, so someone else signing in in another tab starts afresh.
        Some(me) => rsx! { MessagesLoader { key: "{me.id}", me: me.id } },
        None => rsx! {
            MessagesPlaceholder { RequireSignIn {} }
        },
    }
}

/// The signed-in user's conversations, then the page; the top bar
/// meanwhile.
#[component]
fn MessagesLoader(me: Uuid) -> Element {
    rsx! {
        SuspenseBoundary {
            fallback: |_| rsx! { MessagesPlaceholder { Loading {} } },
            Conversations { me }
        }
    }
}

/// Loads the list: from the cache when Messages has been open before, so
/// coming back shows it at once, and the fresh copy follows.
#[component]
fn Conversations(me: Uuid) -> Element {
    // Resolved during server rendering, like the account pages.
    let loaded = use_cached(
        me,
        |_| CacheKey::Conversations,
        |_| true,
        |_| async { api::conversations::list_conversations().await.map_err(|err| error_text(&err)) },
    )?;

    match loaded.result {
        Some(Ok(list)) => rsx! { MessagesShell { me, initial: list, stale: loaded.stale } },
        Some(Err(err)) => rsx! {
            MessagesPlaceholder { LoadError { what: "load your messages", err } }
        },
        None => rsx! {
            MessagesPlaceholder { Loading {} }
        },
    }
}

/// The page until the conversations are in: `children` says why.
#[component]
fn MessagesPlaceholder(children: Element) -> Element {
    rsx! {
        document::Title { "Messages · SandHouse" }
        TopBar {}
        div { class: "dm-page", {children} }
    }
}

#[component]
fn MessagesShell(
    me: Uuid,
    initial: Vec<ConversationSummary>,
    /// Shown from the cache: fetched again at once.
    stale: bool,
) -> Element {
    let list = use_signal(|| initial);
    let inbox = use_context_provider(|| InboxState { me, list });
    let news = use_topic(Topic::Inbox(me));
    use_future(move || async move {
        if stale {
            inbox.refresh();
        }
        loop {
            news.changed(LIST_POLL_MS).await;
            inbox.refresh();
        }
    });

    // What's shown is what's kept, for next time.
    let cache = use_cache();
    use_effect(move || cache.put(CacheKey::Conversations, list()));

    let route = use_route::<Route>();
    let folder = match &route {
        Route::Requests {} => Folder::Requests,
        Route::Thread { id } | Route::DirectThread { id, .. } => {
            list.read().iter().find(|row| row.id == *id).map_or(Folder::Messages, |row| row.folder)
        }
        _ => Folder::Messages,
    };
    // Phones show the list or a conversation, not both.
    let view = if matches!(route, Route::Thread { .. } | Route::DirectThread { .. } | Route::NewMessage { .. }) {
        "thread"
    } else {
        "list"
    };
    // Phones: where back goes when Back would leave the app.
    let fallback = use_my_boards().main_screen();

    rsx! {
        document::Title { "Messages · SandHouse" }
        // Inside the provider, so its badge counts from this list. Phones
        // swap it for the slim bar over the list, and a conversation's own
        // header (screen_bar.css).
        TopBar {}
        if view == "list" {
            ScreenBar { title: "Messages", fallback }
        }
        div { class: "dm-page",
            div { class: "dm-shell", "data-view": view,
                InboxList { folder }
                // A conversation waits here, the list beside it staying up.
                section { class: "dm-main", LoadingBoundary { Outlet::<Route> {} } }
            }
        }
    }
}

#[component]
fn InboxList(folder: Folder) -> Element {
    let inbox = use_inbox();
    let route = use_route::<Route>();
    let open = match route {
        Route::Thread { id } | Route::DirectThread { id, .. } => Some(id),
        _ => None,
    };

    let list = inbox.list.read();
    let requests = list.iter().filter(|row| row.folder == Folder::Requests).count();
    let rows: Vec<ConversationSummary> = list.iter().filter(|row| row.folder == folder).cloned().collect();
    drop(list);

    rsx! {
        aside { class: "dm-side", "aria-label": "Conversations",
            div { class: "dm-side-head",
                h1 { "Messages" }
            }
            if folder == Folder::Messages {
                FriendsSection {}
            }
            nav { class: "dm-tabs", "aria-label": "Folders",
                Link {
                    class: if folder == Folder::Messages { "dm-tab dm-tab-active" } else { "dm-tab" },
                    to: Route::Inbox {},
                    "Messages"
                }
                Link {
                    class: if folder == Folder::Requests { "dm-tab dm-tab-active" } else { "dm-tab" },
                    to: Route::Requests {},
                    "Requests"
                    if requests > 0 {
                        span { class: "dm-count", "{requests}" }
                    }
                }
            }
            if folder == Folder::Requests {
                p { class: "dm-side-note",
                    "From people you're not friends with. Each can send one message until you accept or reply."
                }
            }
            if rows.is_empty() {
                p { class: "dm-empty",
                    if folder == Folder::Requests {
                        "No message requests."
                    } else {
                        "No conversations yet. Message someone from their profile."
                    }
                }
            } else {
                ul { class: "dm-rows",
                    for row in rows {
                        li { key: "{row.id}",
                            InboxRow { active: open == Some(row.id), me: inbox.me, summary: row }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn InboxRow(summary: ConversationSummary, me: Uuid, active: bool) -> Element {
    let name = summary.with.display_name().to_owned();
    let preview = match &summary.last_message {
        // Only files: the text is empty.
        Some(message) if message.body.is_empty() && message.sender_id == me => "You sent a file".to_owned(),
        Some(message) if message.body.is_empty() => "Sent a file".to_owned(),
        Some(message) if message.sender_id == me => format!("You: {}", message.body),
        Some(message) => message.body.clone(),
        None => "No messages yet".to_owned(),
    };
    let unread = summary.unread_count > 0;
    let class = match (active, unread) {
        (true, _) => "dm-row dm-row-active",
        (false, true) => "dm-row dm-row-unread",
        (false, false) => "dm-row",
    };

    rsx! {
        Link { class, to: Route::Thread { id: summary.id },
            Avatar { user_id: summary.with.id, url: summary.with.avatar_url.clone(), size: 40 }
            div { class: "dm-row-text",
                div { class: "dm-row-top",
                    span { class: "dm-row-name", "{name}" }
                    span { class: "dm-row-time", "{ago(summary.last_message_at)}" }
                }
                div { class: "dm-row-bottom",
                    span { class: "dm-row-preview", "{preview}" }
                    if unread {
                        span { class: "dm-count", "aria-label": "{summary.unread_count} unread", "{summary.unread_count}" }
                    }
                }
            }
        }
    }
}

/// The conversations in the side panel (`ui::panels`): friends, then the
/// list, with Requests a tab away. A row opens the conversation's page.
#[component]
pub(crate) fn MessagesPanel() -> Element {
    let me = use_me().map(|user| user.id);
    let mut loaded = use_resource(|| async { api::conversations::list_conversations().await.map_err(|err| error_text(&err)) });
    let news = use_topic(me.map(Topic::Inbox));
    use_future(move || async move {
        loop {
            news.changed(LIST_POLL_MS).await;
            loaded.restart();
        }
    });
    let mut folder = use_signal(|| Folder::Messages);

    let Some(me) = me else {
        return rsx! {
            p { class: "feed-note",
                Link { to: Route::sign_in(), "Sign in" }
                " to see your messages."
            }
        };
    };
    let list = match &*loaded.read() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load your messages", err } },
        Some(Ok(list)) => list.clone(),
    };
    let requests = list.iter().filter(|row| row.folder == Folder::Requests).count();
    let rows: Vec<ConversationSummary> = list.into_iter().filter(|row| row.folder == folder()).collect();

    rsx! {
        div { class: "dm-panel",
            if folder() == Folder::Messages {
                FriendsSection {}
            }
            nav { class: "dm-tabs", "aria-label": "Folders",
                button {
                    class: if folder() == Folder::Messages { "dm-tab dm-tab-active" } else { "dm-tab" },
                    r#type: "button",
                    onclick: move |_| folder.set(Folder::Messages),
                    "Messages"
                }
                button {
                    class: if folder() == Folder::Requests { "dm-tab dm-tab-active" } else { "dm-tab" },
                    r#type: "button",
                    onclick: move |_| folder.set(Folder::Requests),
                    "Requests"
                    if requests > 0 {
                        span { class: "dm-count", "{requests}" }
                    }
                }
            }
            if rows.is_empty() {
                p { class: "dm-empty",
                    if folder() == Folder::Requests { "No message requests." } else { "No conversations yet." }
                }
            } else {
                ul { class: "dm-rows",
                    for row in rows {
                        li { key: "{row.id}", InboxRow { active: false, me, summary: row } }
                    }
                }
            }
        }
    }
}

/// `/friends`, from before friends moved into Messages.
#[component]
pub fn Friends() -> Element {
    rsx! { Redirect { to: Route::Inbox {} } }
}

/// `/messages`: the Messages folder, nothing open.
#[component]
pub fn Inbox() -> Element {
    rsx! {
        div { class: "dm-placeholder",
            p { "Pick a conversation, or a friend to message." }
        }
    }
}

/// `/messages/requests`: the Requests folder, nothing open.
#[component]
pub fn Requests() -> Element {
    rsx! {
        div { class: "dm-placeholder",
            p { "Open a request to read it. Accept it to move it to your messages; decline it to hide it." }
        }
    }
}
