//! Webhooks (`backend::actions::webhooks`, `db::webhooks`): made and
//! changed by those who manage the board's integrations, posting as an app
//! of their own, and threading messages that share a key.

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, channels},
    webhooks::Incoming,
};
use models::{
    channel::{ChannelKind, ChannelMessage},
    webhook::{MadeWebhook, WebhookInput},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    user,
};

fn input(channel: Uuid, name: &str) -> WebhookInput {
    WebhookInput { channel_id: channel, name: name.to_owned() }
}

fn incoming(body: &str, thread_key: Option<&str>) -> Incoming {
    Incoming { body: body.to_owned(), thread_key: thread_key.map(str::to_owned) }
}

/// The secret at the end of a webhook's address.
fn secret(made: &MadeWebhook) -> String {
    made.url.rsplit('/').next().unwrap().to_owned()
}

async fn text_channel(pool: &PgPool, board: Uuid) -> Uuid {
    let all = channels::list(pool, board).await.unwrap();
    all.into_iter().find(|channel| channel.kind == ChannelKind::Text).unwrap().id
}

async fn post(state: &backend::state::AppState, made: &MadeWebhook, body: &str, key: Option<&str>) -> ChannelMessage {
    actions::webhooks::post(state, made.webhook.id, &secret(made), incoming(body, key)).await.unwrap()
}

fn bad_request<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(message)) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

