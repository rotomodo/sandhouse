//! Voice calls in progress: who's connected to each voice channel's call
//! over a websocket (`api::channels::voice_call`), so the server can pass
//! WebRTC setup from one browser to another. Audio never comes through
//! here; it goes browser to browser.
//!
//! In memory, so it's per process: a restart drops every call's websocket,
//! and the browsers reconnect. More than one instance would need the
//! messages to go through something shared (Postgres LISTEN/NOTIFY, say).
//!
//! Being in a call is separate from being in the channel (`voice_presence`),
//! which is what the board shows; the websocket checks that you're in the
//! channel before it lets you in, and again every time it's pinged.

use std::{
    collections::HashMap,
    env,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

use models::voice::{CallPeer, IceServer, MAX_IN_CALL, ToBrowser};

/// Every call, by channel.
///
/// Lives in this process's memory, so with more than one copy of the app
/// the proxy must send every route that uses it to the same copy. Keep such
/// routes under the paths listed in docs/guides/ci-and-deploy.md ("More
/// than one copy"), or add to that list and prod's nginx config.
#[derive(Default)]
pub struct VoiceHub {
    calls: Mutex<HashMap<Uuid, HashMap<Uuid, Connection>>>,
    next: AtomicU64,
}

struct Connection {
    /// Which websocket this is, so a leave from an old one (a tab that
    /// rejoined) doesn't take out the new one.
    id: u64,
    tx: UnboundedSender<ToBrowser>,
    muted: bool,
    sharing: bool,
}

impl Connection {
    fn peer(&self, user: Uuid) -> CallPeer {
        CallPeer { id: user, muted: self.muted, sharing: self.sharing }
    }
}

/// You're in the call: which connection you are, what's for you, and who
/// else is there.
pub struct Entered {
    pub id: u64,
    pub rx: UnboundedReceiver<ToBrowser>,
    pub peers: Vec<CallPeer>,
}

impl VoiceHub {
    /// Puts `user` in `channel`'s call, unless it's full. Any other
    /// connection of theirs, to this call or another, is told it's been
    /// replaced and dropped, as being in a voice channel is one at a time.
    pub fn enter(&self, channel: Uuid, user: Uuid) -> Option<Entered> {
        let mut calls = self.calls.lock().unwrap();
        let others = calls.get(&channel).map_or(0, |call| call.keys().filter(|&&id| id != user).count());
        if others >= MAX_IN_CALL {
            return None;
        }
        for call in calls.values_mut() {
            if let Some(old) = call.remove(&user) {
                let _ = old.tx.send(ToBrowser::Replaced);
                // Rejoining the same call too: your browser starts over,
                // so the others should.
                broadcast(call, ToBrowser::Left { peer: user });
            }
        }
        calls.retain(|_, call| !call.is_empty());

        let call = calls.entry(channel).or_default();
        let mut peers: Vec<CallPeer> = call.iter().map(|(&id, conn)| conn.peer(id)).collect();
        peers.sort_by_key(|peer| peer.id);
        let (tx, rx) = unbounded_channel();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let conn = Connection { id, tx, muted: false, sharing: false };
        broadcast(call, ToBrowser::Joined { peer: conn.peer(user) });
        call.insert(user, conn);
        Some(Entered { id, rx, peers })
    }

    /// Takes connection `id` out of the call, if it's still the one there,
    /// and tells the others.
    pub fn leave(&self, channel: Uuid, user: Uuid, id: u64) {
        let mut calls = self.calls.lock().unwrap();
        let Some(call) = calls.get_mut(&channel) else {
            return;
        };
        if call.get(&user).is_some_and(|conn| conn.id == id) {
            call.remove(&user);
            broadcast(call, ToBrowser::Left { peer: user });
        }
        if call.is_empty() {
            calls.remove(&channel);
        }
    }

    /// Hangs up on `user` in `channel` (they left it, from any tab).
    pub fn kick(&self, channel: Uuid, user: Uuid) {
        let mut calls = self.calls.lock().unwrap();
        let Some(call) = calls.get_mut(&channel) else {
            return;
        };
        // Dropping the sender ends their websocket's loop.
        if call.remove(&user).is_some() {
            broadcast(call, ToBrowser::Left { peer: user });
        }
        if call.is_empty() {
            calls.remove(&channel);
        }
    }

    /// Hangs up on everyone in `channel` (it's been deleted).
    pub fn end(&self, channel: Uuid) {
        self.calls.lock().unwrap().remove(&channel);
    }

    /// Passes WebRTC setup from `from` to `to`, if they're both in the call.
    pub fn signal(&self, channel: Uuid, from: Uuid, to: Uuid, data: String) {
        let calls = self.calls.lock().unwrap();
        let Some(call) = calls.get(&channel) else {
            return;
        };
        if from != to
            && call.contains_key(&from)
            && let Some(conn) = call.get(&to)
        {
            let _ = conn.tx.send(ToBrowser::Signal { from, data });
        }
    }

    /// Notes whether `user` is muted and sharing their screen, and tells the
    /// others if that's changed.
    pub fn media(&self, channel: Uuid, user: Uuid, id: u64, muted: bool, sharing: bool) {
        let mut calls = self.calls.lock().unwrap();
        let Some(call) = calls.get_mut(&channel) else {
            return;
        };
        let Some(conn) = call.get_mut(&user).filter(|conn| conn.id == id) else {
            return;
        };
        if (conn.muted, conn.sharing) == (muted, sharing) {
            return;
        }
        (conn.muted, conn.sharing) = (muted, sharing);
        let peer = conn.peer(user);
        for (&other, conn) in call.iter() {
            if other != user {
                let _ = conn.tx.send(ToBrowser::Media { peer });
            }
        }
    }
}

fn broadcast(call: &HashMap<Uuid, Connection>, msg: ToBrowser) {
    for conn in call.values() {
        let _ = conn.tx.send(msg.clone());
    }
}

/// Google's public STUN server: the browser asks it what its own public
/// address is, to give to the others. It sees the browser's IP address,
/// as the privacy policy says.
pub const DEFAULT_STUN: &str = "stun:stun.l.google.com:19302";

/// The STUN and TURN servers browsers get, from the environment:
///
/// - `VOICE_STUN_URLS`: comma-separated; `DEFAULT_STUN` when unset, none
///   when set but empty.
/// - `VOICE_TURN_URLS`, `VOICE_TURN_USERNAME`, `VOICE_TURN_PASSWORD`: a
///   relay for when two browsers can't reach each other directly (some
///   office and mobile networks). Optional; without it those calls don't
///   connect.
pub fn ice_servers_from_env() -> Vec<IceServer> {
    let var = |name| env::var(name).ok();
    ice_servers(
        var("VOICE_STUN_URLS").as_deref(),
        var("VOICE_TURN_URLS").as_deref(),
        var("VOICE_TURN_USERNAME"),
        var("VOICE_TURN_PASSWORD"),
    )
}

fn ice_servers(stun: Option<&str>, turn: Option<&str>, username: Option<String>, password: Option<String>) -> Vec<IceServer> {
    let urls = |list: &str| list.split(',').map(str::trim).filter(|url| !url.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let mut servers = Vec::new();
    let stun = urls(stun.unwrap_or(DEFAULT_STUN));
    if !stun.is_empty() {
        servers.push(IceServer { urls: stun, username: None, credential: None });
    }
    let turn = urls(turn.unwrap_or(""));
    if !turn.is_empty() {
        servers.push(IceServer { urls: turn, username, credential: password });
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn drain(rx: &mut UnboundedReceiver<ToBrowser>) -> Vec<ToBrowser> {
        let mut out = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            out.push(msg);
        }
        out
    }

    #[test]
    fn joining_tells_the_others_and_lists_them() {
        let hub = VoiceHub::default();
        let lounge = user(100);
        let mut a = hub.enter(lounge, user(1)).unwrap();
        assert!(a.peers.is_empty());
        let b = hub.enter(lounge, user(2)).unwrap();
        assert_eq!(b.peers.iter().map(|p| p.id).collect::<Vec<_>>(), [user(1)]);
        let joined = CallPeer { id: user(2), muted: false, sharing: false };
        assert_eq!(drain(&mut a.rx), [ToBrowser::Joined { peer: joined }]);

        // Joining again (a reload) starts over: gone, then back.
        let old = b;
        let mut b = hub.enter(lounge, user(2)).unwrap();
        assert_eq!(drain(&mut a.rx), [ToBrowser::Left { peer: user(2) }, ToBrowser::Joined { peer: joined }]);
        let mut old_rx = old.rx;
        assert_eq!(drain(&mut old_rx), [ToBrowser::Replaced]);

        hub.signal(lounge, user(2), user(1), "offer".into());
        assert_eq!(drain(&mut a.rx), [ToBrowser::Signal { from: user(2), data: "offer".into() }]);

        hub.media(lounge, user(1), a.id, true, false);
        let muted = CallPeer { id: user(1), muted: true, sharing: false };
        assert_eq!(drain(&mut b.rx), [ToBrowser::Media { peer: muted }]);
        // The same again is nothing new.
        hub.media(lounge, user(1), a.id, true, false);
        assert!(drain(&mut b.rx).is_empty());

        hub.leave(lounge, user(1), a.id);
        assert_eq!(drain(&mut b.rx), [ToBrowser::Left { peer: user(1) }]);
    }

    #[test]
    fn signals_only_go_between_people_in_the_call() {
        let hub = VoiceHub::default();
        let (lounge, studio) = (user(100), user(200));
        let mut a = hub.enter(lounge, user(1)).unwrap();
        let _b = hub.enter(studio, user(2)).unwrap();
        // Someone in another call, or in none.
        hub.signal(lounge, user(2), user(1), "offer".into());
        hub.signal(lounge, user(3), user(1), "offer".into());
        assert!(drain(&mut a.rx).is_empty());
    }

    #[test]
    fn one_call_at_a_time() {
        let hub = VoiceHub::default();
        let (lounge, studio) = (user(100), user(200));
        let mut first = hub.enter(lounge, user(1)).unwrap();
        let mut other = hub.enter(lounge, user(2)).unwrap();
        drain(&mut first.rx);

        // Another tab, another call: the first is replaced, and the lounge
        // hears they've gone.
        let second = hub.enter(studio, user(1)).unwrap();
        assert_eq!(drain(&mut first.rx), [ToBrowser::Replaced]);
        assert_eq!(drain(&mut other.rx), [ToBrowser::Left { peer: user(1) }]);

        // The old tab's leave, landing late, leaves the new one be.
        hub.leave(studio, user(1), first.id);
        let mut third = hub.enter(studio, user(3)).unwrap();
        assert_eq!(third.peers.iter().map(|p| p.id).collect::<Vec<_>>(), [user(1)]);
        drain(&mut third.rx);
        hub.leave(studio, user(1), second.id);
        assert_eq!(drain(&mut third.rx), [ToBrowser::Left { peer: user(1) }]);
    }

    #[test]
    fn calls_fill_up() {
        let hub = VoiceHub::default();
        let lounge = user(100);
        let _in: Vec<Entered> = (0..MAX_IN_CALL as u128).map(|n| hub.enter(lounge, user(n)).unwrap()).collect();
        assert!(hub.enter(lounge, user(99)).is_none());
        // Someone already in can still rejoin.
        assert!(hub.enter(lounge, user(0)).is_some());
    }

    #[test]
    fn kicking_hangs_up() {
        let hub = VoiceHub::default();
        let lounge = user(100);
        let mut a = hub.enter(lounge, user(1)).unwrap();
        let mut b = hub.enter(lounge, user(2)).unwrap();
        drain(&mut a.rx);
        hub.kick(lounge, user(2));
        assert_eq!(drain(&mut a.rx), [ToBrowser::Left { peer: user(2) }]);
        // Their sender's gone, so their websocket's loop ends.
        assert!(b.rx.try_recv().is_err());
        assert!(b.rx.is_closed());
    }

    #[test]
    fn ice_servers_come_from_the_environment() {
        let stun_only = ice_servers(None, None, None, None);
        assert_eq!(stun_only, [IceServer { urls: vec![DEFAULT_STUN.into()], username: None, credential: None }]);
        assert!(ice_servers(Some(""), None, None, None).is_empty());

        let both = ice_servers(
            Some("stun:a.example:3478, stun:b.example:3478"),
            Some("turn:t.example:3478?transport=udp,turns:t.example:5349"),
            Some("ant".into()),
            Some("secret".into()),
        );
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].urls, ["stun:a.example:3478", "stun:b.example:3478"]);
        assert_eq!(both[1].urls, ["turn:t.example:3478?transport=udp", "turns:t.example:5349"]);
        assert_eq!(both[1].credential.as_deref(), Some("secret"));
    }
}
