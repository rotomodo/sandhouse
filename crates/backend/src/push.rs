//! Notifications outside the app: messages, inbox notices, friend requests
//! and messages in boards' channels (as each person's level there says,
//! `models::notify`), told to people who aren't looking.
//!
//! Triggers write a `push_notices` row for each person to tell as those
//! arrive (`migrations/*_push.sql`), whatever code path made them. Then:
//!
//! - **iOS**: the push job (`run`, one of `jobs`) sends each row to the
//!   person's devices through APNs (`Apns`), unless it was read before the
//!   job got to it. The app registers its device token
//!   (`api::push::register_device`) with its session, so signing out stops
//!   them.
//! - **The desktop apps** ask for what's new whenever their gateway says
//!   their badge counts changed (`api::push::recent`), and show it with the
//!   system's notifications, unless the window's open on it.
//!
//! Both say it the same way (`render`). See docs/guides/notifications.md.

use std::{
    env,
    sync::Mutex,
    time::{Duration, Instant},
};

use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
use models::{inbox::NoticeKind, push::PushNotice};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgPool, postgres::PgListener};

use crate::{
    db::{self, push::NoticeRow},
    locks::MutexExt,
};

/// The app's bundle id, which pushes are addressed to.
const TOPIC: &str = "app.sandhouse";
/// The postgres channel the triggers notify on.
const CHANNEL: &str = "push_notices";
/// How often the job looks anyway, in case it missed a notify.
const POLL: Duration = Duration::from_secs(30);
/// Rows sent per round.
const BATCH: i64 = 100;
/// Message text past this is cut, as lock screens do anyway.
const BODY_CHARS: usize = 180;
/// How many days rows are kept.
const KEEP_DAYS: i32 = 3;

/// How a row reads, and where it goes. `None` for rows that can't be said
/// (a notice kind this server doesn't know).
pub fn render(row: &NoticeRow) -> Option<PushNotice> {
    let who = row.who.as_deref().unwrap_or("Someone");
    let (title, body, path, thread) = if let Some(chat) = row.conversation_id {
        // A direct chat's (a channel on no board).
        let title = if row.request { format!("Message request from {who}") } else { who.to_owned() };
        let text = row.message.as_deref().unwrap_or_default();
        let text = if text.trim().is_empty() { "sent a file" } else { text };
        let body = match row.channel_thread_id {
            Some(_) => format!("{who} replied: {text}"),
            None => text.to_owned(),
        };
        (title, cut(&body, BODY_CHARS), format!("/messages/{chat}"), chat.to_string())
    } else if let Some(channel) = row.channel_id {
        let board = row.board_id?;
        let board_name = row.board_name.as_deref().unwrap_or("A board");
        let title = match row.channel_name.as_deref().unwrap_or_default() {
            "" if row.channel_is_chat => format!("Chat · {board_name}"),
            name if row.channel_is_chat => format!("{name} · {board_name}"),
            name => format!("#{name} · {board_name}"),
        };
        let text = row.message.as_deref().unwrap_or_default();
        let text = if text.trim().is_empty() { "sent a file" } else { text };
        let (body, path) = match row.channel_thread_id {
            Some(thread) => (format!("{who} replied: {text}"), format!("/boards/{board}/c/{channel}/t/{thread}")),
            None => (format!("{who}: {text}"), format!("/boards/{board}/c/{channel}")),
        };
        (title, cut(&body, BODY_CHARS), path, channel.to_string())
    } else if row.friend {
        (
            "Friend request".to_owned(),
            format!("{who} wants to be friends"),
            "/messages".to_owned(),
            "friends".to_owned(),
        )
    } else {
        let board = row.board_id?;
        let name = row.board_name.clone().unwrap_or_else(|| "A board".to_owned());
        let kind = NoticeKind::from_slug(row.kind.as_deref()?)?;
        let meeting = row.meeting_title.as_deref().unwrap_or("A meeting");
        let (body, path) = match kind {
            NoticeKind::MemberJoined => (format!("{who} joined"), format!("/boards/{board}")),
            NoticeKind::JoinRequest => (format!("{who} asked to join"), format!("/boards/{board}")),
            NoticeKind::BoardInvite => (format!("{who} invited you to join"), "/inbox".to_owned()),
            NoticeKind::WorkItem | NoticeKind::WorkItemComment => {
                let item = match (row.work_item_number, row.work_item_title.as_deref()) {
                    (Some(number), Some(title)) => format!("#{number} {title}"),
                    _ => "a work item".to_owned(),
                };
                let path = match row.work_item_number {
                    Some(number) => format!("/boards/{board}/items/{number}"),
                    None => format!("/boards/{board}"),
                };
                match kind {
                    NoticeKind::WorkItem => (format!("{who} added {item}"), path),
                    _ => (format!("{who} commented on {item}"), path),
                }
            }
            NoticeKind::Meeting => (format!("{who} scheduled {meeting}"), format!("/boards/{board}/meetings")),
            NoticeKind::MeetingSoon => (format!("{meeting} starts soon"), format!("/boards/{board}/meetings")),
        };
        (name, body, path, board.to_string())
    };
    Some(PushNotice { id: row.id, title, body, path, thread })
}

