//! Slide spaces: presentations, made together on the device (`api::sync`)
//! and presented; here, what the server does with them: copying, the
//! trash, pictures and presenting. Any member can look at them and present
//! them; collaborators and up copy them; editors and up trash, put back
//! and delete them for good.
//!
//! Presenting live goes over websockets (`present_live`, `follow_live`),
//! through `backend::presenting`.

use dioxus::{
    fullstack::{FileStream, WebSocketOptions, Websocket},
    prelude::*,
};
use uuid::Uuid;

use models::slides::{LiveSession, LiveToBrowser, LiveToServer, TrashedPresentation};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};

/// Copies a presentation, and returns the copy's id.
#[post("/api/boards/{board}/presentations/{presentation}/duplicate", user: BoardUser, state: Extension<AppState>)]
pub async fn duplicate_presentation(board: Uuid, presentation: Uuid) -> Result<Uuid, HttpError> {
    Ok(actions::slides::duplicate(&Actor::app(&state, &user), board, presentation).await?)
}

/// Moves a presentation to the trash, ending it if it's being presented.
#[post("/api/boards/{board}/presentations/{presentation}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    Ok(actions::slides::trash(&Actor::app(&state, &user), board, presentation).await?)
}

/// The presentations in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/presentations-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_presentations(board: Uuid) -> Result<Vec<TrashedPresentation>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::presentations::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/presentations/{presentation}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    Ok(actions::slides::restore(&Actor::app(&state, &user), board, presentation).await?)
}

#[post("/api/boards/{board}/presentations/{presentation}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    actions::slides::delete(&Actor::app(&state, &user), board, presentation).await?;
    state.presenting.end(presentation);
    Ok(())
}

/// Uploads a picture to put on a slide, and returns its address, for the
/// slide's Markdown (`![](…)`). Kept and served like flash cards' pictures
/// (`api::study::upload_card_image`): redrawn, and only the board's members
/// can see it.
#[post("/api/boards/{board}/presentations/{presentation}/images", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_slide_image(board: Uuid, presentation: Uuid, file: FileStream) -> Result<String, HttpError> {
    let upload = backend::images::read_upload(file, models::post::POST_IMAGE_MAX_BYTES).await?;
    Ok(actions::images::upload(&Actor::app(&state, &user), board, Holder::Presentation(presentation), upload).await?)
}

/// What's being presented live on the board right now that you can see:
/// not presentations in someone else's private space, or a members-only
/// one you're not on.
#[get("/api/boards/{board}/presenting", user: BoardUser, state: Extension<AppState>)]
pub async fn live_presentations(board: Uuid) -> Result<Vec<LiveSession>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let mut visible = Vec::new();
    for session in state.presenting.live(board) {
        let sight = db::spaces::sight(&state.db, board, Holder::Presentation(session.presentation), user.0.id)
            .await
            .or_internal()?;
        if sight != db::spaces::Sight::Hidden {
            visible.push(session);
        }
    }
    Ok(visible)
}

