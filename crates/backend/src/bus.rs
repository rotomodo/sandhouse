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
//! The bus also remembers which topics changed in the last
//! `JOIN_WINDOW_MS` (`changed_within`), so a connection subscribing to one
//! can say whether what the client fetched just before is still current.
//!
//! Where people's carets are comes on another (`CARETS_CHANNEL`,
//! `carets`), passed on, like edits, only for documents open here.
//!
//! Documents' edits come on a channel of their own (`EDITS_CHANNEL`, the
//! `doc_edit_stream` migration), for the connections that have a document
//! open (docs/plans/doc-stream.md). The bus keeps which documents those
//! are on this server (`open_doc`, `close_doc`), passes on only their
//! edits, and reads an edit too big to come in its notice once, here,
//! for all of them.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use models::{
    collab::Bytes,
    gateway::{JOIN_WINDOW_MS, Topic},
};
use serde::Deserialize;
use sqlx::{PgPool, postgres::PgListener};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::{carets::CaretNotice, locks::MutexExt};

/// The postgres channel the triggers notify on.
pub const CHANNEL: &str = "ant_changes";
/// The postgres channel documents' edits are announced on.
pub const EDITS_CHANNEL: &str = "ant_doc_edits";
/// The postgres channel carets are said on (`carets`).
pub const CARETS_CHANNEL: &str = "ant_carets";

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
    /// Someone's caret in a document a connection here has open.
    Caret(Arc<CaretNotice>),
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
    /// The topics that changed lately, for `changed_within`.
    recent: Arc<Mutex<Recent>>,
}

/// The topics that changed in the last `JOIN_WINDOW_MS`, oldest first, at
/// most `MAX_RECENT`; and the last time some of the window may have gone
/// unheard: one still in it had to go to keep to that size, or the
/// listener (re)started, missing what came before.
#[derive(Default)]
struct Recent {
    changes: VecDeque<(Instant, Topic)>,
    unsure: Option<Instant>,
}

impl Recent {
    fn add(&mut self, topic: Topic, now: Instant) {
        self.forget_old(now);
        if self.changes.len() == MAX_RECENT {
            self.changes.pop_front();
            self.unsure = Some(now);
        }
        self.changes.push_back((now, topic));
    }

    /// Some of the window may have gone unheard, as of `now`.
    fn unsure(&mut self, now: Instant) {
        self.unsure = Some(now);
    }

    /// Those of `topics` that changed in the window: all of them, when some
    /// of it may have gone unheard.
    fn within(&mut self, topics: &[Topic], now: Instant) -> Vec<Topic> {
        self.forget_old(now);
        if self.unsure.is_some() {
            return topics.to_vec();
        }
        let changed: HashSet<Topic> = self.changes.iter().map(|(_, topic)| *topic).collect();
        topics.iter().filter(|topic| changed.contains(topic)).copied().collect()
    }

    fn forget_old(&mut self, now: Instant) {
        let window = Duration::from_millis(u64::from(JOIN_WINDOW_MS));
        let old = |at: &Instant| now.duration_since(*at) > window;
        while self.changes.front().is_some_and(|(at, _)| old(at)) {
            self.changes.pop_front();
        }
        if self.unsure.as_ref().is_some_and(old) {
            self.unsure = None;
        }
    }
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
        *self.open.locked().entry(doc).or_default() += 1;
    }

    /// A connection here closed `doc` (or went): once none has it, its
    /// edits aren't passed on.
    pub fn close_doc(&self, doc: Uuid) {
        let mut open = self.open.locked();
        if let Some(count) = open.get_mut(&doc) {
            *count -= 1;
            if *count == 0 {
                open.remove(&doc);
            }
        }
    }

    /// Whether a connection here has `doc` open.
    pub fn is_open(&self, doc: Uuid) -> bool {
        self.open.locked().contains_key(&doc)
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
        if let Notice::Changed(topic) = notice {
            self.recent.locked().add(topic, Instant::now());
        }
        // No receivers just means no one's connected.
        let _ = self.tx.send(notice);
    }

    /// Some notices may have been missed (the listener (re)starting): until
    /// the window's passed, `changed_within` counts everything as changed.
    fn unsure(&self) {
        self.recent.locked().unsure(Instant::now());
    }

    /// Those of `topics` that changed in the last `JOIN_WINDOW_MS`: all of
    /// them while this server can't be sure it heard all of that (it's just
    /// started listening, or had to forget some to keep to `MAX_RECENT`).
    pub fn changed_within(&self, topics: &[Topic]) -> Vec<Topic> {
        self.recent.locked().within(topics, Instant::now())
    }
}

/// A bus that hears nothing until something calls `send`: for tests, and
/// for building an `AppState` without a database.
impl Default for Bus {
    fn default() -> Self {
        Bus {
            tx: broadcast::channel(BACKLOG).0,
            listening: Default::default(),
            open: Default::default(),
            recent: Default::default(),
        }
    }
}

/// The most changes `changed_within` remembers (a few MB): past it, the
/// oldest go, and until the window's gone by every topic counts as changed.
const MAX_RECENT: usize = 50_000;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_topic_counts_as_changed_for_the_window_after() {
        let mut recent = Recent::default();
        let (a, b) = (Topic::Space(Uuid::new_v4()), Topic::Space(Uuid::new_v4()));
        let start = Instant::now();
        recent.add(a, start);
        assert_eq!(recent.within(&[a, b], start), [a]);
        let later = start + Duration::from_millis(u64::from(JOIN_WINDOW_MS) + 1);
        assert!(recent.within(&[a, b], later).is_empty());
    }

    #[test]
    fn just_listening_everything_counts_as_changed_until_the_window_passes() {
        let mut recent = Recent::default();
        let start = Instant::now();
        recent.unsure(start);
        let quiet = Topic::Space(Uuid::new_v4());
        assert_eq!(recent.within(&[quiet], start), [quiet]);
        let later = start + Duration::from_millis(u64::from(JOIN_WINDOW_MS) + 1);
        assert!(recent.within(&[quiet], later).is_empty());
    }

    #[test]
    fn past_its_size_everything_counts_as_changed_until_the_window_passes() {
        let mut recent = Recent::default();
        let start = Instant::now();
        for _ in 0..=MAX_RECENT {
            recent.add(Topic::Space(Uuid::new_v4()), start);
        }
        let quiet = Topic::Space(Uuid::new_v4());
        assert_eq!(recent.within(&[quiet], start), [quiet]);
        let later = start + Duration::from_millis(u64::from(JOIN_WINDOW_MS) + 1);
        assert!(recent.within(&[quiet], later).is_empty());
    }
}

async fn listen(db: PgPool, bus: Bus) {
    loop {
        match PgListener::connect_with(&db).await {
            Ok(mut listener) => match listener.listen_all([CHANNEL, EDITS_CHANNEL, CARETS_CHANNEL]).await {
                Ok(()) => {
                    tracing::info!("listening for change notices");
                    // Anything sent while not listening is lost.
                    bus.unsure();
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
            Ok(Some(notification)) if notification.channel() == CARETS_CHANNEL => {
                match serde_json::from_str::<CaretNotice>(notification.payload()) {
                    Ok(caret) if bus.is_open(caret.doc) => bus.send(Notice::Caret(Arc::new(caret))),
                    Ok(_) => {}
                    Err(err) => tracing::warn!("a caret notice that isn't one: {err}"),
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
                bus.unsure();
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
