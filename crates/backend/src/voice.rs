//! Voice calls go through LiveKit, a media server in its own container
//! (docs/guides/voice.md): each browser sends its microphone and screen to
//! it once, and it passes them on to everyone else in the room. Each voice
//! channel is a room, named by the channel's id; each person is in it as
//! their user id.
//!
//! The app holds no call state. It decides who gets into a room (a token,
//! good for a few minutes, minted when someone joins the channel:
//! `ticket`) and takes people out of rooms through LiveKit's API: when they
//! leave, move, are taken off the board, or the channel goes. The jobs
//! sweep each room every few seconds besides (`jobs::voice_rooms`), so
//! nobody stays in one without showing up in the channel (`voice_presence`).
//!
//! LiveKit itself ends someone's older connection when they join the same
//! room again (another device), as their user id is taken.

use std::{env, time::Duration};

use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::voice::VoiceTicket;

/// How long a join token lets someone in for, in seconds. Only joining
/// needs it: once in, LiveKit renews it itself.
const TICKET_SECS: u64 = 5 * 60;

/// How long a token for LiveKit's API lasts, in seconds.
const ADMIN_SECS: u64 = 60;

/// LiveKit: where browsers reach it, where the app does, and the key both
/// sign tokens with. `None` inside until it's set up (`LIVEKIT_API_KEY` and
/// the rest), and then nobody can join a voice channel.
pub struct Livekit {
    config: Option<Config>,
    http: reqwest::Client,
}

struct Config {
    /// What browsers connect to: `LIVEKIT_PUBLIC_URL`, or `PUBLIC_URL`'s
    /// `/livekit` (nginx passes it on) as a websocket address.
    public_url: String,
    /// What the app calls LiveKit's API at, on the containers' network
    /// (`LIVEKIT_URL`, `http://livekit:7880`).
    api_url: String,
    key: String,
    secret: String,
}

#[derive(Debug)]
pub enum VoiceError {
    /// `LIVEKIT_API_KEY` and `LIVEKIT_API_SECRET` aren't set.
    NotSetUp,
    Token(jsonwebtoken::errors::Error),
    Http(reqwest::Error),
    /// LiveKit answered, but not with what was asked for.
    Refused {
        status: u16,
        body: String,
    },
}

impl std::fmt::Display for VoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VoiceError::NotSetUp => f.write_str("voice isn't set up on this server"),
            VoiceError::Token(err) => write!(f, "signing a voice token: {err}"),
            VoiceError::Http(err) => write!(f, "calling LiveKit: {err}"),
            VoiceError::Refused { status, body } => write!(f, "LiveKit said {status}: {body}"),
        }
    }
}

impl std::error::Error for VoiceError {}

impl From<jsonwebtoken::errors::Error> for VoiceError {
    fn from(err: jsonwebtoken::errors::Error) -> Self {
        VoiceError::Token(err)
    }
}

impl From<reqwest::Error> for VoiceError {
    fn from(err: reqwest::Error) -> Self {
        VoiceError::Http(err)
    }
}

/// The permissions in a LiveKit token (its `video` claim).
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Grant<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    room: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_join: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_admin: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_list: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_publish: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_subscribe: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_publish_data: Option<bool>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    can_publish_sources: &'a [&'a str],
    #[serde(skip_serializing_if = "Option::is_none")]
    can_update_own_metadata: Option<bool>,
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    sub: &'a str,
    nbf: u64,
    exp: u64,
    video: Grant<'a>,
}

/// A room LiveKit has open.
#[derive(Debug, Deserialize)]
pub struct Room {
    pub name: String,
    #[serde(default, alias = "numParticipants")]
    pub num_participants: u32,
}

#[derive(Deserialize)]
struct Rooms {
    #[serde(default)]
    rooms: Vec<Room>,
}

#[derive(Deserialize)]
struct Participant {
    identity: String,
}

#[derive(Deserialize)]
struct Participants {
    #[serde(default)]
    participants: Vec<Participant>,
}

