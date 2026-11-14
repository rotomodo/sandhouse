//! Who has which board open, as the gateway knows it (`api::gateway`): a
//! connection that hears a board's side panel (`Topic::BoardNav`) has the
//! board open. That counts as active there (`db::boards::active`): noted as
//! it starts, again every `REFRESH` (so a server that stops without saying
//! times out, `ACTIVE_TIMEOUT_SECS`), and taken back once none of the
//! user's connections here has it open, so others see them leave at once.
//! Nothing polls for it; a page without the gateway counts by fetching
//! the side panel (`api::boards::board_nav`).

use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use uuid::Uuid;

use crate::{db, state::AppState};

/// How often a connection's open boards are noted again: well inside
/// `models::board::ACTIVE_TIMEOUT_SECS`, with a ping's wait on top.
pub const REFRESH: Duration = Duration::from_secs(60);

/// How many of each user's connections to this server have each board
/// open, so closing one of two tabs doesn't count them gone.
#[derive(Default)]
pub struct Presence {
    open: Mutex<HashMap<(Uuid, Uuid), usize>>,
}

/// The boards `topics` has open: those whose side panel it hears.
pub fn boards_in<'a>(topics: impl IntoIterator<Item = &'a models::gateway::Topic>) -> HashSet<Uuid> {
    topics
        .into_iter()
        .filter_map(|topic| match topic {
            models::gateway::Topic::BoardNav(board) => Some(*board),
            _ => None,
        })
        .collect()
}

/// One of `user`'s connections has `now` open in place of `before`: notes
/// the boards it opened, and takes back those that no connection of theirs
/// here has open any more. A failure is logged, not passed on: presence is
/// a nicety, and times out by itself.
pub async fn moved(state: &AppState, user: Uuid, before: &HashSet<Uuid>, now: &HashSet<Uuid>) {
    let opened: Vec<Uuid> = now.difference(before).copied().collect();
    let closed: Vec<Uuid> = before.difference(now).copied().collect();
    if opened.is_empty() && closed.is_empty() {
        return;
    }
    let gone: Vec<Uuid> = {
        let mut open = state.presence.open.lock().unwrap_or_else(PoisonError::into_inner);
        for board in &opened {
            *open.entry((user, *board)).or_default() += 1;
        }
        closed
            .into_iter()
            .filter(|board| match open.get_mut(&(user, *board)) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                _ => {
                    open.remove(&(user, *board));
                    true
                }
            })
            .collect()
    };
    if let Err(err) = db::boards::here(&state.db, user, &opened).await {
        tracing::warn!(%err, "couldn't note boards opened");
    }
    if let Err(err) = db::boards::gone(&state.db, user, &gone).await {
        tracing::warn!(%err, "couldn't note boards left");
    }
}

/// Notes again that `user` still has `boards` open (every `REFRESH`).
pub async fn still(state: &AppState, user: Uuid, boards: &HashSet<Uuid>) {
    let boards: Vec<Uuid> = boards.iter().copied().collect();
    if let Err(err) = db::boards::here(&state.db, user, &boards).await {
        tracing::warn!(%err, "couldn't note boards still open");
    }
}
