//! Slide spaces: presentations, made together and presented. Any member can
//! look at them and present them; collaborators and up add, edit, rename
//! and copy them; editors and up trash, put back and delete them for good.
//!
//! Saves are of the whole presentation over the version they started from;
//! if someone saved in between, the save comes back with theirs to merge
//! with (`models::slides::SlideDoc::merge`) and try again.
//!
//! Presenting live goes over websockets (`present_live`, `follow_live`),
//! through `server::presenting`.

use dioxus::{
    fullstack::{FileStream, WebSocketOptions, Websocket},
    prelude::*,
};
use uuid::Uuid;

use crate::models::slides::{LiveSession, LiveToBrowser, LiveToServer, Presentation, PresentationSummary, Saved, SlideDoc, TrashedPresentation};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_in, ensure_member},
    models::{board::Permission, slides::validate_title, space::SpaceKind},
    server::{
        actions::{self, Actor},
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{Found, OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// A slide space's presentations, each with its first slide for a
/// thumbnail.
#[get("/api/boards/{board}/spaces/{space}/presentations", user: CurrentUser, state: Extension<AppState>)]
pub async fn slide_space(board: Uuid, space: Uuid) -> Result<Vec<PresentationSummary>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let found = db::spaces::find(&state.db, board, space).await.or_internal()?;
    let live = found.is_some_and(|(found, trashed_at)| found.kind == SpaceKind::Slides && trashed_at.is_none());
    live.or_not_found("no such slide space, or it's in the trash")?;
    db::presentations::list(&state.db, board, space).await.or_internal()
}

/// Adds a presentation to a slide space, after the others, starting with a
/// title slide, and returns its id. With no title, it's "Untitled
/// presentation".
#[post("/api/boards/{board}/spaces/{space}/presentations", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_presentation(board: Uuid, space: Uuid, title: String) -> Result<Uuid, HttpError> {
    let title = match title.trim() {
        "" => "Untitled presentation",
        typed => typed,
    };
    Ok(actions::slides::create(&Actor::app(&state, &user), board, space, title, &SlideDoc::starter()).await?)
}

/// A presentation, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/presentations/{presentation}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_presentation(board: Uuid, presentation: Uuid) -> Result<Presentation, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), None).await?;
    db::presentations::find(&state.db, board, presentation).await.found_or("no such presentation")
}

/// A presentation's version, so the editor can tell when someone else
/// saved.
#[get("/api/boards/{board}/presentations/{presentation}/version", user: CurrentUser, state: Extension<AppState>)]
pub async fn presentation_version(board: Uuid, presentation: Uuid) -> Result<i32, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), None).await?;
    db::presentations::version(&state.db, board, presentation).await.found_or("no such presentation")
}

/// Saves the slides over version `base`: `Saved::Saved` with the new
/// version, or `Saved::Behind` with someone else's newer one.
#[post("/api/boards/{board}/presentations/{presentation}", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_presentation(board: Uuid, presentation: Uuid, base: i32, doc: SlideDoc) -> Result<Saved, HttpError> {
    Ok(actions::slides::save(&Actor::app(&state, &user), board, presentation, base, &doc).await?)
}

#[post("/api/boards/{board}/presentations/{presentation}/rename", user: CurrentUser, state: Extension<AppState>)]
pub async fn rename_presentation(board: Uuid, presentation: Uuid, title: String) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(bad_request)?;
    db::presentations::rename(&state.db, board, presentation, title)
        .await
        .found_or("this presentation has been moved to the trash or deleted")
}

/// Copies a presentation, and returns the copy's id.
#[post("/api/boards/{board}/presentations/{presentation}/duplicate", user: CurrentUser, state: Extension<AppState>)]
pub async fn duplicate_presentation(board: Uuid, presentation: Uuid) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Edit)).await?;
    db::presentations::duplicate(&state.db, board, presentation, user.0.id)
        .await
        .found_or("this presentation has been moved to the trash or deleted")
}

/// Moves a presentation to the trash, ending it if it's being presented.
#[post("/api/boards/{board}/presentations/{presentation}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Delete)).await?;
    db::presentations::trash(&state.db, board, presentation, user.0.id)
        .await
        .found_or("no such presentation, or it's in the trash already")?;
    state.presenting.end(presentation);
    Ok(())
}

