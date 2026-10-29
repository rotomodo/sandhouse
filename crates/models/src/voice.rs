//! Voice calls: what a browser in a voice channel and the server say to each
//! other over the call's websocket (`api::channels::voice_call`).
//!
//! Audio and screens go straight between the browsers in the channel
//! (WebRTC, peer to peer). The server only passes along what the browsers
//! need to find each other (offers, answers and ICE candidates, opaque to
//! it) and who's muted or showing their screen.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The most people in one voice channel. Everyone sends their audio to
/// everyone else, so more than this gets heavy on an ordinary connection.
pub const MAX_IN_CALL: usize = 8;

/// The largest piece of WebRTC setup the server passes on. A description
/// with audio and a screen is a few kilobytes.
pub const MAX_SIGNAL_BYTES: usize = 64 * 1024;

/// How often the browser pings, in seconds. The proxy in front closes a
/// websocket that's been quiet for a minute, and the server one that
/// hasn't pinged in `CALL_TIMEOUT_SECS`.
pub const PING_SECS: u32 = 20;
pub const CALL_TIMEOUT_SECS: u64 = 60;

/// A STUN or TURN server for the browsers to find a way to each other
/// through, as `RTCPeerConnection` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

/// Someone else in the call.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallPeer {
    pub id: Uuid,
    pub muted: bool,
    pub sharing: bool,
}

/// From the browser.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToServer {
    /// WebRTC setup for one other person in the call.
    Signal { to: Uuid, data: String },
    /// Whether you're muted and showing your screen, for everyone else.
    Media { muted: bool, sharing: bool },
    Ping,
}

/// From the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToBrowser {
    /// You're in: who you are, how to reach the others, and who they are.
    Welcome { you: Uuid, ice: Vec<IceServer>, peers: Vec<CallPeer> },
    Joined { peer: CallPeer },
    Left { peer: Uuid },
    Signal { from: Uuid, data: String },
    Media { peer: CallPeer },
    Pong,
    /// The channel has `MAX_IN_CALL` people in it already.
    Full,
    /// You joined this call from somewhere else (another tab): this one's
    /// done.
    Replaced,
}