/// `text` on one line, at most `chars` characters, with an ellipsis if cut.
fn cut(text: &str, chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= chars {
        return line;
    }
    let kept: String = line.chars().take(chars - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The number on the app's icon: everything waiting, as the top bar's dots
/// count it (`db::inbox::counts`).
async fn badge(db: &PgPool, user: uuid::Uuid) -> sqlx::Result<i64> {
    let counts = db::inbox::counts(db, user).await?;
    Ok(counts.inbox + counts.messages())
}

/// Sends pushes, for good: woken by the triggers' notify, and every
/// `POLL` anyway. `direct` is for listening, which needs a connection of
/// its own (not PgBouncer's). Without APNs set up it still marks rows done,
/// so they don't pile up; the desktop apps read them all the same.
pub async fn run(db: PgPool, direct: PgPool) {
    let apns = Apns::from_env();
    let mut listener = match PgListener::connect_with(&direct).await {
        Ok(mut listener) => match listener.listen(CHANNEL).await {
            Ok(()) => Some(listener),
            Err(err) => {
                tracing::warn!("listening for push notices: {err}; looking every {}s instead", POLL.as_secs());
                None
            }
        },
        Err(err) => {
            tracing::warn!("listening for push notices: {err}; looking every {}s instead", POLL.as_secs());
            None
        }
    };
    let mut round = 0u64;
    loop {
        if let Err(err) = send_waiting(&db, apns.as_ref()).await {
            tracing::warn!("sending pushes: {err}");
        }
        // About once an hour.
        if round.is_multiple_of(120) {
            match db::push::prune(&db, KEEP_DAYS).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "pruned old push notices"),
                Err(err) => tracing::warn!("pruning push notices: {err}"),
            }
        }
        round += 1;
        match listener.as_mut() {
            // A notify, or the poll's time, whichever's first. A dropped
            // connection comes back on the next recv.
            Some(listener) => {
                let _ = tokio::time::timeout(POLL, listener.recv()).await;
            }
            None => tokio::time::sleep(POLL).await,
        }
    }
}

/// One round: everything not pushed yet.
async fn send_waiting(db: &PgPool, apns: Option<&Apns>) -> sqlx::Result<()> {
    loop {
        let rows = db::push::unpushed(db, BATCH).await?;
        if rows.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        if let Some(apns) = apns {
            for row in rows.iter().filter(|row| !row.read) {
                let Some(notice) = render(row) else { continue };
                let devices = db::push::devices(db, row.user_id).await?;
                if devices.is_empty() {
                    continue;
                }
                let badge = badge(db, row.user_id).await.unwrap_or(0);
                for device in devices {
                    match apns.send(&device, &notice, badge).await {
                        Ok(()) => {}
                        Err(Failure::Gone) => {
                            tracing::info!("APNs says a device token is gone; forgetting it");
                            db::push::forget_device(db, &device.token).await?;
                        }
                        Err(Failure::Other(err)) => tracing::warn!("pushing to a device: {err}"),
                    }
                }
            }
        }
        db::push::mark_pushed(db, &ids).await?;
        if (ids.len() as i64) < BATCH {
            return Ok(());
        }
    }
}

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Why a push didn't go.
#[derive(Debug)]
enum Failure {
    /// The token's no good any more (the app was deleted, or it was never
    /// one): stop using it.
    Gone,
    Other(Error),
}

impl<E: Into<Error>> From<E> for Failure {
    fn from(err: E) -> Self {
        Failure::Other(err.into())
    }
}

