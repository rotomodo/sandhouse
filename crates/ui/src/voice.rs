//! Being in a voice channel, and the call in it: talking, and showing your
//! screen, to everyone else in the channel.
//!
//! It's held by the shell (see `ui::shell`), not the channel's page, so you
//! stay in while you move around the app, as in Discord: the board's side
//! panel shows where you are, with Mute and Leave.
//!
//! Two halves:
//!
//! - **Being in the channel**, which the board sees: joining
//!   (`api::channels::join_voice`), then checking in every few seconds
//!   (`voice_heartbeat`); close the tab and you drop out once the server
//!   stops hearing from it (`VOICE_TIMEOUT_SECS`). Reloading the page drops
//!   you too, as it would a call.
//! - **The call**: a coroutine (`run_calls`) holds the call's websocket
//!   (`api::channels::voice_call`) and the browser's WebRTC engine
//!   (`voice.js`, on `window.shVoice`), and passes what each says to the
//!   other. Audio and screens go browser to browser; the websocket only
//!   carries what the browsers need to find each other, and who's muted or
//!   sharing. If it drops, it reconnects a few times before giving up.

use std::collections::HashMap;

use chrono::Utc;
use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    fullstack::{WebSocketOptions, Websocket},
    prelude::*,
};
use futures_util::{FutureExt, StreamExt, select};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::voice::{CallPeer, IceServer, PING_SECS, ToBrowser, ToServer};
use crate::{error_text, sleep};

/// How often the browser checks in while in a voice channel, in
/// milliseconds; well inside `VOICE_TIMEOUT_SECS`.
const HEARTBEAT_MS: u32 = 10_000;

/// Tries at the call's websocket before giving up, after it drops.
const RECONNECT_TRIES: u32 = 5;

/// The browser's WebRTC engine, which defines `window.shVoice` once.
const ENGINE: &str = include_str!("voice.js");

/// The voice channel you're in.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceConnection {
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    pub channel_name: String,
    pub muted: bool,
}

/// The call in the channel you're in, as this browser sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub status: CallStatus,
    /// You, once the server's said.
    pub you: Option<Uuid>,
    /// Everyone else connected to the call.
    pub peers: HashMap<Uuid, PeerState>,
    pub speaking: bool,
    pub sharing: bool,
    /// Not hearing anyone (and muted).
    pub deafened: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CallStatus {
    #[default]
    Connecting,
    Live,
    Reconnecting,
    /// The websocket kept failing.
    Lost,
}

/// Someone else in the call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeerState {
    pub muted: bool,
    pub sharing: bool,
    pub speaking: bool,
    pub link: Link,
}

impl From<CallPeer> for PeerState {
    fn from(peer: CallPeer) -> Self {
        PeerState { muted: peer.muted, sharing: peer.sharing, speaking: false, link: Link::Connecting }
    }
}

/// Whether your browser has reached theirs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    Connecting,
    Connected,
    /// Couldn't find a way through: some networks need a relay (TURN).
    Failed,
}

impl Link {
    fn from_state(state: &str) -> Self {
        match state {
            "connected" => Link::Connected,
            "failed" => Link::Failed,
            _ => Link::Connecting,
        }
    }
}

/// What the call's coroutine is told.
pub(crate) enum Command {
    /// Connect the call in this channel, leaving any other.
    Run(VoiceConnection),
    Stop,
    /// Tell the engine and the others what you've just changed: muted,
    /// deafened, sharing.
    Sync,
}

#[derive(Clone, Copy)]
pub(crate) struct VoiceState {
    pub current: Signal<Option<VoiceConnection>>,
    /// Bumped whenever you join, leave or (un)mute, for lists of who's in
    /// to refetch (the board's side panel watches it).
    pub changed: Signal<u64>,
    pub call: Signal<Call>,
    /// Why you were taken out of a call, for the channel's page to say.
    pub notice: Signal<Option<String>>,
    commands: Coroutine<Command>,
    /// The shell's, which leave and mute requests run in: whatever asked
    /// (the voice channel's page, say) may be gone before they're sent.
    scope: ScopeId,
}

