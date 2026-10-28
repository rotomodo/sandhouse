//! The gateway's websocket (see `models::gateway`): one per signed-in
//! client, saying when something it's showing has changed.

use dioxus::fullstack::{WebSocketOptions, Websocket};
use dioxus::prelude::*;

use models::gateway::{FromGateway, ToGateway};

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

/// One client's connection, until it closes.
#[cfg(feature = "server")]
async fn serve(_state: AppState, _me: Uuid, mut socket: TypedWebsocket<ToGateway, FromGateway>) {
    while let Ok(msg) = socket.recv().await {
        let reply = match msg {
            ToGateway::Subscribe { .. } => FromGateway::Subscribed { topics: Vec::new() },
            ToGateway::Ping => FromGateway::Pong,
        };
        if socket.send(reply).await.is_err() {
            break;
        }
    }
}
