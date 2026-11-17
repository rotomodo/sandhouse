//! The gateway: one websocket per signed-in client (`api::gateway::connect`)
//! that says when something it's showing has changed, so it fetches it again
//! at once instead of polling for it.
//!
//! Events are hints, not data, but for one thing: the edits of documents
//! open on the device (`ToGateway::Docs`, `FromGateway::Edits`;
//! docs/plans/doc-stream.md), which come themselves, so typing reaches
//! others without anyone pulling. Otherwise `Changed { topic }` means
//! "fetch this again", and the client fetches through the same server
//! functions it always has.
//! So a missed event costs a delay, never wrong data: pages still fetch on
//! their own every `SAFETY_POLL_MS` while connected (and at their old, faster
//! pace while not), and after a `Resync` the client fetches everything
//! it's showing once. That's why there's no replay of missed events:
//! fetching again is the replay. The one exception is subscribing: the
//! gateway tells what changed in the `JOIN_WINDOW_MS` before
//! (`Subscribed`), so what was fetched just before (a page opening, a
//! short drop) isn't fetched again for nothing.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::collab::Bytes;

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
    /// Any of a board's space documents, for apps keeping them all
    /// (`models::sync`): one added, removed, edited or moved. Apps from
    /// before documents' edits came over the gateway (`ToGateway::Docs`)
    /// pull on it; newer ones hear `BoardList`.
    BoardDocs(Uuid),
    /// What a board's lists show of its documents (`models::sync::DocMeta`):
    /// one added or removed, moved, renamed, put in the trash or out, or its
    /// size or summary changed. Never just typing: the edits themselves
    /// come to whoever has the document open (`FromGateway::Edits`).
    BoardList(Uuid),
}

/// A document open on a device, at the edit it has (`models::sync`'s
/// `head`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocAt {
    pub board: Uuid,
    pub id: Uuid,
    pub head: i64,
}

/// One edit of a document, with its number (`space_doc_edits.seq`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeqEdit {
    pub seq: i64,
    pub edit: Bytes,
}

/// Where someone's caret is in a text being edited together: Loro cursors
/// into the text (`LoroText::get_cursor`, encoded), which stay where they
/// are through others' edits. `head` is the caret, `anchor` where the
/// selection started (where the caret is, with nothing selected). Each
/// names its text, so a LaTeX document's carets are each in their file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caret {
    pub anchor: Bytes,
    pub head: Bytes,
}

impl Caret {
    /// The most bytes of each cursor (one is a few dozen).
    pub const MAX_CURSOR_BYTES: usize = 256;

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.anchor.0.len() > Self::MAX_CURSOR_BYTES || self.head.0.len() > Self::MAX_CURSOR_BYTES {
            return Err("a caret that isn't one");
        }
        Ok(())
    }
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
    /// The documents open on this device, replacing the last set, each at
    /// the edit it has: the edits after that come at once, then each one as
    /// it's made (`FromGateway::Edits`). At most `MAX_OPEN_DOCS`; those
    /// you may not see are left out (see `Opened`). A document already open
    /// keeps going from where it is; its `head` here is only read when it's
    /// new to the set.
    Docs { open: Vec<DocAt> },
    /// Others' carets in the documents open here may come
    /// (`FromGateway::Caret`). Sent once a connection's up: apps from
    /// before carets would take one as a broken message and hang up.
    HearCarets,
    /// Where my caret is in open document `doc` now; `None`: I've left its
    /// editor. Said again every `CARET_REFRESH_SECS` while it's there.
    Caret { doc: Uuid, caret: Option<Caret> },
}

/// What the gateway says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromGateway {
    /// The answer to `Subscribe`: the topics now being heard about. Those
    /// newly heard that changed in the `JOIN_WINDOW_MS` before follow as
    /// `Changed`, so a page that fetched just before subscribing needn't
    /// fetch again to be sure.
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
    /// The answer to `Docs`: the documents whose edits are now coming.
    Opened {
        docs: Vec<Uuid>,
    },
    /// Edits of an open document, in order, each once it's committed.
    Edits {
        board: Uuid,
        doc: Uuid,
        edits: Vec<SeqEdit>,
    },
    /// Part `part` (from 0) of `parts` of an edit too big to go in one
    /// message (more than `EDIT_CHUNK_BYTES`), sent between other messages
    /// so it holds none of them up. The parts of one edit come in order.
    EditChunk {
        board: Uuid,
        doc: Uuid,
        seq: i64,
        part: u32,
        parts: u32,
        bytes: Bytes,
    },
    /// An open document's edits can't come this way (folded into its
    /// snapshot since the edit the device has, or dropped while this
    /// connection was behind): fetch it as before, then they come again.
    Behind {
        board: Uuid,
        doc: Uuid,
    },
    /// Where `user`'s caret is in open document `doc` (`ToGateway::Caret`);
    /// `None`: they've left its editor. Only after `HearCarets`, never
    /// your own.
    Caret {
        board: Uuid,
        doc: Uuid,
        user: Uuid,
        caret: Option<Caret>,
    },
}

/// How often the client pings, and how long the gateway waits for one
/// before hanging up. The proxy in front closes a websocket that's been
/// quiet for a minute.
pub const PING_SECS: u32 = 25;
pub const TIMEOUT_SECS: u64 = 60;

/// The most topics one connection hears about at once.
pub const MAX_TOPICS: usize = 64;

/// How far back a newly heard topic's changes are told (`Subscribed`):
/// what a client fetched less long ago than this before subscribing is up
/// to date once it's heard, and only what's older is fetched again.
pub const JOIN_WINDOW_MS: u32 = 10_000;

/// The most documents one connection has open at once (`ToGateway::Docs`).
pub const MAX_OPEN_DOCS: usize = 64;

/// The most of an edit in one message; past it, `EditChunk`s.
pub const EDIT_CHUNK_BYTES: usize = 32 * 1024;

/// How often an editor says where its caret is while it hasn't moved, and
/// how long someone else's shows after the last word of it (a few missed,
/// or they went without saying).
pub const CARET_REFRESH_SECS: u32 = 15;
pub const CARET_SECS: u32 = 40;

/// How often a page fetches anyway while the gateway is connected: a safety
/// net, since an event can still go missing.
pub const SAFETY_POLL_MS: u32 = 60_000;