impl VoiceState {
    /// Whether you're in this channel.
    pub fn is_in(self, channel: Uuid) -> bool {
        self.current.read().as_ref().is_some_and(|conn| conn.channel_id == channel)
    }

    /// Whether `user` (you included) is speaking in your call.
    pub fn is_speaking(self, user: Uuid) -> bool {
        let call = self.call.read();
        if call.you == Some(user) {
            return call.speaking && !self.current.read().as_ref().is_some_and(|conn| conn.muted);
        }
        call.peers.get(&user).is_some_and(|peer| peer.speaking && !peer.muted)
    }

    /// Joins `conn`'s channel, leaving any other you're in. The microphone
    /// comes first, so that saying no to it doesn't put you in. Errors come
    /// back written for the user.
    pub async fn join(self, conn: VoiceConnection) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Started {
            error: Option<String>,
        }
        let start = document::eval(&format!("{ENGINE}\nreturn await window.shVoice.start(false);"));
        let started = start.join::<Started>().await.map_err(|_| "Voice couldn't start in this browser.".to_owned())?;
        if let Some(err) = started.error {
            return Err(err);
        }
        if let Err(err) = api::channels::join_voice(conn.board_id, conn.channel_id).await {
            // Still in another call: it keeps the microphone.
            if self.current.peek().is_none() {
                stop_engine();
            }
            return Err(error_text(&err));
        }
        let (mut current, mut changed, mut call, mut notice) = (self.current, self.changed, self.call, self.notice);
        let conn = VoiceConnection { muted: false, ..conn };
        notice.set(None);
        call.set(Call::default());
        current.set(Some(conn.clone()));
        changed += 1;
        self.commands.send(Command::Run(conn));
        crate::haptics::play(crate::haptics::Haptic::Medium);
        Ok(())
    }

    pub fn leave(self) {
        let (mut current, mut changed, mut call) = (self.current, self.changed, self.call);
        let Some(conn) = current.take() else {
            return;
        };
        crate::haptics::play(crate::haptics::Haptic::Light);
        call.set(Call::default());
        self.commands.send(Command::Stop);
        self.spawn_here(async move {
            let _ = api::channels::leave_voice(conn.channel_id).await;
            changed += 1;
        });
    }

    pub fn toggle_mute(self) {
        let (mut current, mut call) = (self.current, self.call);
        let Some(muted) = current.write().as_mut().map(|conn| {
            conn.muted = !conn.muted;
            conn.muted
        }) else {
            return;
        };
        crate::haptics::play(crate::haptics::Haptic::Light);
        // Unmuting is hearing again too.
        if !muted {
            call.write().deafened = false;
        }
        self.media_changed();
    }

    /// Stops hearing anyone, and mutes you, or the other way round.
    pub fn toggle_deafen(self) {
        let (mut current, mut call) = (self.current, self.call);
        if current.peek().is_none() {
            return;
        }
        let deafened = !call.peek().deafened;
        call.write().deafened = deafened;
        if let Some(conn) = current.write().as_mut() {
            conn.muted = deafened;
        }
        self.media_changed();
    }

    /// Shows your screen to the call, or stops. Errors come back written
    /// for the user; closing the browser's picker isn't one.
    pub async fn toggle_share(self) -> Result<(), String> {
        let mut call = self.call;
        if self.current.peek().is_none() {
            return Ok(());
        }
        if call.peek().sharing {
            call.write().sharing = false;
            self.commands.send(Command::Sync);
            return Ok(());
        }
        #[derive(Deserialize)]
        struct Shared {
            ok: Option<bool>,
            error: Option<String>,
        }
        let shared = document::eval(&format!("{ENGINE}\nreturn await window.shVoice.share();"))
            .join::<Shared>()
            .await
            .map_err(|_| "Couldn't share your screen.".to_owned())?;
        if let Some(err) = shared.error {
            return Err(err);
        }
        if shared.ok == Some(true) && self.current.peek().is_some() {
            call.write().sharing = true;
            self.commands.send(Command::Sync);
        }
        Ok(())
    }

    /// Tells the server about a mute straight away, rather than at the next
    /// check-in, so the board sees it soon; and the call.
    fn media_changed(self) {
        let mut changed = self.changed;
        self.commands.send(Command::Sync);
        let Some(conn) = self.current.peek().clone() else {
            return;
        };
        self.spawn_here(async move {
            if let Ok(true) = api::channels::voice_heartbeat(conn.channel_id, conn.muted).await {
                changed += 1;
            }
        });
    }

    fn spawn_here(self, fut: impl Future<Output = ()> + 'static) {
        Runtime::current().in_scope(self.scope, || {
            spawn(fut);
        });
    }
}

