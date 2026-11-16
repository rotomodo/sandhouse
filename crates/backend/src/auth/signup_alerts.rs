//! An email to the team for each new account: `SIGNUP_ALERT_TO`, a
//! comma-separated list of addresses (say
//! `alfred@rotomodo.com,ray@rotomodo.com`). Off when it's unset or empty.
//! Guests aren't sign-ups; the account they later make is.
//!
//! Sent like every other email, in the background: one that fails is
//! logged, never retried, and never holds up the sign-up.

use std::{env, fmt};

use lettre::message::Mailbox;
use models::user::User;

use crate::state::AppState;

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

/// Who hears about sign-ups.
#[derive(Clone, Debug)]
pub struct SignupAlerts {
    to: Vec<String>,
}

impl SignupAlerts {
    /// `None` when SIGNUP_ALERT_TO is unset or names nobody. Addresses that
    /// don't parse are logged and left out.
    pub fn from_env() -> Option<Self> {
        let alerts = Self::parse(&env::var("SIGNUP_ALERT_TO").unwrap_or_default());
        if let Some(alerts) = &alerts {
            tracing::info!(to = ?alerts.to, "emailing sign-ups");
        }
        alerts
    }

    fn parse(list: &str) -> Option<Self> {
        let to: Vec<String> = list
            .split(',')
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
            .collect();
        (!to.is_empty()).then_some(Self { to })
    }
}

/// Tells the team `user` just signed up, if anyone is to hear of it and
/// email is set up.
pub fn send(state: &AppState, user: &User, method: Method) {
    let Some(alerts) = &state.signup_alerts else {
        return;
    };
    let Some(mailer) = &state.mailer else {
        tracing::info!(user_id = %user.id, "no SMTP configured; not emailing the sign-up");
        return;
    };
    let subject = format!("New SandHouse sign-up: {}", user.email);
    let body = body(user, method);
    for to in &alerts.to {
        mailer.send(to, &subject, body.clone());
    }
    tracing::info!(user_id = %user.id, "queued the sign-up alert");
}

fn body(user: &User, method: Method) -> String {
    format!(
        "{} signed up with {method}.\n\n\
         Account: {}\n\
         At: {}\n",
        user.email,
        user.id,
        user.created_at.format("%Y-%m-%d %H:%M UTC"),
    )
}

#[cfg(test)]
mod tests {
    use super::SignupAlerts;

    #[test]
    fn parse_keeps_good_addresses() {
        let alerts = SignupAlerts::parse(" a@example.com, ,not an address,b@example.com ").unwrap();
        assert_eq!(alerts.to, ["a@example.com", "b@example.com"]);
    }

    #[test]
    fn parse_is_off_without_anyone() {
        assert!(SignupAlerts::parse("").is_none());
        assert!(SignupAlerts::parse(" , ").is_none());
    }
}