impl Livekit {
    /// From the environment: `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET`,
    /// `LIVEKIT_URL` (the API, default `http://livekit:7880`) and
    /// `LIVEKIT_PUBLIC_URL` (for browsers, default `public_url`'s
    /// `/livekit`).
    pub fn from_env(public_url: &str) -> anyhow::Result<Self> {
        let var =
            |name| env::var(name).ok().map(|value: String| value.trim().to_owned()).filter(|value| !value.is_empty());
        let config = match (var("LIVEKIT_API_KEY"), var("LIVEKIT_API_SECRET")) {
            (Some(key), Some(secret)) => Some(Config {
                public_url: var("LIVEKIT_PUBLIC_URL").unwrap_or_else(|| browser_url(public_url)),
                api_url: var("LIVEKIT_URL")
                    .unwrap_or_else(|| "http://livekit:7880".into())
                    .trim_end_matches('/')
                    .to_owned(),
                key,
                secret,
            }),
            _ => {
                tracing::warn!("LIVEKIT_API_KEY and LIVEKIT_API_SECRET aren't set, so nobody can join a voice channel");
                None
            }
        };
        let http = reqwest::Client::builder()
            // Only ever LiveKit, on our own network.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self { config, http })
    }

    pub fn is_set_up(&self) -> bool {
        self.config.is_some()
    }

    /// Where LiveKit answers its healthcheck (`/isalive`), when it's set up.
    pub fn health_url(&self) -> Option<String> {
        self.config.as_ref().map(|config| format!("{}/", config.api_url))
    }

    /// Lets `user` into `channel`'s room for the next few minutes: to talk,
    /// listen and show their screen (with its sound), nothing else.
    pub fn ticket(&self, channel: Uuid, user: Uuid) -> Result<VoiceTicket, VoiceError> {
        let config = self.config.as_ref().ok_or(VoiceError::NotSetUp)?;
        let (room, identity) = (channel.to_string(), user.to_string());
        let grant = Grant {
            room: &room,
            room_join: true,
            can_publish: Some(true),
            can_subscribe: Some(true),
            can_publish_data: Some(false),
            can_publish_sources: &["microphone", "screen_share", "screen_share_audio"],
            can_update_own_metadata: Some(false),
            ..Grant::default()
        };
        let token = config.sign(&identity, grant, TICKET_SECS)?;
        Ok(VoiceTicket { url: config.public_url.clone(), token })
    }

    /// Takes `user` out of `channel`'s room, if they're in it.
    pub async fn remove(&self, channel: Uuid, user: Uuid) -> Result<(), VoiceError> {
        self.remove_from(&channel.to_string(), &user.to_string()).await
    }

    /// Takes `identity` out of `room`, if they're in it.
    pub async fn remove_from(&self, room: &str, identity: &str) -> Result<(), VoiceError> {
        let body = serde_json::json!({ "room": room, "identity": identity });
        match self.call("RemoveParticipant", Some(room), body).await {
            // Not in it.
            Err(VoiceError::Refused { status: 404, .. }) => Ok(()),
            other => other.map(drop),
        }
    }

    /// Ends `channel`'s room, taking everyone out (it's been deleted).
    pub async fn end(&self, channel: Uuid) -> Result<(), VoiceError> {
        self.end_room(&channel.to_string()).await
    }

    pub async fn end_room(&self, room: &str) -> Result<(), VoiceError> {
        match self.call("DeleteRoom", Some(room), serde_json::json!({ "room": room })).await {
            Err(VoiceError::Refused { status: 404, .. }) => Ok(()),
            other => other.map(drop),
        }
    }

    /// Hangs up on `user` in `channel` (they left it, moved, or were taken
    /// off the board). Only logs what goes wrong: the jobs' sweep takes
    /// them out soon anyway (`jobs::voice_rooms`).
    pub async fn hang_up(&self, channel: Uuid, user: Uuid) {
        if self.is_set_up()
            && let Err(err) = self.remove(channel, user).await
        {
            tracing::warn!(%channel, %user, "hanging up a voice call: {err}");
        }
    }

    /// Ends `channel`'s call, for everyone in it (it's been deleted). Only
    /// logs what goes wrong, as `hang_up`.
    pub async fn close(&self, channel: Uuid) {
        if self.is_set_up()
            && let Err(err) = self.end(channel).await
        {
            tracing::warn!(%channel, "ending a voice call: {err}");
        }
    }

    /// The rooms open now, with anyone in them.
    pub async fn rooms(&self) -> Result<Vec<Room>, VoiceError> {
        let rooms: Rooms = serde_json::from_value(self.call("ListRooms", None, serde_json::json!({})).await?)
            .map_err(|err| VoiceError::Refused { status: 200, body: err.to_string() })?;
        Ok(rooms.rooms)
    }

    /// Who's in `room`, by identity: user ids, or whatever else someone
    /// managed to join as.
    pub async fn participants(&self, room: &str) -> Result<Vec<String>, VoiceError> {
        let found = self.call("ListParticipants", Some(room), serde_json::json!({ "room": room })).await;
        let found: Participants = match found {
            // Closed since it was listed.
            Err(VoiceError::Refused { status: 404, .. }) => return Ok(Vec::new()),
            found => serde_json::from_value(found?)
                .map_err(|err| VoiceError::Refused { status: 200, body: err.to_string() })?,
        };
        Ok(found.participants.into_iter().map(|participant| participant.identity).collect())
    }