/// Presents a presentation live from `slide`: the board can follow along
/// (`follow_live`). Send `LiveToServer::Go` on every move, and ping every
/// `LIVE_PING_SECS`. It opens with `LiveToBrowser::Live`, or `Taken` if
/// someone else is presenting it; it ends when the websocket closes.
#[get("/api/boards/{board}/presentations/{presentation}/present?slide", user: BoardUser, state: Extension<AppState>)]
pub async fn present_live(
    board: Uuid,
    presentation: Uuid,
    slide: Uuid,
    options: WebSocketOptions,
) -> Result<Websocket<LiveToServer, LiveToBrowser>, HttpError> {
    use models::user::PublicUser;

    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), None).await?;
    let found = db::space_docs::read(&state.db, board, presentation).await.found_or("no such presentation")?;
    found.live.or_bad_request("this presentation is in the trash")?;
    let me = PublicUser::new(user.0.id, user.0.username.clone(), user.0.avatar_url.clone());

    Ok(options.on_upgrade(move |mut socket| async move {
        use std::time::Duration;
        use tokio::time::{Instant, sleep_until};

        use models::slides::LIVE_TIMEOUT_SECS;

        let hub = state.presenting.clone();
        let mut joined = match hub.start(board, presentation, me.clone(), slide) {
            Ok(joined) => joined,
            Err(presenter) => {
                let _ = socket.send(LiveToBrowser::Taken { presenter }).await;
                return;
            }
        };
        let timeout = Duration::from_secs(LIVE_TIMEOUT_SECS);
        let mut deadline = Instant::now() + timeout;
        let mut open = socket.send(LiveToBrowser::Live { presenter: me.clone(), slide }).await.is_ok();
        while open {
            tokio::select! {
                msg = socket.recv() => {
                    deadline = Instant::now() + timeout;
                    match msg {
                        Ok(LiveToServer::Go { slide }) => hub.go(presentation, joined.id, slide),
                        Ok(LiveToServer::Ping) => {
                            // Still on the board, and still allowed in?
                            let still = ensure_in(&state, board, me.id, Holder::Presentation(presentation), None).await.is_ok();
                            open = still && socket.send(LiveToBrowser::Pong).await.is_ok();
                        }
                        Err(_) => open = false,
                    }
                }
                out = joined.rx.recv() => match out {
                    Some(msg) => {
                        let last = matches!(msg, LiveToBrowser::Replaced | LiveToBrowser::Ended);
                        open = socket.send(msg).await.is_ok() && !last;
                    }
                    None => open = false,
                },
                _ = sleep_until(deadline) => open = false,
            }
        }
        hub.stop(presentation, joined.id);
    }))
}

/// Follows a live presentation: it opens with `LiveToBrowser::Live` (who's
/// presenting and their slide), or `NotLive`; then `Slide` on every move,
/// and `Ended` when they stop. Ping it every `LIVE_PING_SECS`.
#[get("/api/boards/{board}/presentations/{presentation}/follow", user: BoardUser, state: Extension<AppState>)]
pub async fn follow_live(
    board: Uuid,
    presentation: Uuid,
    options: WebSocketOptions,
) -> Result<Websocket<LiveToServer, LiveToBrowser>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), None).await?;
    let me = user.0.id;

    Ok(options.on_upgrade(move |mut socket| async move {
        use std::time::Duration;
        use tokio::time::{Instant, sleep_until};

        use models::slides::LIVE_TIMEOUT_SECS;

        let hub = state.presenting.clone();
        let Some(mut following) = hub.follow(presentation) else {
            let _ = socket.send(LiveToBrowser::NotLive).await;
            return;
        };
        let timeout = Duration::from_secs(LIVE_TIMEOUT_SECS);
        let mut deadline = Instant::now() + timeout;
        let hello = LiveToBrowser::Live { presenter: following.presenter.clone(), slide: following.slide };
        let mut open = socket.send(hello).await.is_ok();
        while open {
            tokio::select! {
                msg = socket.recv() => {
                    deadline = Instant::now() + timeout;
                    match msg {
                        // Only the presenter moves it.
                        Ok(LiveToServer::Go { .. }) => {}
                        Ok(LiveToServer::Ping) => {
                            let still = ensure_in(&state, board, me, Holder::Presentation(presentation), None).await.is_ok();
                            open = still && socket.send(LiveToBrowser::Pong).await.is_ok();
                        }
                        Err(_) => open = false,
                    }
                }
                out = following.joined.rx.recv() => match out {
                    Some(msg) => {
                        let last = msg == LiveToBrowser::Ended;
                        open = socket.send(msg).await.is_ok() && !last;
                    }
                    None => open = false,
                },
                _ = sleep_until(deadline) => open = false,
            }
        }
        hub.unfollow(presentation, following.joined.id);
    }))
}