/// Apple's push service, authenticated with a token signed with our `.p8`
/// key (one with Apple Push Notifications enabled).
pub struct Apns {
    http: reqwest::Client,
    team_id: String,
    key_id: String,
    key: EncodingKey,
    /// The signed token and when it was made: APNs wants one between 20
    /// and 60 minutes old, reused, not one per push.
    token: Mutex<Option<(Instant, String)>>,
}

/// How long a token is reused.
const TOKEN_FOR: Duration = Duration::from_secs(45 * 60);

impl Apns {
    /// `None` (with a log line) unless APPLE_KEY_ID, APPLE_PRIVATE_KEY and
    /// APPLE_TEAM_ID are set and the key works. The same key as Sign in with
    /// Apple's, with Apple Push Notifications ticked on it too.
    pub fn from_env() -> Option<Self> {
        let vars = ["APPLE_KEY_ID", "APPLE_PRIVATE_KEY", "APPLE_TEAM_ID"]
            .map(|name| env::var(name).ok().filter(|value| !value.trim().is_empty()));
        let [Some(key_id), Some(private_key), Some(team_id)] = vars else {
            tracing::warn!("APPLE_KEY_ID / APPLE_PRIVATE_KEY / APPLE_TEAM_ID not set; no pushes to iOS");
            return None;
        };
        match Self::new(team_id, key_id, &private_key) {
            Ok(apns) => Some(apns),
            Err(err) => {
                tracing::error!("no pushes to iOS, APPLE_PRIVATE_KEY doesn't work: {err}");
                None
            }
        }
    }

    fn new(team_id: String, key_id: String, private_key: &str) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .http2_prior_knowledge()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()?;
        let key = EncodingKey::from_ec_pem(crate::auth::apple::key_pem(private_key).as_bytes())?;
        let apns = Self { http, team_id, key_id, key, token: Mutex::new(None) };
        apns.token()?;
        Ok(apns)
    }

    /// The token to send with, made again once it's `TOKEN_FOR` old.
    fn token(&self) -> Result<String, Error> {
        let mut cached = self.token.locked();
        if let Some((made, token)) = cached.as_ref()
            && made.elapsed() < TOKEN_FOR
        {
            return Ok(token.clone());
        }
        #[derive(Serialize)]
        struct Claims<'a> {
            iss: &'a str,
            iat: u64,
        }
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.key_id.clone());
        let token = encode(&header, &Claims { iss: &self.team_id, iat: get_current_timestamp() }, &self.key)?;
        *cached = Some((Instant::now(), token.clone()));
        Ok(token)
    }

    /// Pushes `notice` to `device`, with the icon's number at `badge`.
    async fn send(&self, device: &db::push::Device, notice: &PushNotice, badge: i64) -> Result<(), Failure> {
        let host = if device.sandbox { "https://api.sandbox.push.apple.com" } else { "https://api.push.apple.com" };
        let response = self
            .http
            .post(format!("{host}/3/device/{}", device.token))
            .bearer_auth(self.token()?)
            .header("apns-topic", TOPIC)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            // Worth nothing after a day.
            .header("apns-expiration", (get_current_timestamp() + 24 * 60 * 60).to_string())
            .header("content-type", "application/json")
            .body(payload(notice, badge).to_string())
            .send()
            .await?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        let gone = status == 410 || body.contains("BadDeviceToken") || body.contains("DeviceTokenNotForTopic");
        if gone {
            return Err(Failure::Gone);
        }
        // Apple refuses a token it thinks is stale: make a new one next time.
        if body.contains("ExpiredProviderToken") {
            *self.token.locked() = None;
        }
        Err(Failure::Other(format!("APNs answered {status}: {body}").into()))
    }
}

