//! Webhooks: an address that apps and services (monitoring, CI, anything
//! that speaks Discord's or Slack's incoming webhooks) post to, and what
//! they send shows up in one of a board's text channels. Each posts as an
//! app of its own, under the webhook's name. Those whose role has
//! `Permission::Integrations` make and change them, in the board's
//! settings; see docs/guides/webhooks.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    safety::check_text,
    text::{Invalid, at_most, filled, trim_in_place},
    user::PublicUser,
};

/// A webhook, as the board's settings list it. Never its address, which is
/// shown once (`MadeWebhook`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Webhook {
    pub id: Uuid,
    /// The text channel it posts in.
    pub channel_id: Uuid,
    /// What its messages are signed with.
    pub name: String,
    /// Who made it, if they still have an account.
    pub created_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    /// When something last posted through it.
    pub last_used_at: Option<DateTime<Utc>>,
}

/// A webhook just made, or with a new address: the address is shown this
/// once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MadeWebhook {
    pub webhook: Webhook,
    pub url: String,
}

/// What someone fills in to make a webhook or change one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WebhookInput {
    pub channel_id: Uuid,
    pub name: String,
}

impl WebhookInput {
    pub const MAX_NAME: usize = 80;
    /// The most webhooks a board may have.
    pub const MAX_PER_BOARD: i64 = 50;

    /// Trims the name, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        trim_in_place(&mut self.name);
        self.validate()?;
        Ok(self)
    }

    /// Checks a trimmed input. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        filled(&self.name, Self::MAX_NAME, "the name")?;
        check_text(&self.name, "name")
    }
}

/// The longest thread key a webhook's message may give.
pub const MAX_THREAD_KEY: usize = 200;

/// A message's thread key as sent (`thread_key`), trimmed: messages with
/// the same one go in one thread. `None` for none, or a blank one.
pub fn clean_thread_key(key: Option<&str>) -> Result<Option<String>, Invalid> {
    let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) else {
        return Ok(None);
    };
    at_most(key, MAX_THREAD_KEY, "thread keys are")?;
    Ok(Some(key.to_owned()))
}

/// Why a board can't have another webhook.
pub fn too_many() -> Invalid {
    Invalid(format!("a board can have at most {} webhooks", WebhookInput::MAX_PER_BOARD))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> WebhookInput {
        WebhookInput { channel_id: Uuid::nil(), name: name.to_owned() }
    }

    #[test]
    fn names_are_trimmed_and_needed() {
        assert_eq!(input("  Deploys ").clean().unwrap().name, "Deploys");
        assert!(input("   ").clean().is_err());
        assert!(input(&"x".repeat(WebhookInput::MAX_NAME + 1)).clean().is_err());
        assert!(input(&"é".repeat(WebhookInput::MAX_NAME)).clean().is_ok());
    }

    #[test]
    fn thread_keys_are_trimmed_and_blank_is_none() {
        assert_eq!(clean_thread_key(None), Ok(None));
        assert_eq!(clean_thread_key(Some("   ")), Ok(None));
        assert_eq!(clean_thread_key(Some(" incident-42 ")), Ok(Some("incident-42".to_owned())));
        assert!(clean_thread_key(Some(&"k".repeat(MAX_THREAD_KEY + 1))).is_err());
    }
}
