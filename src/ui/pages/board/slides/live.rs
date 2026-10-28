//! Presenting live, and following along, over the websockets in
//! `api::slides` (`present_live`, `follow_live`). Either reconnects a few
//! times if it drops, then gives up and says so.
//!
//! Presenting runs as a coroutine that waits to be told to start
//! (`LiveCmd::Start`), then sends every move (`LiveCmd::Go`). Following runs
//! for as long as the page is open, and puts the presenter's slide in a
//! signal for the stage to jump to.

use chrono::Utc;
use dioxus::{fullstack::WebSocketOptions, prelude::*};
use futures_util::{FutureExt, StreamExt, select};
use uuid::Uuid;

use crate::{
    api,
    models::{
        slides::{LIVE_PING_SECS, LiveToBrowser, LiveToServer},
        user::PublicUser,
    },
    ui::sleep,
};

/// Tries at a live websocket before giving up, after it drops.
const RECONNECT_TRIES: u32 = 5;

/// What `following` ends with when the presenter stopped, rather than
/// never having started.
const ENDED: &str = "ended";

/// How presenting live is going.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LiveStatus {
    Off,
    Connecting,
    Live { following: u32 },
    /// It stopped, or never started, for this reason.
    Stopped(String),
}

pub(super) enum LiveCmd {
    Start,
    Stop,
    /// The presenter is on this slide now; ignored unless live.
    Go(Uuid),
}

/// How one websocket ended.
enum Outcome {
    /// You stopped it.
    Stop,
    /// The server ended it, for this reason.
    Over(String),
    /// It dropped; `live` if it had got as far as starting.
    Lost { live: bool },
}

/// Presenting live: a coroutine to send `LiveCmd`s to, and how it's going.
/// `current` is the slide on screen, where it starts from.
pub(super) fn use_presenting(board: Uuid, presentation: Uuid, current: Memo<Option<Uuid>>) -> (Coroutine<LiveCmd>, Signal<LiveStatus>) {
    let status = use_signal(|| LiveStatus::Off);
    let live = use_coroutine(move |rx: UnboundedReceiver<LiveCmd>| run_presenting(board, presentation, current, status, rx));
    (live, status)
}

async fn run_presenting(
    board: Uuid,
    presentation: Uuid,
    current: Memo<Option<Uuid>>,
    mut status: Signal<LiveStatus>,
    mut rx: UnboundedReceiver<LiveCmd>,
) {
    loop {
        match rx.next().await {
            Some(LiveCmd::Start) => {}
            Some(_) => continue,
            None => return,
        }
        let mut tries = 0;
        loop {
            status.set(LiveStatus::Connecting);
            let Some(slide) = *current.peek() else {
                status.set(LiveStatus::Off);
                break;
            };
            let outcome = match api::slides::present_live(board, presentation, slide, WebSocketOptions::new()).await {
                Ok(socket) => presenting(&socket, slide, current, status, &mut rx).await,
                Err(_) => Outcome::Lost { live: false },
            };
            match outcome {
                Outcome::Stop => {
                    status.set(LiveStatus::Off);
                    break;
                }
                Outcome::Over(why) => {
                    status.set(LiveStatus::Stopped(why));
                    break;
                }
                Outcome::Lost { live } => {
                    tries = if live { 1 } else { tries + 1 };
                    if tries > RECONNECT_TRIES {
                        status.set(LiveStatus::Stopped("Lost the connection, so it stopped".into()));
                        break;
                    }
                    // Back off a little more each time, unless you stop.
                    let stopped = select! {
                        cmd = rx.next() => matches!(cmd, Some(LiveCmd::Stop) | None),
                        _ = sleep(1_000 * tries).fuse() => false,
                    };
                    if stopped {
                        status.set(LiveStatus::Off);
                        break;
                    }
                }
            }
        }
    }
}

