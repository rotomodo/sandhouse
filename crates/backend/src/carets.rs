//! Where people's carets are in the documents they have open, for the
//! others who have them open (`ToGateway::Caret`, `FromGateway::Caret`).
//!
//! Said from the connection it comes in on to every server with
//! `pg_notify` (`db::carets::announce`), and passed on by each server's
//! bus to its connections with the document open (`bus::Notice::Caret`,
//! `doc_stream`). Never stored: a caret's only worth anything for the
//! moment, and editors say theirs again every `CARET_REFRESH_SECS`, so one
//! that goes missing costs nothing.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use models::gateway::Caret;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{db, doc_stream::DocStream, state::AppState};

/// The least time between one connection's carets in one document: typing
/// moves it on every key.
const MIN_GAP: Duration = Duration::from_millis(50);

/// What goes between servers: `user`'s caret in `doc`, or `None` once
/// they've left its editor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaretNotice {
    pub doc: Uuid,
    pub user: Uuid,
    pub caret: Option<Caret>,
}

/// One connection's carets: when it last said each, so they're taken back
/// when it goes.
pub struct Carets {
    me: Uuid,
    said: HashMap<Uuid, Instant>,
}

impl Carets {
    pub fn new(me: Uuid) -> Self {
        Carets { me, said: HashMap::new() }
    }

    /// My caret in `doc`, which the connection must have open (`docs`,
    /// which checked I may see it): told to the others there.
    pub async fn say(&mut self, state: &AppState, docs: &DocStream, doc: Uuid, caret: Option<Caret>) {
        if !docs.is_open(doc) || caret.as_ref().is_some_and(|caret| caret.validate().is_err()) {
            return;
        }
        if caret.is_some() {
            if self.said.get(&doc).is_some_and(|at| at.elapsed() < MIN_GAP) {
                return;
            }
            self.said.insert(doc, Instant::now());
        } else if self.said.remove(&doc).is_none() {
            return;
        }
        announce(state, CaretNotice { doc, user: self.me, caret }).await;
    }

    /// The connection's going: its carets go with it.
    pub async fn leave(&mut self, state: &AppState) {
        for (doc, _) in std::mem::take(&mut self.said) {
            announce(state, CaretNotice { doc, user: self.me, caret: None }).await;
        }
    }
}

/// Logged, not passed on: a caret that doesn't make it is said again soon.
async fn announce(state: &AppState, notice: CaretNotice) {
    let doc = notice.doc;
    let sent = match serde_json::to_string(&notice) {
        Ok(json) => db::carets::announce(&state.db, &json).await.map_err(|err| err.to_string()),
        Err(err) => Err(err.to_string()),
    };
    if let Err(err) = sent {
        tracing::warn!(%doc, "saying where a caret is: {err}");
    }
}