/// Makes the voice state for the shell, runs its calls, and checks in while
/// you're in a channel.
pub(crate) fn use_voice_provider() -> VoiceState {
    let current = use_signal(|| None::<VoiceConnection>);
    let changed = use_signal(|| 0u64);
    let call = use_signal(Call::default);
    let notice = use_signal(|| None::<String>);
    let commands = use_coroutine(move |rx: UnboundedReceiver<Command>| {
        let signals = Signals { current, changed, call, notice };
        run_calls(signals, rx)
    });
    let provided = use_context_provider(|| VoiceState { current, changed, call, notice, commands, scope: current_scope_id() });

    use_future(move || async move {
        loop {
            sleep(HEARTBEAT_MS).await;
            let Some(conn) = provided.current.peek().clone() else {
                continue;
            };
            // False: you're not in it any more (joined elsewhere, say).
            if let Ok(false) = api::channels::voice_heartbeat(conn.channel_id, conn.muted).await {
                let (mut current, mut changed, mut call) = (provided.current, provided.changed, provided.call);
                if current.peek().as_ref().is_some_and(|now| now.channel_id == conn.channel_id) {
                    current.set(None);
                    call.set(Call::default());
                    provided.commands.send(Command::Stop);
                    changed += 1;
                }
            }
        }
    });

    provided
}

pub(crate) fn use_voice() -> VoiceState {
    use_context()
}

/// The voice state's signals, for the coroutine, which starts before the
/// state itself exists.
#[derive(Clone, Copy)]
struct Signals {
    current: Signal<Option<VoiceConnection>>,
    changed: Signal<u64>,
    call: Signal<Call>,
    notice: Signal<Option<String>>,
}

impl Signals {
    /// Out of the call for `why`, and out of the channel too if `leave`
    /// (not when another tab of yours has taken over: it's in the channel
    /// now).
    fn end(mut self, why: String, leave: bool) {
        if let Some(conn) = self.current.take()
            && leave
        {
            spawn(async move {
                let _ = api::channels::leave_voice(conn.channel_id).await;
            });
        }
        self.call.set(Call::default());
        self.notice.set(Some(why));
        self.changed += 1;
    }

    fn muted(self) -> bool {
        self.current.peek().as_ref().is_some_and(|conn| conn.muted)
    }
}