/// What's sent: the alert, the badge and sound, the conversation or board
/// to group it under, and where tapping it goes (`path`, read by the app).
fn payload(notice: &PushNotice, badge: i64) -> serde_json::Value {
    json!({
        "aps": {
            "alert": { "title": notice.title, "body": notice.body },
            "badge": badge,
            "sound": "default",
            "thread-id": notice.thread,
        },
        "path": notice.path,
    })
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn message(request: bool) -> NoticeRow {
        NoticeRow {
            id: 7,
            who: Some("ada".into()),
            conversation_id: Some(Uuid::nil()),
            message: Some("Hi!\nAre you free\tlater?".into()),
            request,
            ..Default::default()
        }
    }

    #[test]
    fn messages_are_from_their_sender_on_one_line() {
        let notice = render(&message(false)).unwrap();
        assert_eq!(notice.title, "ada");
        assert_eq!(notice.body, "Hi! Are you free later?");
        assert_eq!(notice.path, format!("/messages/{}", Uuid::nil()));
        assert_eq!(render(&message(true)).unwrap().title, "Message request from ada");
    }

    #[test]
    fn direct_chats_go_to_messages_not_a_board() {
        // As the queries fill it in: the direct chat is a channel too.
        let chat = Uuid::from_u128(5);
        let row = NoticeRow {
            conversation_id: Some(chat),
            channel_id: Some(chat),
            channel_is_chat: true,
            message: Some(String::new()),
            ..message(false)
        };
        let notice = render(&row).unwrap();
        assert_eq!((notice.title.as_str(), notice.body.as_str()), ("ada", "sent a file"));
        assert_eq!(notice.path, format!("/messages/{chat}"));
        let reply = render(&NoticeRow { channel_thread_id: Some(Uuid::from_u128(6)), ..row }).unwrap();
        assert_eq!(reply.body, "ada replied: sent a file");
    }

    #[test]
    fn notices_name_the_board_and_go_to_it() {
        let board = Uuid::from_u128(1);
        let row = NoticeRow {
            who: None,
            kind: Some("work_item".into()),
            board_id: Some(board),
            board_name: Some("Rockets".into()),
            work_item_number: Some(12),
            work_item_title: Some("Fuel".into()),
            ..Default::default()
        };
        let notice = render(&row).unwrap();
        assert_eq!(notice.title, "Rockets");
        assert_eq!(notice.body, "Someone added #12 Fuel");
        assert_eq!(notice.path, format!("/boards/{board}/items/12"));

        let comment = NoticeRow { kind: Some("work_item_comment".into()), ..row.clone() };
        assert_eq!(render(&comment).unwrap().body, "Someone commented on #12 Fuel");

        let soon =
            NoticeRow { kind: Some("meeting_soon".into()), meeting_title: Some("Standup".into()), ..row.clone() };
        assert_eq!(render(&soon).unwrap().body, "Standup starts soon");
        let unknown = NoticeRow { kind: Some("something_new".into()), ..row };
        assert!(render(&unknown).is_none());
    }

    #[test]
    fn channel_messages_name_the_channel_and_go_to_it() {
        let (board, channel) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let row = NoticeRow {
            who: Some("ada".into()),
            message: Some("Level 3\nis done".into()),
            board_id: Some(board),
            board_name: Some("Rockets".into()),
            channel_id: Some(channel),
            channel_name: Some("general".into()),
            ..Default::default()
        };
        let notice = render(&row).unwrap();
        assert_eq!(notice.title, "#general · Rockets");
        assert_eq!(notice.body, "ada: Level 3 is done");
        assert_eq!(notice.path, format!("/boards/{board}/c/{channel}"));

        let thread = Uuid::from_u128(3);
        let reply = NoticeRow { channel_thread_id: Some(thread), ..row.clone() };
        let notice = render(&reply).unwrap();
        assert_eq!(notice.body, "ada replied: Level 3 is done");
        assert_eq!(notice.path, format!("/boards/{board}/c/{channel}/t/{thread}"));

        let chat =
            NoticeRow { channel_name: Some(String::new()), channel_is_chat: true, message: Some(String::new()), ..row };
        let notice = render(&chat).unwrap();
        assert_eq!((notice.title.as_str(), notice.body.as_str()), ("Chat · Rockets", "ada: sent a file"));
    }

    #[test]
    fn friend_requests_say_who() {
        let row = NoticeRow { who: Some("grace".into()), friend: true, ..Default::default() };
        let notice = render(&row).unwrap();
        assert_eq!((notice.title.as_str(), notice.body.as_str()), ("Friend request", "grace wants to be friends"));
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("abcdefghijkl", 5), "abcd…");
    }

    #[test]
    fn the_payload_carries_the_path_for_the_app() {
        let notice = render(&message(false)).unwrap();
        let payload = payload(&notice, 3);
        assert_eq!(payload["aps"]["badge"], 3);
        assert_eq!(payload["aps"]["alert"]["title"], "ada");
        assert_eq!(payload["path"], notice.path);
    }
}
