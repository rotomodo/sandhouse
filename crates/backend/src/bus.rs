//! Change notices between servers, for the gateway (`api::gateway`).
//!
//! Postgres triggers announce every change a client might be showing on the
//! `ant_changes` channel once its write commits (see the
//! `change_notices` migration). Each server keeps one connection listening
//! there and passes each notice to its own gateway connections through a
//! broadcast channel. So a message sent through one server reaches clients
//! connected to any other, with nothing but postgres in between.
//!
//! A notice can still go missing: the listening connection drops and comes
//! back, or a slow gateway connection falls behind the broadcast. Either way
//! the clients affected are told to `Resync`, which costs one fetch each.
//!
//! Documents' edits come on a channel of their own (`EDITS_CHANNEL`, the
//! `doc_edit_stream` migration), for the connections that have a document
//! open (docs/plans/doc-stream.md). The bus keeps which documents those
//! are on this server (`open_doc`, `close_doc`), passes on only their
//! edits, and reads an edit too big to come in its notice once, here,
//! for all of them.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use models::{collab::Bytes, gateway::Topic};
use serde::Deserialize;
use sqlx::{PgPool, postgres::PgListener};
use tokio::sync::broadcast;
use uuid::Uuid;

/// The postgres channel the triggers notify on.
pub const CHANNEL: &str = "ant_changes";
/// The postgres channel documents' edits are announced on.
pub const EDITS_CHANNEL: &str = "ant_doc_edits";

/// How many notices a gateway connection can fall behind by before it's
/// told to resync instead.
const BACKLOG: usize = 1024;
/// How long to wait before listening again after failing to.
const RETRY: Duration = Duration::from_secs(5);

/// What gateway connections hear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Changed(Topic),
    /// Notices may have been missed: everyone fetches everything again.
    Resync,
    /// Edit `seq` of document `doc`, which a connection here has open, once
    /// committed: read once for all of them.
    Edit {
        doc: Uuid,
        seq: i64,
        edit: Arc<[u8]>,
    },
    /// An edit of `doc` (open here) that couldn't be read: folded away
    /// already, or the read failed. Its connections fetch it as before.
    Missed {
        doc: Uuid,
    },
}

/// This server's end of the bus. Cheap to clone.
#[derive(Clone)]
pub struct Bus {
    tx: broadcast::Sender<Notice>,
    /// Whether the listener is connected and listening now.
    listening: Arc<AtomicBool>,
    /// The documents this server's connections have open, each with how
    /// many have it.
    open: Arc<Mutex<HashMap<Uuid, usize>>>,
}

impl Bus {
    /// Starts listening on `db`'s postgres, in the background, for good.
    /// Holds one of `db`'s connections for as long as it listens, so `db`
    /// must reach postgres itself, not PgBouncer (`Pools::direct`); an
    /// edit too big for its notice is read through `db` too.
    pub fn start(db: PgPool) -> Bus {
        let bus = Bus::default();
        tokio::spawn(listen(db, bus.clone()));
        bus
    }

    /// A connection here opened `doc`: its edits are passed on.
    pub fn open_doc(&self, doc: Uuid) {
        *self.open.lock().expect("not poisoned").entry(doc).or_default() += 1;
    }

    /// A connection here closed `doc` (or went): once none has it, its
    /// edits aren't passed on.
    pub fn close_doc(&self, doc: Uuid) {
        let mut open = self.open.lock().expect("not poisoned");
        if let Some(count) = open.get_mut(&doc) {
            *count -= 1;
            if *count == 0 {
                open.remove(&doc);
            }
        }
    }

    /// Whether a connection here has `doc` open.
    pub fn is_open(&self, doc: Uuid) -> bool {
        self.open.lock().expect("not poisoned").contains_key(&doc)
    }

    /// Whether notices are coming in: the listening connection is up, or
    /// reconnecting after a drop (`/isalive`). Never, for a bus that wasn't
    /// `start`ed.
    pub fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    /// What gateway connections read from.
    pub fn subscribe(&self) -> broadcast::Receiver<Notice> {
        self.tx.subscribe()
    }

    /// Passes `notice` to this server's gateway connections, as the
    /// listener does (and tests can).
    pub fn send(&self, notice: Notice) {
        // No receivers just means no one's connected.
        let _ = self.tx.send(notice);
    }
}

/// A bus that hears nothing until something calls `send`: for tests, and
/// for building an `AppState` without a database.
impl Default for Bus {
    fn default() -> Self {
        Bus { tx: broadcast::channel(BACKLOG).0, listening: Default::default(), open: Default::default() }
    }
}

async fn listen(db: PgPool, bus: Bus) {
    loop {
        match PgListener::connect_with(&db).await {
            Ok(mut listener) => match listener.listen_all([CHANNEL, EDITS_CHANNEL]).await {
                Ok(()) => {
                    tracing::info!("listening for change notices");
                    // Anything sent while not listening is lost.
                    bus.send(Notice::Resync);
                    bus.listening.store(true, Ordering::Relaxed);
                    relay(&mut listener, &db, &bus).await;
                    bus.listening.store(false, Ordering::Relaxed);
                }
                Err(err) => tracing::warn!("listening for change notices: {err}"),
            },
            Err(err) => tracing::warn!("connecting to listen for change notices: {err}"),
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Passes notices on until the listener fails for good. One at a time, so
/// a document's edits go on in the order they committed, even when one has
/// to be read first.
async fn relay(listener: &mut PgListener, db: &PgPool, bus: &Bus) {
    loop {
        match listener.try_recv().await {
            Ok(Some(notification)) if notification.channel() == EDITS_CHANNEL => {
                match serde_json::from_str::<EditNotice>(notification.payload()) {
                    Ok(edit) => {
                        if let Some(notice) = edit_notice(db, bus, edit).await {
                            bus.send(notice);
                        }
                    }
                    Err(err) => tracing::warn!("an edit notice that isn't one: {err}"),
                }
            }
            Ok(Some(notification)) => match serde_json::from_str::<Topic>(notification.payload()) {
                Ok(topic) => bus.send(Notice::Changed(topic)),
                Err(err) => {
                    tracing::warn!(payload = notification.payload(), "a change notice that isn't a topic: {err}")
                }
            },
            // The connection dropped; the next try_recv connects again and
            // listens again, but what was sent meanwhile is gone.
            Ok(None) => {
                tracing::warn!("lost the change notices' connection; reconnecting");
                bus.send(Notice::Resync);
            }
            Err(err) => {
                tracing::warn!("receiving change notices: {err}");
                bus.send(Notice::Resync);
                return;
            }
        }
    }
}

/// What the `doc_edit_stream` trigger says: the edit itself, in base64,
/// when it fit.
#[derive(Deserialize)]
struct EditNotice {
    doc: Uuid,
    seq: i64,
    edit: Option<String>,
}

/// The notice for the connections here, if any has the document open: the
/// edit from its notice, or read once if it didn't fit.
async fn edit_notice(db: &PgPool, bus: &Bus, notice: EditNotice) -> Option<Notice> {
    let EditNotice { doc, seq, edit } = notice;
    if !bus.is_open(doc) {
        return None;
    }
    let edit = match edit {
        Some(text) => Bytes::from_base64(&text).map(|bytes| bytes.0),
        None => match crate::db::space_docs::edit(db, doc, seq).await {
            Ok(edit) => edit,
            Err(err) => {
                tracing::warn!(%doc, seq, "reading an edit to pass on: {err}");
                None
            }
        },
    };
    Some(match edit {
        Some(edit) => Notice::Edit { doc, seq, edit: edit.into() },
        None => Notice::Missed { doc },
    })
}