/// The presentations in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/presentations-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_presentations(board: Uuid) -> Result<Vec<TrashedPresentation>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::presentations::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/presentations/{presentation}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Delete)).await?;
    db::presentations::restore(&state.db, board, presentation).await.found_or("no such presentation in the trash")
}

#[post("/api/boards/{board}/presentations/{presentation}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_presentation(board: Uuid, presentation: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Delete)).await?;
    db::presentations::delete(&state.db, board, presentation).await.found_or("no such presentation in the trash")?;
    state.presenting.end(presentation);
    Ok(())
}

/// Uploads a picture to put on a slide, and returns its address, for the
/// slide's Markdown (`![](…)`). Kept and served like flash cards' pictures
/// (`api::study::upload_card_image`): redrawn, and only the board's members
/// can see it.
#[post("/api/boards/{board}/presentations/{presentation}/images", user: CurrentUser, state: Extension<AppState>)]
pub async fn upload_slide_image(board: Uuid, presentation: Uuid, file: FileStream) -> Result<String, HttpError> {
    use crate::{
        models::{
            post::POST_IMAGE_MAX_BYTES,
            study::{CARD_IMAGE_HOURLY_LIMIT, CARD_IMAGE_SIDE, card_image_url},
        },
        server::images::{self, Fit},
    };

    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), Some(Permission::Edit)).await?;
    let recent = db::study::card_images_last_hour(&state.db, user.0.id).await.or_internal()?;
    images::ensure_under_hourly_limit(recent, CARD_IMAGE_HOURLY_LIMIT)?;
    let image = images::accept(file, POST_IMAGE_MAX_BYTES, Fit::Within(CARD_IMAGE_SIDE)).await?;
    let id = db::study::save_card_image(&state.db, board, user.0.id, &image).await.or_internal()?;
    tracing::info!(board = %board, image_id = %id, bytes = image.data.len(), "slide picture uploaded");
    Ok(card_image_url(id))
}

/// What's being presented live on the board right now that you can see:
/// not presentations in someone else's private space.
#[get("/api/boards/{board}/presenting", user: CurrentUser, state: Extension<AppState>)]
pub async fn live_presentations(board: Uuid) -> Result<Vec<LiveSession>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let mut visible = Vec::new();
    for session in state.presenting.live(board) {
        let owner = db::spaces::private_to(&state.db, board, Holder::Presentation(session.presentation)).await.or_internal()?;
        if owner.is_none_or(|owner| owner == user.0.id) {
            visible.push(session);
        }
    }
    Ok(visible)
}

/// Presents a presentation live from `slide`: the board can follow along
/// (`follow_live`). Send `LiveToServer::Go` on every move, and ping every
/// `LIVE_PING_SECS`. It opens with `LiveToBrowser::Live`, or `Taken` if
/// someone else is presenting it; it ends when the websocket closes.
#[get("/api/boards/{board}/presentations/{presentation}/present?slide", user: CurrentUser, state: Extension<AppState>)]
pub async fn present_live(
    board: Uuid,
    presentation: Uuid,
    slide: Uuid,
    options: WebSocketOptions,
) -> Result<Websocket<LiveToServer, LiveToBrowser>, HttpError> {
    use crate::models::user::PublicUser;

    ensure_in(&state, board, user.0.id, Holder::Presentation(presentation), None).await?;
    let found = db::presentations::find(&state.db, board, presentation).await.found_or("no such presentation")?;
    found.trashed_at.is_none().or_bad_request("this presentation is in the trash")?;
    let me = PublicUser::new(user.0.id, user.0.username.clone(), user.0.avatar_url.clone());

    Ok(options.on_upgrade(move |mut socket| async move {
        use std::time::Duration;
        use tokio::time::{Instant, sleep_until};

        use crate::models::slides::LIVE_TIMEOUT_SECS;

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
#[get("/api/boards/{board}/presentations/{presentation}/follow", user: CurrentUser, state: Extension<AppState>)]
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

        use crate::models::slides::LIVE_TIMEOUT_SECS;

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
