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

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use models::gateway::Topic;
use sqlx::{PgPool, postgres::PgListener};
use tokio::sync::broadcast;

/// The postgres channel the triggers notify on.
pub const CHANNEL: &str = "ant_changes";

/// How many notices a gateway connection can fall behind by before it's
/// told to resync instead.
const BACKLOG: usize = 1024;
/// How long to wait before listening again after failing to.
const RETRY: Duration = Duration::from_secs(5);

/// What gateway connections hear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Changed(Topic),
    /// Notices may have been missed: everyone fetches everything again.
    Resync,
}

/// This server's end of the bus. Cheap to clone.
#[derive(Clone)]
pub struct Bus {
    tx: broadcast::Sender<Notice>,
    /// Whether the listener is connected and listening now.
    listening: Arc<AtomicBool>,
}

impl Bus {
    /// Starts listening on `db`'s postgres, in the background, for good.
    /// Holds one of `db`'s connections for as long as it listens, so `db`
    /// must reach postgres itself, not PgBouncer (`Pools::direct`).
    pub fn start(db: PgPool) -> Bus {
        let bus = Bus::default();
        tokio::spawn(listen(db, bus.tx.clone(), bus.listening.clone()));
        bus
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
        Bus { tx: broadcast::channel(BACKLOG).0, listening: Default::default() }
    }
}

async fn listen(db: PgPool, tx: broadcast::Sender<Notice>, listening: Arc<AtomicBool>) {
    loop {
        match PgListener::connect_with(&db).await {
            Ok(mut listener) => match listener.listen(CHANNEL).await {
                Ok(()) => {
                    tracing::info!("listening for change notices");
                    // Anything sent while not listening is lost.
                    let _ = tx.send(Notice::Resync);
                    listening.store(true, Ordering::Relaxed);
                    relay(&mut listener, &tx).await;
                    listening.store(false, Ordering::Relaxed);
                }
                Err(err) => tracing::warn!("listening for change notices: {err}"),
            },
            Err(err) => tracing::warn!("connecting to listen for change notices: {err}"),
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Passes notices on until the listener fails for good.
async fn relay(listener: &mut PgListener, tx: &broadcast::Sender<Notice>) {
    loop {
        match listener.try_recv().await {
            Ok(Some(notification)) => match serde_json::from_str::<Topic>(notification.payload()) {
                Ok(topic) => {
                    let _ = tx.send(Notice::Changed(topic));
                }
                Err(err) => tracing::warn!(payload = notification.payload(), "a change notice that isn't a topic: {err}"),
            },
            // The connection dropped; the next try_recv connects again and
            // listens again, but what was sent meanwhile is gone.
            Ok(None) => {
                tracing::warn!("lost the change notices' connection; reconnecting");
                let _ = tx.send(Notice::Resync);
            }
            Err(err) => {
                tracing::warn!("receiving change notices: {err}");
                let _ = tx.send(Notice::Resync);
                return;
            }
        }
    }
}
