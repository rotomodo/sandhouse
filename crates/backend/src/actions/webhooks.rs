//! A board's webhooks: making and changing them, in its settings
//! (`api::webhooks`), which takes `Permission::Integrations`, and posting
//! through one (`routes::webhooks`), which takes only its address.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::{
    auth::session::{hash_token, new_token},
    db::{self, webhooks::Refused},
    state::AppState,
    webhooks::Incoming,
};
use models::{
    board::Permission,
    channel::ChannelMessage,
    webhook::{self, MadeWebhook, Webhook, WebhookInput},
};

/// Posts per webhook per hour.
const MAX_POSTS_PER_HOUR: i64 = 600;

const NO_WEBHOOK: &str = "no such webhook";

/// The address `webhook` is posted to, with its `secret`.
fn url(state: &AppState, webhook: Uuid, secret: &str) -> String {
    state.url(&format!("/api/webhooks/{webhook}/{secret}"))
}

fn refused(refused: Refused) -> ActionError {
    match refused {
        Refused::NoChannel => invalid("pick one of the board's text channels".into()),
        Refused::TooMany => webhook::too_many().into(),
    }
}

/// The board's webhooks, oldest first.
pub async fn list(actor: &Actor<'_>, board: Uuid) -> ActionResult<Vec<Webhook>> {
    actor.board(board, Need::Write(Permission::Integrations)).await?;
    Ok(db::webhooks::list(&actor.state.db, board).await?)
}

/// Makes a webhook, and returns it with its address, shown this once.
pub async fn create(actor: &Actor<'_>, board: Uuid, input: WebhookInput) -> ActionResult<MadeWebhook> {
    actor.require_verified()?;
    actor.board(board, Need::Write(Permission::Integrations)).await?;
    let input = input.clean()?;
    let (secret, hash) = new_token();
    let made = db::webhooks::create(
        &actor.state.db,
        board,
        input.channel_id,
        &input.name,
        actor.user,
        &hash,
        WebhookInput::MAX_PER_BOARD,
    )
    .await?
    .map_err(refused)?;
    tracing::info!(board = %board, webhook = %made.id, "made a webhook");
    Ok(MadeWebhook { url: url(actor.state, made.id, &secret), webhook: made })
}

/// Renames a webhook (what its messages are signed with, old ones too)
/// and moves it to another channel.
pub async fn update(actor: &Actor<'_>, board: Uuid, id: Uuid, input: WebhookInput) -> ActionResult<Webhook> {
    actor.board(board, Need::Write(Permission::Integrations)).await?;
    let input = input.clean()?;
    db::webhooks::update(&actor.state.db, board, id, input.channel_id, &input.name)
        .await?
        .found(NO_WEBHOOK.into())?
        .map_err(refused)
}

/// Gives a webhook a new address, shown this once; the old one stops
/// working.
pub async fn reset(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<MadeWebhook> {
    actor.board(board, Need::Write(Permission::Integrations)).await?;
    let (secret, hash) = new_token();
    let webhook = db::webhooks::reset(&actor.state.db, board, id, &hash).await?.found(NO_WEBHOOK.into())?;
    tracing::info!(board = %board, webhook = %id, "gave a webhook a new address");
    Ok(MadeWebhook { url: url(actor.state, id, &secret), webhook })
}

/// Deletes a webhook. What it posted stays.
pub async fn delete(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<()> {
    actor.board(board, Need::Write(Permission::Integrations)).await?;
    db::webhooks::delete(&actor.state.db, board, id).await?.found(NO_WEBHOOK.into())?;
    tracing::info!(board = %board, webhook = %id, "deleted a webhook");
    Ok(())
}

/// Posts what came to webhook `id` with `secret`. Anyone with the address
/// may: it's the whole check, as on Discord and Slack.
pub async fn post(state: &AppState, id: Uuid, secret: &str, incoming: Incoming) -> ActionResult<ChannelMessage> {
    let hook = db::webhooks::by_secret(&state.db, id, &hash_token(secret)).await?.found(NO_WEBHOOK.into())?;
    let thread_key = webhook::clean_thread_key(incoming.thread_key.as_deref())?;
    if incoming.body.is_empty() {
        return Err(invalid("nothing to post: send `content` (or Slack's `text` or `blocks`)".into()));
    }
    ChannelMessage::validate_body(&incoming.body)?;
    if !db::rate_limits::allow(&state.db, "webhook", &id.to_string(), MAX_POSTS_PER_HOUR).await? {
        return Err(ActionError::TooMany(
            format!("a webhook can post at most {MAX_POSTS_PER_HOUR} messages an hour").into(),
        ));
    }
    Ok(db::webhooks::post(&state.db, &hook, &incoming.body, thread_key.as_deref()).await?)
}
