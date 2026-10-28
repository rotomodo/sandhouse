//! The gateway's websocket (see `models::gateway`): one per signed-in
//! client, saying when something it's showing has changed.

use dioxus::fullstack::{WebSocketOptions, Websocket};
use dioxus::prelude::*;

use models::gateway::{FromGateway, ToGateway};
#[cfg(feature = "server")]
use models::gateway::TIMEOUT_SECS;

#[cfg(feature = "server")]
use backend::{auth::session::CurrentUser, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;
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

/// One client's connection, until it closes or stops pinging.
#[cfg(feature = "server")]
async fn serve(state: AppState, me: Uuid, mut socket: TypedWebsocket<ToGateway, FromGateway>) {
    use std::{collections::HashSet, time::Duration};

    use backend::bus::Notice;
    use tokio::{sync::broadcast::error::RecvError, time::{Instant, sleep_until}};

    let mut notices = state.bus.subscribe();
    let mut topics = HashSet::new();
    let timeout = Duration::from_secs(TIMEOUT_SECS);
    let mut deadline = Instant::now() + timeout;
    loop {
        let reply = tokio::select! {
            msg = socket.recv() => {
                deadline = Instant::now() + timeout;
                match msg {
                    Ok(ToGateway::Subscribe { topics: wanted }) => {
                        let allowed = backend::gateway::allowed(&state, me, wanted).await;
                        topics = allowed.iter().copied().collect();
                        FromGateway::Subscribed { topics: allowed }
                    }
                    Ok(ToGateway::Ping) => FromGateway::Pong,
                    Err(_) => return,
                }
            }
            notice = notices.recv() => match notice {
                Ok(Notice::Changed(topic)) if topics.contains(&topic) => FromGateway::Changed { topic },
                Ok(Notice::Changed(_)) => continue,
                // Fell behind, or the bus may have missed some: start over.
                Ok(Notice::Resync) | Err(RecvError::Lagged(_)) => FromGateway::Resync,
                Err(RecvError::Closed) => return,
            },
            // Gone quiet: the browser's tab closed without saying so.
            () = sleep_until(deadline) => return,
        };
        if socket.send(reply).await.is_err() {
            return;
        }
    }
}