/// One presenting websocket, until it ends.
async fn presenting(
    socket: &dioxus::fullstack::Websocket<LiveToServer, LiveToBrowser>,
    started_on: Uuid,
    current: Memo<Option<Uuid>>,
    mut status: Signal<LiveStatus>,
    rx: &mut UnboundedReceiver<LiveCmd>,
) -> Outcome {
    let mut live = false;
    let ping_ms = i64::from(LIVE_PING_SECS) * 1000;
    let mut next_ping = Utc::now().timestamp_millis() + ping_ms;
    loop {
        let wait = (next_ping - Utc::now().timestamp_millis()).clamp(0, ping_ms) as u32;
        select! {
            cmd = rx.next() => match cmd {
                Some(LiveCmd::Go(slide)) if live => {
                    if socket.send(LiveToServer::Go { slide }).await.is_err() {
                        return Outcome::Lost { live };
                    }
                }
                Some(LiveCmd::Go(_) | LiveCmd::Start) => {}
                Some(LiveCmd::Stop) | None => return Outcome::Stop,
            },
            msg = socket.recv().fuse() => match msg {
                Ok(LiveToBrowser::Live { .. }) => {
                    live = true;
                    status.set(LiveStatus::Live { following: 0 });
                    // Moved on while it was connecting.
                    if let Some(slide) = *current.peek()
                        && slide != started_on
                    {
                        let _ = socket.send(LiveToServer::Go { slide }).await;
                    }
                }
                Ok(LiveToBrowser::Following { count }) => {
                    if live {
                        status.set(LiveStatus::Live { following: count });
                    }
                }
                Ok(LiveToBrowser::Taken { presenter }) => {
                    return Outcome::Over(format!("{} is presenting it already", presenter.display_name()));
                }
                Ok(LiveToBrowser::Replaced) => return Outcome::Over("You're presenting it live from another window now".into()),
                Ok(LiveToBrowser::Ended) => return Outcome::Over("It was moved to the trash, so it stopped".into()),
                Ok(LiveToBrowser::Slide { .. } | LiveToBrowser::NotLive | LiveToBrowser::Pong) => {}
                Err(_) => return Outcome::Lost { live },
            },
            _ = sleep(wait).fuse() => {
                next_ping = Utc::now().timestamp_millis() + ping_ms;
                if socket.send(LiveToServer::Ping).await.is_err() {
                    return Outcome::Lost { live };
                }
            }
        }
    }
}

/// How following along is going.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FollowStatus {
    Connecting,
    Live { presenter: PublicUser },
    /// Nobody's presenting it (any more, if `ended`).
    NotLive { ended: bool },
    Lost,
}

/// Follows the presentation for as long as the page is open: how it's
/// going, and the presenter's slide.
pub(super) fn use_following(board: Uuid, presentation: Uuid) -> (Signal<FollowStatus>, Signal<Option<Uuid>>) {
    let status = use_signal(|| FollowStatus::Connecting);
    let slide = use_signal(|| None::<Uuid>);
    use_future(move || run_following(board, presentation, status, slide));
    (status, slide)
}

async fn run_following(board: Uuid, presentation: Uuid, mut status: Signal<FollowStatus>, slide: Signal<Option<Uuid>>) {
    let mut tries = 0;
    loop {
        let outcome = match api::slides::follow_live(board, presentation, WebSocketOptions::new()).await {
            Ok(socket) => following(&socket, status, slide).await,
            Err(_) => Outcome::Lost { live: false },
        };
        match outcome {
            Outcome::Stop => return,
            Outcome::Over(why) => {
                status.set(FollowStatus::NotLive { ended: why == ENDED });
                return;
            }
            Outcome::Lost { live } => {
                tries = if live { 1 } else { tries + 1 };
                if tries > RECONNECT_TRIES {
                    status.set(FollowStatus::Lost);
                    return;
                }
                sleep(1_000 * tries).await;
            }
        }
    }
}

/// One following websocket, until it ends.
async fn following(
    socket: &dioxus::fullstack::Websocket<LiveToServer, LiveToBrowser>,
    mut status: Signal<FollowStatus>,
    mut slide: Signal<Option<Uuid>>,
) -> Outcome {
    let mut live = false;
    let ping_ms = i64::from(LIVE_PING_SECS) * 1000;
    let mut next_ping = Utc::now().timestamp_millis() + ping_ms;
    loop {
        let wait = (next_ping - Utc::now().timestamp_millis()).clamp(0, ping_ms) as u32;
        select! {
            msg = socket.recv().fuse() => match msg {
                Ok(LiveToBrowser::Live { presenter, slide: on }) => {
                    live = true;
                    status.set(FollowStatus::Live { presenter });
                    slide.set(Some(on));
                }
                Ok(LiveToBrowser::Slide { slide: on }) => slide.set(Some(on)),
                Ok(LiveToBrowser::NotLive) => return Outcome::Over(String::new()),
                Ok(LiveToBrowser::Ended) => return Outcome::Over(ENDED.into()),
                Ok(_) => {}
                Err(_) => return Outcome::Lost { live },
            },
            _ = sleep(wait).fuse() => {
                next_ping = Utc::now().timestamp_millis() + ping_ms;
                if socket.send(LiveToServer::Ping).await.is_err() {
                    return Outcome::Lost { live };
                }
            }
        }
    }
}