    /// Calls `method` of LiveKit's room service (Twirp, JSON over POST),
    /// as an admin of `room`, or able to list them all with none.
    async fn call(
        &self,
        method: &str,
        room: Option<&str>,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, VoiceError> {
        let config = self.config.as_ref().ok_or(VoiceError::NotSetUp)?;
        let grant = match room {
            Some(room) => Grant { room, room_admin: true, ..Grant::default() },
            None => Grant { room_list: true, ..Grant::default() },
        };
        let token = config.sign("", grant, ADMIN_SECS)?;
        let response = self
            .http
            .post(format!("{}/twirp/livekit.RoomService/{method}", config.api_url))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            // Twirp's "not_found" comes as 404.
            return Err(VoiceError::Refused { status: status.as_u16(), body: body.chars().take(300).collect() });
        }
        Ok(response.json().await?)
    }
}

impl Config {
    fn sign(&self, identity: &str, video: Grant<'_>, secs: u64) -> Result<String, VoiceError> {
        let now = get_current_timestamp();
        // A little early, for a clock that's a little behind.
        let claims = Claims { iss: &self.key, sub: identity, nbf: now.saturating_sub(10), exp: now + secs, video };
        Ok(encode(&Header::new(Algorithm::HS256), &claims, &EncodingKey::from_secret(self.secret.as_bytes()))?)
    }
}

/// `public_url`'s `/livekit`, as a websocket address.
fn browser_url(public_url: &str) -> String {
    let base = public_url.trim_end_matches('/');
    let base = match base.split_once("://") {
        Some(("https", rest)) => format!("wss://{rest}"),
        Some((_, rest)) => format!("ws://{rest}"),
        None => format!("ws://{base}"),
    };
    format!("{base}/livekit")
}

/// Which of `identities`, in a room, shouldn't be: anyone who isn't one of
/// `present`, the people in its channel as the board sees them.
pub fn intruders(identities: Vec<String>, present: &[Uuid]) -> Vec<String> {
    identities
        .into_iter()
        .filter(|identity| identity.parse::<Uuid>().map_or(true, |user| !present.contains(&user)))
        .collect()
}

#[cfg(test)]
mod tests {
    use jsonwebtoken::{DecodingKey, Validation, decode};

    use super::*;

    fn livekit() -> Livekit {
        let config = Config {
            public_url: "wss://example.com/livekit".into(),
            api_url: "http://livekit:7880".into(),
            key: "key".into(),
            secret: "a secret long enough to sign with".into(),
        };
        Livekit { config: Some(config), http: reqwest::Client::new() }
    }

    #[test]
    fn tickets_let_you_into_your_channel_only() {
        let (channel, user) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let ticket = livekit().ticket(channel, user).unwrap();
        assert_eq!(ticket.url, "wss://example.com/livekit");

        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&["key"]);
        validation.set_required_spec_claims(&["exp", "nbf", "iss", "sub"]);
        let claims = decode::<serde_json::Value>(
            &ticket.token,
            &DecodingKey::from_secret(b"a secret long enough to sign with"),
            &validation,
        )
        .unwrap()
        .claims;
        assert_eq!(claims["sub"], user.to_string());
        let video = &claims["video"];
        assert_eq!(video["room"], channel.to_string());
        assert_eq!(video["roomJoin"], true);
        assert_eq!(video["canPublishData"], false);
        assert_eq!(video["canPublishSources"], serde_json::json!(["microphone", "screen_share", "screen_share_audio"]));
        assert!(video.get("roomAdmin").is_none());
    }

    #[test]
    fn not_set_up_lets_nobody_in() {
        let livekit = Livekit { config: None, http: reqwest::Client::new() };
        assert!(matches!(livekit.ticket(Uuid::nil(), Uuid::nil()), Err(VoiceError::NotSetUp)));
    }

    #[test]
    fn browsers_reach_it_beside_the_site() {
        assert_eq!(browser_url("https://sandhouse.app"), "wss://sandhouse.app/livekit");
        assert_eq!(browser_url("http://localhost:8035/"), "ws://localhost:8035/livekit");
    }

    #[test]
    fn only_people_in_the_channel_stay() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let found = vec![a.to_string(), b.to_string(), "someone".into()];
        assert_eq!(intruders(found, &[a]), [b.to_string(), "someone".to_owned()]);
    }
}