/// What Rust tells the engine (`handle` in voice.js).
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToEngine<'a> {
    Welcome { me: Uuid, ice: &'a [IceServer], peers: Vec<Uuid> },
    Joined { peer: Uuid },
    Left { peer: Uuid },
    Signal { from: Uuid, data: &'a str },
    Mute { on: bool },
    Deafen { on: bool },
    StopShare,
    HangUp,
    Stop,
}

/// What the engine tells Rust (`emit` in voice.js).
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromEngine {
    Signal { to: Uuid, data: String },
    /// `None` is you.
    Speaking { peer: Option<Uuid>, on: bool },
    Link { peer: Uuid, state: String },
    /// Stopped from the browser's own "Stop sharing".
    ShareEnded,
}

fn stop_engine() {
    document::eval(&format!("{ENGINE}\nwindow.shVoice.handle({{ t: 'stop' }});"));
}

/// The call coroutine: one call at a time, until you leave or join another.
async fn run_calls(state: Signals, mut rx: UnboundedReceiver<Command>) {
    let mut next = None;
    loop {
        let conn = match next.take() {
            Some(conn) => conn,
            None => match rx.next().await {
                Some(Command::Run(conn)) => conn,
                Some(_) => continue,
                None => return,
            },
        };
        next = run_call(state, conn, &mut rx).await;
    }
}

/// How one connection to a call's websocket ended.
enum Outcome {
    Stop,
    /// You joined this channel instead.
    Switch(VoiceConnection),
    /// Out, for this reason; and out of the channel if `leave`.
    Ended { why: String, leave: bool },
    /// The websocket dropped; `live` if it had got as far as the welcome.
    Lost { live: bool },
}

/// Runs the call in `conn`'s channel, reconnecting if it drops, until you
/// leave (`None`) or join another channel (that one).
async fn run_call(state: Signals, conn: VoiceConnection, rx: &mut UnboundedReceiver<Command>) -> Option<VoiceConnection> {
    let mut call = state.call;
    let engine = document::eval(&format!("{ENGINE}\nwhile (true) window.shVoice.handle(await dioxus.recv());"));
    let events = document::eval(&format!(
        "{ENGINE}\nwindow.shVoice.listen((msg) => dioxus.send(msg));\nawait new Promise(() => {{}});"
    ));
    let mut tries = 0;
    loop {
        call.write().status = if tries == 0 { CallStatus::Connecting } else { CallStatus::Reconnecting };
        let outcome = match api::channels::voice_call(conn.board_id, conn.channel_id, WebSocketOptions::new()).await {
            Ok(socket) => connected(state, conn.channel_id, &socket, engine, events, rx).await,
            Err(_) => Outcome::Lost { live: false },
        };
        match outcome {
            Outcome::Stop => {
                let _ = engine.send(ToEngine::Stop);
                return None;
            }
            Outcome::Switch(other) => {
                // The microphone carries on; your screen stays with this call.
                let _ = engine.send(ToEngine::StopShare);
                let _ = engine.send(ToEngine::HangUp);
                return Some(other);
            }
            Outcome::Ended { why, leave } => {
                let _ = engine.send(ToEngine::Stop);
                state.end(why, leave);
                return None;
            }
            Outcome::Lost { live } => {
                let _ = engine.send(ToEngine::HangUp);
                call.with_mut(|call| call.peers.clear());
                tries = if live { 1 } else { tries + 1 };
                if tries > RECONNECT_TRIES {
                    call.write().status = CallStatus::Lost;
                }
                // Back off, a little more each time; and once it's lost,
                // wait for you to leave.
                let wait = if tries > RECONNECT_TRIES { None } else { Some(1_000 * tries) };
                loop {
                    let pause = async {
                        match wait {
                            Some(ms) => sleep(ms).await,
                            None => std::future::pending::<()>().await,
                        }
                    };
                    select! {
                        cmd = rx.next() => match cmd {
                            Some(Command::Run(other)) if other.channel_id != conn.channel_id => {
                                let _ = engine.send(ToEngine::StopShare);
                                return Some(other);
                            }
                            Some(Command::Run(_) | Command::Sync) => continue,
                            Some(Command::Stop) | None => {
                                let _ = engine.send(ToEngine::Stop);
                                return None;
                            }
                        },
                        _ = pause.fuse() => break,
                    }
                }
            }
        }
    }
}

/// One connection to the call's websocket.
async fn connected(
    state: Signals,
    channel: Uuid,
    socket: &Websocket<ToServer, ToBrowser>,
    engine: document::Eval,
    mut events: document::Eval,
    rx: &mut UnboundedReceiver<Command>,
) -> Outcome {
    let mut call = state.call;
    let mut live = false;
    let ping_ms = i64::from(PING_SECS) * 1000;
    let mut next_ping = Utc::now().timestamp_millis() + ping_ms;
    let media = move || {
        let call = call.peek();
        ToServer::Media { muted: state.muted(), sharing: call.sharing }
    };

    loop {
        let wait = (next_ping - Utc::now().timestamp_millis()).clamp(0, ping_ms) as u32;
        select! {
            cmd = rx.next() => match cmd {
                Some(Command::Run(other)) if other.channel_id != channel => return Outcome::Switch(other),
                Some(Command::Run(_)) => {}
                Some(Command::Stop) | None => return Outcome::Stop,
                Some(Command::Sync) => {
                    let (deafened, sharing) = {
                        let call = call.peek();
                        (call.deafened, call.sharing)
                    };
                    let _ = engine.send(ToEngine::Mute { on: state.muted() });
                    let _ = engine.send(ToEngine::Deafen { on: deafened });
                    if !sharing {
                        let _ = engine.send(ToEngine::StopShare);
                    }
                    if live {
                        let _ = socket.send(media()).await;
                    }
                }
            },
            msg = socket.recv().fuse() => match msg {
                Ok(ToBrowser::Welcome { you, ice, peers }) => {
                    live = true;
                    call.with_mut(|call| {
                        call.status = CallStatus::Live;
                        call.you = Some(you);
                        call.peers = peers.iter().map(|peer| (peer.id, PeerState::from(*peer))).collect();
                    });
                    let ids = peers.iter().map(|peer| peer.id).collect();
                    let _ = engine.send(ToEngine::Welcome { me: you, ice: &ice, peers: ids });
                    let _ = socket.send(media()).await;
                }
                Ok(ToBrowser::Joined { peer }) => {
                    call.write().peers.insert(peer.id, peer.into());
                    let _ = engine.send(ToEngine::Joined { peer: peer.id });
                }
                Ok(ToBrowser::Left { peer }) => {
                    call.write().peers.remove(&peer);
                    let _ = engine.send(ToEngine::Left { peer });
                }
                Ok(ToBrowser::Signal { from, data }) => {
                    let _ = engine.send(ToEngine::Signal { from, data: &data });
                }
                Ok(ToBrowser::Media { peer }) => {
                    if let Some(known) = call.write().peers.get_mut(&peer.id) {
                        known.muted = peer.muted;
                        known.sharing = peer.sharing;
                    }
                }
                Ok(ToBrowser::Pong) => {}
                Ok(ToBrowser::Full) => {
                    let why = "This channel is full, so you couldn't join its call.".into();
                    return Outcome::Ended { why, leave: true };
                }
                Ok(ToBrowser::Replaced) => {
                    let why = "You joined voice somewhere else, so you've left it here.".into();
                    return Outcome::Ended { why, leave: false };
                }
                Err(_) => return Outcome::Lost { live },
            },
            event = events.recv::<FromEngine>().fuse() => match event {
                Ok(FromEngine::Signal { to, data }) => {
                    let _ = socket.send(ToServer::Signal { to, data }).await;
                }
                Ok(FromEngine::Speaking { peer: None, on }) => call.write().speaking = on,
                Ok(FromEngine::Speaking { peer: Some(peer), on }) => {
                    if let Some(known) = call.write().peers.get_mut(&peer) {
                        known.speaking = on;
                    }
                }
                Ok(FromEngine::Link { peer, state }) => {
                    if let Some(known) = call.write().peers.get_mut(&peer) {
                        known.link = Link::from_state(&state);
                    }
                }
                Ok(FromEngine::ShareEnded) => {
                    call.write().sharing = false;
                    let _ = socket.send(media()).await;
                }
                Err(_) => {
                    let why = "Voice stopped working in this tab. Reload the page to rejoin.".into();
                    return Outcome::Ended { why, leave: true };
                }
            },
            _ = sleep(wait).fuse() => {
                next_ping = Utc::now().timestamp_millis() + ping_ms;
                if socket.send(ToServer::Ping).await.is_err() {
                    return Outcome::Lost { live };
                }
            }
        }
    }
}

/// Puts the screen `id` is sharing into its `<video>` (`vc-screen-<id>`),
/// for the channel's page once it's drawn one.
pub(crate) fn attach_screen(id: Uuid) {
    document::eval(&format!("window.shVoice && window.shVoice.attach({:?});", id.to_string()));
}

/// Whether this browser can share its screen (phones mostly can't).
pub(crate) async fn can_share() -> bool {
    document::eval(&format!("{ENGINE}\nreturn window.shVoice.canShare();")).join::<bool>().await.unwrap_or(false)
}