#[sqlx::test]
async fn only_those_who_manage_integrations_make_and_change_webhooks(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let general = text_channel(&pool, board).await;
    let art = channels::create(&pool, board, ChannelKind::Text, "art").await.unwrap().id;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let collaborator = Actor::app(&state, &signed_in(priya.clone()));

    // A collaborator can't, by default.
    forbidden(actions::webhooks::list(&collaborator, board).await);
    forbidden(actions::webhooks::create(&collaborator, board, input(general, "Uptime")).await);

    let made = actions::webhooks::create(&owner, board, input(general, "  Uptime ")).await.unwrap();
    assert!(made.url.starts_with(&format!("http://test.invalid/api/webhooks/{}/", made.webhook.id)));
    assert_eq!(made.webhook.name, "Uptime");
    assert_eq!(made.webhook.channel_id, general);
    assert_eq!(made.webhook.created_by.as_ref().map(|by| by.id), Some(maya.id));
    assert_eq!(actions::webhooks::list(&owner, board).await.unwrap(), std::slice::from_ref(&made.webhook));

    // Only into one of the board's text channels.
    let lounge =
        channels::list(&pool, board).await.unwrap().into_iter().find(|c| c.kind == ChannelKind::Voice).unwrap();
    bad_request(actions::webhooks::create(&owner, board, input(lounge.id, "Voice")).await);
    let other = board_with(&pool, maya.id, &[]).await;
    let elsewhere = text_channel(&pool, other).await;
    bad_request(actions::webhooks::create(&owner, board, input(elsewhere, "Elsewhere")).await);
    bad_request(actions::webhooks::update(&owner, board, made.webhook.id, input(elsewhere, "Uptime")).await);
    bad_request(actions::webhooks::create(&owner, board, input(general, "   ")).await);

    // Renamed and moved; what it posted before reads with the new name.
    let first = post(&state, &made, "Before", None).await;
    let changed = actions::webhooks::update(&owner, board, made.webhook.id, input(art, "Alerts")).await.unwrap();
    assert_eq!((changed.name.as_str(), changed.channel_id), ("Alerts", art));
    let earlier = channels::messages(&pool, general, None, 10).await.unwrap();
    assert_eq!(earlier[0].id, first.id);
    assert_eq!(earlier[0].author.username.as_deref(), Some("Alerts"));
    assert_eq!(post(&state, &made, "After", None).await.channel_id, art);

    // A new address: the old one stops working.
    let fresh = actions::webhooks::reset(&owner, board, made.webhook.id).await.unwrap();
    assert_ne!(secret(&fresh), secret(&made));
    let old = actions::webhooks::post(&state, made.webhook.id, &secret(&made), incoming("Old", None)).await;
    assert!(matches!(old, Err(ActionError::NotFound(_))), "{old:?}");
    post(&state, &fresh, "New", None).await;
    assert!(actions::webhooks::list(&owner, board).await.unwrap()[0].last_used_at.is_some());

    // Not on another board, and deleting keeps what it posted.
    assert!(matches!(actions::webhooks::delete(&owner, other, made.webhook.id).await, Err(ActionError::NotFound(_))));
    actions::webhooks::delete(&owner, board, made.webhook.id).await.unwrap();
    assert!(actions::webhooks::list(&owner, board).await.unwrap().is_empty());
    let after = actions::webhooks::post(&state, made.webhook.id, &secret(&fresh), incoming("Gone", None)).await;
    assert!(matches!(after, Err(ActionError::NotFound(_))), "{after:?}");
    assert_eq!(channels::messages(&pool, art, None, 10).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn a_board_has_a_limited_number_of_webhooks(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let general = text_channel(&pool, board).await;
    for n in 0..2 {
        let made = db::webhooks::create(&pool, board, general, &format!("Hook {n}"), maya.id, &[n], 2).await.unwrap();
        assert!(made.is_ok());
    }
    let third = db::webhooks::create(&pool, board, general, "Hook 2", maya.id, &[2], 2).await.unwrap();
    assert_eq!(third, Err(db::webhooks::Refused::TooMany));
}

#[sqlx::test]
async fn messages_with_one_thread_key_go_in_one_thread(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let general = text_channel(&pool, board).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let made = actions::webhooks::create(&owner, board, input(general, "Uptime")).await.unwrap();

    let down = post(&state, &made, "API is down", Some("incident-1")).await;
    assert!(down.from_app);
    assert_eq!(down.author.username.as_deref(), Some("Uptime"));
    assert_eq!(down.thread_id, None);
    let acked = post(&state, &made, "Acknowledged", Some(" incident-1 ")).await;
    assert_eq!(acked.thread_id, Some(down.id));
    let other = post(&state, &made, "DB is down", Some("incident-2")).await;
    assert_eq!(other.thread_id, None);
    let plain = post(&state, &made, "Weekly report", None).await;
    assert_eq!(plain.thread_id, None);

    let (_, replies) = channels::thread(&pool, general, down.id).await.unwrap().unwrap();
    assert_eq!(replies.iter().map(|reply| reply.id).collect::<Vec<_>>(), [acked.id]);
    assert!(replies[0].from_app);

    // Its first message deleted, the next with that key starts again.
    assert!(channels::delete_message(&pool, general, down.id, down.author.id).await.unwrap());
    let again = post(&state, &made, "API is down again", Some("incident-1")).await;
    assert_eq!(again.thread_id, None);
    assert_eq!(post(&state, &made, "Resolved", Some("incident-1")).await.thread_id, Some(again.id));

    // Nothing to post, or a key too long, is refused.
    let empty = actions::webhooks::post(&state, made.webhook.id, &secret(&made), incoming("", None)).await;
    bad_request(empty);
    let long = "k".repeat(models::webhook::MAX_THREAD_KEY + 1);
    bad_request(actions::webhooks::post(&state, made.webhook.id, &secret(&made), incoming("Hi", Some(&long))).await);
    let wrong = actions::webhooks::post(&state, made.webhook.id, "not-it", incoming("Hi", None)).await;
    assert!(matches!(wrong, Err(ActionError::NotFound(_))), "{wrong:?}");
}

#[sqlx::test]
async fn apps_are_not_people(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let general = text_channel(&pool, board).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let made = actions::webhooks::create(&owner, board, input(general, "uptime")).await.unwrap();
    let app = post(&state, &made, "Hello", None).await.author.id;

    // Someone can still be called what an app is, and another app too.
    let person = user(&pool, "uptime").await;
    actions::webhooks::create(&owner, board, input(general, "uptime")).await.unwrap();
    assert_eq!(db::users::find_profile(&pool, "uptime").await.unwrap().map(|profile| profile.user.id), Some(person.id));

    // No profile, no account, no direct messages.
    assert!(db::users::find_profile(&pool, &app.to_string()).await.unwrap().is_none());
    assert!(db::users::find_by_id(&pool, app).await.unwrap().is_none());
    let direct = actions::chats::start_direct(&owner, app, "Hi").await;
    assert!(matches!(direct, Err(ActionError::NotFound(_))), "{direct:?}");
}
