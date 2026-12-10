//! Tells the team about each new account, with how they signed up and the
//! `?src=` tag that brought them (`signup_source`), if any. Two ways, each
//! off unless set:
//!
//! - `SIGNUP_ALERT_TO`: a comma-separated list of addresses to email (say
//!   `alfred@rotomodo.com,ray@rotomodo.com`).
//! - `SANDHOUSE_ALERT_WEBHOOK`: the team's alert webhook
//!   (`crate::alerts`).
//!
//! Guests aren't sign-ups; the account they later make is. Both are sent in
//! the background: one that fails is logged, never retried, and never holds
//! up the sign-up.

use std::{env, fmt};

use lettre::message::Mailbox;
use models::user::User;

use crate::{alerts::AlertWebhook, state::AppState};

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
    webhook: Option<AlertWebhook>,
}

impl SignupAlerts {
    /// `None` when neither SIGNUP_ALERT_TO nor SANDHOUSE_ALERT_WEBHOOK
    /// names anywhere to send. What doesn't parse is logged and left out.
    pub fn from_env() -> Option<Self> {
        let emails = parse_emails(&env::var("SIGNUP_ALERT_TO").unwrap_or_default());
        let webhook = AlertWebhook::from_env();
        if !emails.is_empty() {
            tracing::info!(to = ?emails, "emailing sign-ups");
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

/// Tells the team `user` just signed up by `method`, having come by a
/// link tagged `source` (`signup_source::tag`), if anyone is to hear of it.
pub fn send(state: &AppState, user: &User, method: Method, source: Option<&str>) {
    let Some(alerts) = &state.signup_alerts else {
        return;
    };
    if let Some(webhook) = &alerts.webhook {
        webhook.post("sign-up", chat_message(user, method, source));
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
    use super::parse_emails;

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
}
