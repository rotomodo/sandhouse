//! The gateway's websocket (see `models::gateway`): one per signed-in
//! client, saying when something it's showing has changed.

use dioxus::fullstack::{WebSocketOptions, Websocket};
use dioxus::prelude::*;

#[cfg(feature = "server")]
use models::gateway::TIMEOUT_SECS;
use models::gateway::{FromGateway, ToGateway};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{auth::session::CurrentUser, state::AppState};
#[cfg(feature = "server")]
use dioxus::fullstack::TypedWebsocket;
#[cfg(feature = "server")]
use uuid::Uuid;

/// Opens the gateway. Send `ToGateway::Subscribe` with what's on screen,
/// then `Ping` every `PING_SECS`; `FromGateway::Changed` says what to fetch
/// again. Signed-in users only.
#[get("/api/gateway", user: CurrentUser, state: Extension<AppState>)]
pub async fn connect(options: WebSocketOptions) -> Result<Websocket<ToGateway, FromGateway>, HttpError> {
    let me = user.0.id;
    Ok(options.on_upgrade(move |socket| serve(state.0, me, socket)))
}

/// One client's connection, until it closes or stops pinging. The boards
/// whose side panel it hears count as open (`backend::presence`) until
/// then.
#[cfg(feature = "server")]
async fn serve(state: AppState, me: Uuid, mut socket: TypedWebsocket<ToGateway, FromGateway>) {
    let mut open = std::collections::HashSet::new();
    let mut carets = backend::carets::Carets::new(me);
    talk(&state, me, &mut socket, &mut open, &mut carets).await;
    backend::presence::moved(&state, me, &open, &Default::default()).await;
    carets.leave(&state).await;
}

/// `serve`'s back and forth. Open documents' edits (`backend::doc_stream`)
/// go out one message at a time between the rest, so a big paste holds
/// nothing else up. Carets said here are noted in `carets`, to take back
/// when it ends.
#[cfg(feature = "server")]
async fn talk(
    state: &AppState,
    me: Uuid,
    socket: &mut TypedWebsocket<ToGateway, FromGateway>,
    open: &mut std::collections::HashSet<Uuid>,
    carets: &mut backend::carets::Carets,
) {
    use std::{collections::HashSet, time::Duration};

    use backend::{bus::Notice, doc_stream::DocStream, presence};
    use tokio::{
        sync::broadcast::error::RecvError,
        time::{Instant, sleep_until},
    };

    let mut notices = state.bus.subscribe();
    let mut docs = DocStream::new(state.clone(), me);
    let mut topics = HashSet::new();
    let timeout = Duration::from_secs(TIMEOUT_SECS);
    let mut deadline = Instant::now() + timeout;
    let mut noted = Instant::now();
    loop {
        let waiting = docs.has_outgoing();
        // What follows the reply: newly heard topics' recent changes.
        let mut then = Vec::new();
        let reply = tokio::select! {
            msg = socket.recv() => {
                deadline = Instant::now() + timeout;
                match msg {
                    Ok(ToGateway::Subscribe { topics: wanted }) => {
                        let allowed = backend::gateway::allowed(state, me, wanted, &topics).await;
                        let new: Vec<_> = allowed.iter().filter(|topic| !topics.contains(*topic)).copied().collect();
                        // What the client fetched just before it heard
                        // these may have missed a change: says which did.
                        then = state.bus.changed_within(&new).into_iter().map(|topic| FromGateway::Changed { topic }).collect();
                        topics = allowed.iter().copied().collect();
                        let boards = presence::boards_in(&topics);
                        presence::moved(state, me, open, &boards).await;
                        *open = boards;
                        FromGateway::Subscribed { topics: allowed }
                    }
                    Ok(ToGateway::Docs { open: docs_open }) => docs.set(docs_open).await,
                    Ok(ToGateway::HearCarets) => {
                        docs.hear_carets();
                        continue;
                    }
                    Ok(ToGateway::Caret { doc, caret }) => {
                        carets.say(state, &docs, doc, caret).await;
                        continue;
                    }
                    Ok(ToGateway::Ping) => {
                        if noted.elapsed() >= presence::REFRESH {
                            presence::still(state, me, open).await;
                            noted = Instant::now();
                        }
                        FromGateway::Pong
                    }
                    Err(_) => return,
                }
            }
            notice = notices.recv() => match notice {
                Ok(notice) => {
                    if !docs.heard(&notice).await {
                        FromGateway::Resync
                    } else {
                        match notice {
                            Notice::Changed(topic) if topics.contains(&topic) => FromGateway::Changed { topic },
                            Notice::Resync => FromGateway::Resync,
                            _ => continue,
                        }
                    }
                }
                // Fell behind, or the bus may have missed some: start over.
                Err(RecvError::Lagged(_)) => FromGateway::Resync,
                Err(RecvError::Closed) => return,
            },
            () = std::future::ready(()), if waiting => match docs.pop_outgoing() {
                Some(msg) => msg,
                None => continue,
            },
            // Gone quiet: the browser's tab closed without saying so.
            () = sleep_until(deadline) => return,
        };
        for msg in std::iter::once(reply).chain(then) {
            if socket.send(msg).await.is_err() {
                return;
            }
        }
    }
}
