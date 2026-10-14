//! Being in a voice channel. Presence only for now: the board shows who's
//! in and who's muted, but no audio is sent.
//!
//! It's held by the shell (see `ui::shell`), not the channel's page, so you
//! stay in while you move around the app, as in Discord: the board's side
//! panel shows where you are, with Mute and Leave. While you're in, the
//! browser checks in with the server every few seconds
//! (`api::channels::voice_heartbeat`); close the tab and you drop out once
//! the server stops hearing from it (`VOICE_TIMEOUT_SECS`). Reloading the
//! page drops you too, as it would a call.

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use crate::{api, ui::{error_text, sleep}};

/// How often the browser checks in while in a voice channel, in
/// milliseconds; well inside `VOICE_TIMEOUT_SECS`.
const HEARTBEAT_MS: u32 = 10_000;

/// The voice channel you're in.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceConnection {
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    pub channel_name: String,
    pub muted: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct VoiceState {
    pub current: Signal<Option<VoiceConnection>>,
    /// Bumped whenever you join, leave or (un)mute, for lists of who's in
    /// to refetch (the board's side panel watches it).
    pub changed: Signal<u64>,
    /// The shell's, which leave and mute requests run in: whatever asked
    /// (the voice channel's page, say) may be gone before they're sent.
    scope: ScopeId,
}

impl VoiceState {
    /// Whether you're in this channel.
    pub fn is_in(self, channel: Uuid) -> bool {
        self.current.read().as_ref().is_some_and(|conn| conn.channel_id == channel)
    }

    /// Joins `conn`'s channel, leaving any other you're in. Errors come back
    /// written for the user.
    pub async fn join(self, conn: VoiceConnection) -> Result<(), String> {
        api::channels::join_voice(conn.board_id, conn.channel_id).await.map_err(|err| error_text(&err))?;
        let (mut current, mut changed) = (self.current, self.changed);
        current.set(Some(VoiceConnection { muted: false, ..conn }));
        changed += 1;
        Ok(())
    }

    pub fn leave(self) {
        let (mut current, mut changed) = (self.current, self.changed);
        let Some(conn) = current.take() else {
            return;
        };
        self.spawn_here(async move {
            let _ = api::channels::leave_voice(conn.channel_id).await;
            changed += 1;
        });
    }

    pub fn toggle_mute(self) {
        let (mut current, mut changed) = (self.current, self.changed);
        let Some((channel, muted)) = current.write().as_mut().map(|conn| {
            conn.muted = !conn.muted;
            (conn.channel_id, conn.muted)
        }) else {
            return;
        };
        self.spawn_here(async move {
            // Tell the server now rather than at the next check-in, so the
            // others see it soon.
            if let Ok(true) = api::channels::voice_heartbeat(channel, muted).await {
                changed += 1;
            }
        });
    }
}

impl VoiceState {
    fn spawn_here(self, fut: impl Future<Output = ()> + 'static) {
        Runtime::current().in_scope(self.scope, || {
            spawn(fut);
        });
    }
}

/// Makes the voice state for the shell, and checks in while you're in a
/// channel.
pub(crate) fn use_voice_provider() -> VoiceState {
    let current = use_signal(|| None::<VoiceConnection>);
    let changed = use_signal(|| 0u64);
    let state = use_context_provider(|| VoiceState { current, changed, scope: current_scope_id() });

    use_future(move || async move {
        loop {
            sleep(HEARTBEAT_MS).await;
            let Some(conn) = state.current.peek().clone() else {
                continue;
            };
            // False: you're not in it any more (joined elsewhere, say).
            if let Ok(false) = api::channels::voice_heartbeat(conn.channel_id, conn.muted).await {
                let (mut current, mut changed) = (state.current, state.changed);
                if current.peek().as_ref().is_some_and(|now| now.channel_id == conn.channel_id) {
                    current.set(None);
                    changed += 1;
                }
            }
        }
    });

    state
}

pub(crate) fn use_voice() -> VoiceState {
    use_context()
}
