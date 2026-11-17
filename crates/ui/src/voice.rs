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
//!   (`api::channels::join_voice`) from this app or tab (`session`, made
//!   fresh each time it starts, and what to call it to the others), then
//!   checking in every few seconds (`voice_heartbeat`); close it and you
//!   drop out once the server stops hearing from it (`VOICE_TIMEOUT_SECS`).
//!   Another device of yours sees you're in from here, and offers to
//!   connect from there instead: only joining moves you, never just opening
//!   the app.
//! - **The call**: joining hands back a ticket to the channel's room on the
//!   media server (LiveKit). A coroutine (`run_calls`) drives the browser's
//!   engine (`js/src/voice/engine.js`, LiveKit's client, bundled into
//!   `assets/voice/`) with it, and keeps `call` up to date from what the
//!   engine says. If the connection drops for good, it fetches a new ticket
//!   and connects again a few times before giving up.

use std::collections::HashMap;

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use futures_util::{FutureExt, StreamExt, select};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{error_text, sleep};
use models::voice::{VoiceDevice, VoiceTicket};

/// How often the app checks in while in a voice channel, in milliseconds;
/// well inside `VOICE_TIMEOUT_SECS`.
const HEARTBEAT_MS: u32 = 10_000;

/// Tries at connecting again before giving up, after the call drops.
const RECONNECT_TRIES: u32 = 5;

/// The engine, `engine.js` in here: LiveKit's client, imported the first
/// time you join.
const MODULES: Asset = asset!("/assets/voice", AssetOptions::folder());

/// JavaScript that has the engine as `m`.
fn import_engine() -> String {
    // An asset path: plain ASCII, quoted alike in Rust and JavaScript.
    format!("const m = await import({:?} + '/engine.js');", MODULES.to_string())
}

/// The voice channel you're in.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceConnection {
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    pub channel_name: String,
    pub muted: bool,
}

/// The call in the channel you're in, as this app sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub status: CallStatus,
    /// You, once connected.
    pub you: Option<Uuid>,
    /// Everyone else connected to the call.
    pub peers: HashMap<Uuid, PeerState>,
    pub speaking: bool,
    pub sharing: bool,
    /// Not hearing anyone (and muted).
    pub deafened: bool,
    /// The browser won't play the call's sound until you click something
    /// (Safari, mostly): `VoiceState::start_audio`.
    pub audio_blocked: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CallStatus {
    #[default]
    Connecting,
    Live,
    Reconnecting,
    /// Connecting again kept failing.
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

/// How well their audio is reaching the call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    /// In the channel, not in the call yet.
    Connecting,
    Connected,
    /// Their connection is poor or dropping.
    Weak,
}

/// What the call's coroutine is told.
pub(crate) enum Command {
    /// Connect to this channel's call, leaving any other.
    Run(VoiceConnection, VoiceTicket),
    Stop,
    /// Tell the engine what you've just changed: muted, deafened, sharing.
    Sync,
    /// You clicked: the browser may play the call's sound now.
    StartAudio,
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
    /// This app or tab, to the server: which of your devices is in.
    pub session: Uuid,
    /// What it goes by to the others (`device_label`), once you've joined.
    label: Signal<String>,
    commands: Coroutine<Command>,
    /// The shell's, which leave and mute requests run in: whatever asked
    /// (the voice channel's page, say) may be gone before they're sent.
    scope: ScopeId,
}

impl VoiceState {
    /// Whether you're in this channel, from here.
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

