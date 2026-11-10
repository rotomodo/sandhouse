//! The gateway: one websocket per signed-in client (`api::gateway::connect`)
//! that says when something it's showing has changed, so it fetches it again
//! at once instead of polling for it.
//!
//! Events are hints, not data. `Changed { topic }` means "fetch this again",
//! and the client fetches through the same server functions it always has.
//! So a missed event costs a delay, never wrong data: pages still fetch on
//! their own every `SAFETY_POLL_MS` while connected (and at their old, faster
//! pace while not), and after a reconnect or a `Resync` the client fetches
//! everything it's showing once. That's why there's no replay of missed
//! events: fetching again is the replay.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Something a client can hear about. Each is checked when subscribed to:
/// only what the user may see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Topic {
    /// A text channel's messages.
    Channel(Uuid),
    /// Who's typing in a chat (`api::chats::chat_typing`).
    ChannelTyping(Uuid),
    /// A direct chat's messages, as apps from before direct chats were
    /// channels listen for them (`Channel` of the same id says the same).
    Conversation(Uuid),
    /// A board's side panel: its channels and spaces, their unread markers,
    /// and who's in voice.
    BoardNav(Uuid),
    /// A space's contents: a todo board's work items, an app's data.
    Space(Uuid),
    /// A user's badge counts (inbox, unread messages); only ever your own.
    Inbox(Uuid),
    /// A LaTeX document's uploads and last compile (`api::latex`); its
    /// title and text files are its space document's (`BoardDocs`).
    Latex(Uuid),
    /// A work item, by its id: its row's fields changed (its body is a
    /// space document, `BoardDocs`).
    WorkItem(Uuid),
    /// Where people's pointers are on a diagram
    /// (`api::diagrams::diagram_cursors`), kept apart so pointers moving
    /// don't make editors fetch the drawing.
    DiagramCursors(Uuid),
    /// A space document (`models::space_doc`) changed. The apps follow
    /// `BoardDocs` instead; nothing listens for this one now.
    SpaceDoc(Uuid),
    /// Any of a board's space documents, for apps keeping them all
    /// (`models::sync`): one added, removed, edited or moved.
    BoardDocs(Uuid),
}

/// What the client says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToGateway {
    /// What to hear about from now on, replacing the last set. At most
    /// `MAX_TOPICS`; those you may not see are left out (see `Subscribed`).
    Subscribe { topics: Vec<Topic> },
    /// Keeps the connection open: at least every `PING_SECS`. Answered with
    /// `Pong`.
    Ping,
}

/// What the gateway says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromGateway {
    /// The answer to `Subscribe`: the topics now being heard about.
    Subscribed {
        topics: Vec<Topic>,
    },
    /// Something in `topic` changed: fetch it again.
    Changed {
        topic: Topic,
    },
    /// Events may have been missed (the server fell behind, or lost its link
    /// to the other servers for a moment): fetch everything again.
    Resync,
    Pong,
}

/// How often the client pings, and how long the gateway waits for one
/// before hanging up. The proxy in front closes a websocket that's been
/// quiet for a minute.
pub const PING_SECS: u32 = 25;
pub const TIMEOUT_SECS: u64 = 60;

/// The most topics one connection hears about at once.
pub const MAX_TOPICS: usize = 64;

/// How often a page fetches anyway while the gateway is connected: a safety
/// net, since an event can still go missing.
pub const SAFETY_POLL_MS: u32 = 60_000;
