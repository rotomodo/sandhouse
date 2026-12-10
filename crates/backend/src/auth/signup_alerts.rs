//! Tells the team about each new account, with how they signed up and the
//! `?src=` tag that brought them (`signup_source`), if any. Two ways, each
//! off unless set:
//!
//! - `SIGNUP_ALERT_TO`: a comma-separated list of addresses to email (say
//!   `alfred@rotomodo.com,ray@rotomodo.com`).
//! - `SIGNUP_ALERT_WEBHOOK`: a webhook address to post to, in Discord's
//!   shape (`{"content": ...}`): a SandHouse channel's webhook
//!   (docs/guides/webhooks.md), or Discord's own.
//!
//! Guests aren't sign-ups; the account they later make is. Both are sent in
//! the background: one that fails is logged, never retried, and never holds
//! up the sign-up.

use std::{env, fmt, time::Duration};

use lettre::message::Mailbox;
use models::user::User;
use serde_json::json;
use url::Url;

use crate::state::AppState;

/// How long a webhook gets to answer.
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(10);

/// How someone signed up.
#[derive(Clone, Copy, Debug)]
pub enum Method {
    Password,
    Google,
    Apple,
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Method::Password => "an email and password",
            Method::Google => "Google",
            Method::Apple => "Apple",
        })
    }
}

/// Who hears about sign-ups: at least one of the two.
#[derive(Clone, Debug)]
pub struct SignupAlerts {
    emails: Vec<String>,
    webhook: Option<Webhook>,
}

/// Where sign-ups are posted. The address is a secret (it's all posting
/// takes), so it's never logged.
#[derive(Clone)]
struct Webhook {
    url: Url,
    http: reqwest::Client,
}

impl fmt::Debug for Webhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Webhook").field("host", &self.url.host_str()).finish_non_exhaustive()
    }
}

impl SignupAlerts {
    /// `None` when neither SIGNUP_ALERT_TO nor SIGNUP_ALERT_WEBHOOK names
    /// anywhere to send. What doesn't parse is logged and left out.
    pub fn from_env() -> Option<Self> {
        let emails = parse_emails(&env::var("SIGNUP_ALERT_TO").unwrap_or_default());
        let webhook = env::var("SIGNUP_ALERT_WEBHOOK").ok().and_then(|raw| Webhook::parse(&raw));
        if !emails.is_empty() {
            tracing::info!(to = ?emails, "emailing sign-ups");
        }
        if let Some(webhook) = &webhook {
            tracing::info!(host = webhook.url.host_str(), "posting sign-ups to a webhook");
        }
        (!emails.is_empty() || webhook.is_some()).then_some(Self { emails, webhook })
    }
}

fn parse_emails(list: &str) -> Vec<String> {
    list.split(',')
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .filter(|address| match address.parse::<Mailbox>() {
            Ok(_) => true,
            Err(err) => {
                tracing::error!(address, "SIGNUP_ALERT_TO: not an email address, skipped: {err}");
                false
            }
        })
        .map(str::to_owned)
        .collect()
}

impl Webhook {
    /// An http(s) address, or `None` (logged, unless it's blank).
    fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let url = match Url::parse(raw) {
            Ok(url) if matches!(url.scheme(), "https" | "http") => url,
            _ => {
                tracing::error!("SIGNUP_ALERT_WEBHOOK: not an http(s) address, so sign-ups aren't posted");
                return None;
            }
        };
        match reqwest::Client::builder().timeout(WEBHOOK_TIMEOUT).build() {
            Ok(http) => Some(Self { url, http }),
            Err(err) => {
                tracing::error!("SIGNUP_ALERT_WEBHOOK: no HTTP client, so sign-ups aren't posted: {err}");
                None
            }
        }
    }

    /// Posts `content` in the background.
    fn post(&self, user: &User, content: String) {
        let request = self.http.post(self.url.clone()).json(&json!({ "content": content }));
        let user_id = user.id;
        tokio::spawn(async move {
            match request.send().await.and_then(reqwest::Response::error_for_status) {
                Ok(_) => tracing::info!(%user_id, "posted the sign-up alert"),
                // Without the address, which `reqwest::Error` shows.
                Err(err) => tracing::error!(
                    %user_id,
                    status = err.status().map(|status| status.as_u16()),
                    timeout = err.is_timeout(),
                    "posting the sign-up alert failed"
                ),
            }
        });
    }
}

/// Tells the team `user` just signed up by `method`, having come by a
/// link tagged `source` (`signup_source::tag`), if anyone is to hear of it.
pub fn send(state: &AppState, user: &User, method: Method, source: Option<&str>) {
    let Some(alerts) = &state.signup_alerts else {
        return;
    };
    if let Some(webhook) = &alerts.webhook {
        webhook.post(user, chat_message(user, method, source));
    }
    if alerts.emails.is_empty() {
        return;
    }
    let Some(mailer) = &state.mailer else {
        tracing::info!(user_id = %user.id, "no SMTP configured; not emailing the sign-up");
        return;
    };
    let subject = format!("New SandHouse sign-up: {}", user.email);
    let body = email_body(user, method, source);
    for to in &alerts.emails {
        mailer.send(to, &subject, body.clone());
    }
    tracing::info!(user_id = %user.id, "queued the sign-up alert email");
}

/// The source as told: the tag, or that there was none.
fn source_line(source: Option<&str>) -> String {
    match source {
        Some(tag) => format!("Source: {tag}"),
        None => "Source: none (no ?src= link)".to_owned(),
    }
}

fn email_body(user: &User, method: Method, source: Option<&str>) -> String {
    format!(
        "{} signed up with {method}.\n\n\
         {}\n\
         Account: {}\n\
         At: {}\n",
        user.email,
        source_line(source),
        user.id,
        user.created_at.format("%Y-%m-%d %H:%M UTC"),
    )
}

/// Markdown for a chat. Tags are only letters, digits, `-` and `_`
/// (`signup_source::parse`), so they go in code as they are.
fn chat_message(user: &User, method: Method, source: Option<&str>) -> String {
    let source = match source {
        Some(tag) => format!("`{tag}`"),
        None => "none".to_owned(),
    };
    format!("New sign-up: **{}** with {method}. Source: {source}.", user.email)
}

#[cfg(test)]
mod tests {
    use super::{Webhook, parse_emails};

    #[test]
    fn emails_keep_good_addresses() {
        let emails = parse_emails(" a@example.com, ,not an address,b@example.com ");
        assert_eq!(emails, ["a@example.com", "b@example.com"]);
    }

    #[test]
    fn emails_are_off_without_anyone() {
        assert!(parse_emails("").is_empty());
        assert!(parse_emails(" , ").is_empty());
    }

    #[test]
    fn webhook_takes_only_http_addresses() {
        assert!(Webhook::parse(" https://sandhouse.app/api/webhooks/a/b ").is_some());
        assert!(Webhook::parse("").is_none());
        assert!(Webhook::parse("ftp://example.com/hook").is_none());
        assert!(Webhook::parse("not a url").is_none());
    }
}