    /// Joins `conn`'s channel from here, leaving any other you're in, or
    /// moving you here from another device. The microphone comes first, so
    /// that saying no to it doesn't put you in. Errors come back written
    /// for the user.
    pub async fn join(self, conn: VoiceConnection) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Started {
            error: Option<String>,
            label: String,
        }
        let start = document::eval(&format!(
            "{}\nconst started = await m.start();\nreturn {{ ...started, label: m.deviceLabel() }};",
            import_engine()
        ));
        let started = start.join::<Started>().await.map_err(|_| "Voice couldn't start in this browser.".to_owned())?;
        if let Some(err) = started.error {
            return Err(err);
        }
        let device = VoiceDevice { session: self.session, label: device_label(started.label) };
        let mut label = self.label;
        label.set(device.label.clone());
        let ticket = match api::channels::join_voice(conn.board_id, conn.channel_id, device).await {
            Ok(ticket) => ticket,
            Err(err) => {
                // Still in another call: it keeps the microphone.
                if self.current.peek().is_none() {
                    stop_engine();
                }
                return Err(error_text(&err));
            }
        };
        let (mut current, mut changed, mut call, mut notice) = (self.current, self.changed, self.call, self.notice);
        let conn = VoiceConnection { muted: false, ..conn };
        notice.set(None);
        call.set(Call::default());
        current.set(Some(conn.clone()));
        changed += 1;
        self.commands.send(Command::Run(conn, ticket));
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
        let session = self.session;
        self.spawn_here(async move {
            let _ = api::channels::leave_voice(conn.channel_id, session).await;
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

    /// Lets the browser play the call's sound, from a click.
    pub fn start_audio(self) {
        self.commands.send(Command::StartAudio);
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
        let shared = document::eval(&format!("{}\nreturn await m.share();", import_engine()))
            .join::<Shared>()
            .await
            .map_err(|_| "Couldn't share your screen.".to_owned())?;
        if let Some(err) = shared.error {
            return Err(err);
        }
        if shared.ok == Some(true) && self.current.peek().is_some() {
            call.write().sharing = true;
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
        let session = self.session;
        self.spawn_here(async move {
            if let Ok(true) = api::channels::voice_heartbeat(conn.channel_id, session, conn.muted).await {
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

/// What this app or tab goes by to the others: the app's platform ("Mac
/// app"), or in a browser what the engine makes of it (`browser`, "Chrome
/// on Mac").
fn device_label(browser: String) -> String {
    #[cfg(feature = "native")]
    {
        // The engine's "… on iPad" says which iOS device it is.
        let os = browser.rsplit_once(" on ").map_or("", |(_, os)| os);
        let os = match os {
            "" if cfg!(target_os = "macos") => "Mac",
            "" if cfg!(target_os = "windows") => "Windows",
            "" if cfg!(target_os = "linux") => "Linux",
            "" if cfg!(target_os = "ios") => "iPhone",
            os => os,
        };
        if !os.is_empty() {
            return format!("{os} app");
        }
    }
    browser
}

/// Makes the voice state for the shell, runs its calls, and checks in while
/// you're in a channel.
pub(crate) fn use_voice_provider() -> VoiceState {
    let current = use_signal(|| None::<VoiceConnection>);
    let changed = use_signal(|| 0u64);
    let call = use_signal(Call::default);
    let notice = use_signal(|| None::<String>);
    let label = use_signal(String::new);
    let session = use_hook(Uuid::new_v4);
    let commands = use_coroutine(move |rx: UnboundedReceiver<Command>| {
        let signals = Signals { current, changed, call, notice, session, label };
        run_calls(signals, rx)
    });
    let provided = use_context_provider(|| VoiceState {
        current,
        changed,
        call,
        notice,
        session,
        label,
        commands,
        scope: current_scope_id(),
    });

    use_future(move || async move {
        loop {
            sleep(HEARTBEAT_MS).await;
            let Some(conn) = provided.current.peek().clone() else {
                continue;
            };
            // False: you're not in it from here any more (joined elsewhere,
            // or from another device).
            if let Ok(false) = api::channels::voice_heartbeat(conn.channel_id, session, conn.muted).await {
                let (mut current, mut changed, mut call, mut notice) =
                    (provided.current, provided.changed, provided.call, provided.notice);
                if current.peek().as_ref().is_some_and(|now| now.channel_id == conn.channel_id) {
                    current.set(None);
                    call.set(Call::default());
                    notice.set(Some(GONE.into()));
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

const MOVED: &str = "You're connected on another device now.";
const GONE: &str = "You're no longer in this call.";

/// The voice state's signals, for the coroutine, which starts before the
/// state itself exists.
#[derive(Clone, Copy)]
struct Signals {
    current: Signal<Option<VoiceConnection>>,
    changed: Signal<u64>,
    call: Signal<Call>,
    notice: Signal<Option<String>>,
    session: Uuid,
    label: Signal<String>,
}

impl Signals {
    /// Out of the call for `why`, and out of the channel too, if this is
    /// still the app or tab in it.
    fn end(mut self, why: String) {
        if let Some(conn) = self.current.take() {
            let session = self.session;
            spawn(async move {
                let _ = api::channels::leave_voice(conn.channel_id, session).await;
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

/// What Rust tells the engine (`handle` in engine.js).
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToEngine<'a> {
    Connect { url: &'a str, token: &'a str },
    Mute { on: bool },
    Deafen { on: bool },
    StopShare,
    StartAudio,
    HangUp,
    Stop,
}

/// What the engine tells Rust (`emit` in engine.js).
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromEngine {
    State {
        state: String,
    },
    /// Everyone in the call, and you.
    Peers {
        you: Option<Uuid>,
        speaking: bool,
        sharing: bool,
        peers: Vec<EnginePeer>,
    },
    AudioBlocked {
        on: bool,
    },
    /// Stopped from the browser's own "Stop sharing".
    ShareEnded,
    /// Out of the call: `replaced` (you joined it from another device),
    /// `removed` (the server took you out), `left` (you did), `lost`.
    Ended {
        reason: String,
    },
}

#[derive(Deserialize)]
struct EnginePeer {
    id: String,
    muted: bool,
    sharing: bool,
    speaking: bool,
    weak: bool,
}

fn stop_engine() {
    document::eval(&format!("{}\nm.handle({{ t: 'stop' }});", import_engine()));
}

/// The call coroutine: one call at a time, until you leave or join another.
/// The engine's eval lasts as long as it does.
async fn run_calls(state: Signals, mut rx: UnboundedReceiver<Command>) {
    let mut engine = None;
    let mut next = None;
    loop {
        let (conn, ticket) = match next.take() {
            Some(run) => run,
            None => match rx.next().await {
                Some(Command::Run(conn, ticket)) => (conn, ticket),
                Some(_) => continue,
                None => return,
            },
        };
        let eval = *engine.get_or_insert_with(|| {
            document::eval(&format!(
                "{}\nm.listen((msg) => dioxus.send(msg));\nwhile (true) m.handle(await dioxus.recv());",
                import_engine()
            ))
        });
        match run_call(state, eval, conn, ticket, &mut rx).await {
            Ran::Next(conn, ticket) => next = Some((conn, ticket)),
            Ran::Done => {}
            // Start it over next time.
            Ran::Broken => engine = None,
        }
    }
}

enum Ran {
    Next(VoiceConnection, VoiceTicket),
    Done,
    Broken,
}

/// Runs the call in `conn`'s channel, connecting again if it drops, until
/// you leave or join another channel (that one).
async fn run_call(
    state: Signals,
    mut engine: document::Eval,
    conn: VoiceConnection,
    ticket: VoiceTicket,
    rx: &mut UnboundedReceiver<Command>,
) -> Ran {
    let mut call = state.call;
    let mut tries = 0u32;
    let _ = engine.send(ToEngine::Connect { url: &ticket.url, token: &ticket.token });
    sync(state, engine);
    loop {
        let event = select! {
            cmd = rx.next() => match cmd {
                Some(Command::Run(other, ticket)) => {
                    // The microphone carries on; your screen stays with this
                    // call.
                    let _ = engine.send(ToEngine::StopShare);
                    let _ = engine.send(ToEngine::HangUp);
                    return Ran::Next(other, ticket);
                }
                Some(Command::Stop) | None => {
                    let _ = engine.send(ToEngine::Stop);
                    return Ran::Done;
                }
                Some(Command::Sync) => {
                    sync(state, engine);
                    continue;
                }
                Some(Command::StartAudio) => {
                    let _ = engine.send(ToEngine::StartAudio);
                    continue;
                }
            },
            event = engine.recv::<FromEngine>().fuse() => event,
        };
        let Ok(event) = event else {
            state.end("Voice stopped working here. Reload to rejoin.".into());
            return Ran::Broken;
        };
        match event {
            FromEngine::State { state: now } => {
                call.write().status = match now.as_str() {
                    "connected" => {
                        tries = 0;
                        CallStatus::Live
                    }
                    "reconnecting" => CallStatus::Reconnecting,
                    _ if tries > 0 => CallStatus::Reconnecting,
                    _ => CallStatus::Connecting,
                };
            }
            FromEngine::Peers { you, speaking, sharing, peers } => call.with_mut(|call| {
                call.you = you.or(call.you);
                call.speaking = speaking;
                call.sharing = sharing;
                call.peers = peers
                    .into_iter()
                    .filter_map(|peer| {
                        let id = peer.id.parse().ok()?;
                        let link = if peer.weak { Link::Weak } else { Link::Connected };
                        Some((
                            id,
                            PeerState { muted: peer.muted, sharing: peer.sharing, speaking: peer.speaking, link },
                        ))
                    })
                    .collect();
            }),
            FromEngine::AudioBlocked { on } => call.write().audio_blocked = on,
            FromEngine::ShareEnded => call.write().sharing = false,
            FromEngine::Ended { reason } => match reason.as_str() {
                "replaced" => {
                    state.end(MOVED.into());
                    return Ran::Done;
                }
                "removed" => {
                    state.end(GONE.into());
                    return Ran::Done;
                }
                // You hung up: whatever asked has a plan.
                "left" => {}
                _ => match reconnect(state, engine, &conn, &mut tries, rx).await {
                    Some(ran) => return ran,
                    None => continue,
                },
            },
        }
    }
}

/// After the call dropped: waits a little more each time, then fetches a
/// new ticket and connects again with it (`None`), until it's tried too
/// often. `Some` once there's no more trying: you left, joined another
/// channel, or the server said no.
async fn reconnect(
    state: Signals,
    engine: document::Eval,
    conn: &VoiceConnection,
    tries: &mut u32,
    rx: &mut UnboundedReceiver<Command>,
) -> Option<Ran> {
    let mut call = state.call;
    call.with_mut(|call| {
        call.peers.clear();
        call.speaking = false;
        call.sharing = false;
    });
    loop {
        *tries += 1;
        let lost = *tries > RECONNECT_TRIES;
        call.write().status = if lost { CallStatus::Lost } else { CallStatus::Reconnecting };
        // Once it's lost, wait for you to leave.
        let pause = async {
            match lost {
                false => sleep(1_000 * *tries).await,
                true => std::future::pending::<()>().await,
            }
        };
        let mut pause = std::pin::pin!(pause.fuse());
        loop {
            select! {
                cmd = rx.next() => match cmd {
                    Some(Command::Run(other, ticket)) => return Some(Ran::Next(other, ticket)),
                    Some(Command::Sync | Command::StartAudio) => continue,
                    Some(Command::Stop) | None => {
                        let _ = engine.send(ToEngine::Stop);
                        return Some(Ran::Done);
                    }
                },
                _ = pause => break,
            }
        }
        // Joining again from the same app or tab keeps your place.
        let device = VoiceDevice { session: state.session, label: state.label.peek().clone() };
        match api::channels::join_voice(conn.board_id, conn.channel_id, device).await {
            Ok(ticket) => {
                let _ = engine.send(ToEngine::Connect { url: &ticket.url, token: &ticket.token });
                sync(state, engine);
                return None;
            }
            // The server answered, and no: full, or you're not on the board
            // any more.
            Err(err) if err.status.is_client_error() => {
                let _ = engine.send(ToEngine::Stop);
                state.end(error_text(&err));
                return Some(Ran::Done);
            }
            // Still can't reach it.
            Err(_) => {}
        }
    }
}

/// Tells the engine whether you're muted, deafened and sharing.
fn sync(state: Signals, engine: document::Eval) {
    let (deafened, sharing) = {
        let call = state.call.peek();
        (call.deafened, call.sharing)
    };
    let _ = engine.send(ToEngine::Mute { on: state.muted() });
    let _ = engine.send(ToEngine::Deafen { on: deafened });
    if !sharing {
        let _ = engine.send(ToEngine::StopShare);
    }
}

/// Puts the screen `id` is sharing into its `<video>` (`vc-screen-<id>`),
/// for the channel's page once it's drawn one.
pub(crate) fn attach_screen(id: Uuid) {
    let _ = document::eval(&format!("{}\nm.attach(await dioxus.recv());", import_engine())).send(id.to_string());
}

/// Whether this browser can share its screen (phones mostly can't).
pub(crate) async fn can_share() -> bool {
    document::eval("return !!(navigator.mediaDevices && navigator.mediaDevices.getDisplayMedia);")
        .join::<bool>()
        .await
        .unwrap_or(false)
}
