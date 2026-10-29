//! The footer's contact form: emails support (`models::contact`), with
//! replies going to whoever wrote.

use dioxus::prelude::*;

#[cfg(feature = "server")]
use models::contact::{PER_PERSON_PER_HOUR, SIGNED_OUT_PER_HOUR, SUPPORT_EMAIL, clean_email, clean_message};
#[cfg(feature = "server")]
use backend::{auth::session::MaybeUser, db, error::{OrInternal, bad_request}, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;

/// Sends `message` to support. Signed in, replies go to your account's
/// email and `email` is ignored; signed out, to `email`. `website` is a
/// field people can't see: bots that fill it in are thanked and ignored.
#[post("/api/contact", user: MaybeUser, state: Extension<AppState>)]
pub async fn contact(message: String, email: String, website: String) -> Result<(), HttpError> {
    let message = clean_message(&message).map_err(bad_request)?;
    let user = user.0;
    let reply_to = match &user {
        Some(user) => user.email.clone(),
        None => clean_email(&email).map_err(bad_request)?,
    };
    reply_to
        .parse::<lettre::message::Mailbox>()
        .map_err(|_| bad_request("enter an email address we can reply to".into()))?;
    if !website.is_empty() {
        tracing::info!("contact form honeypot filled in; dropped");
        return Ok(());
    }

    let max = if user.is_some() { PER_PERSON_PER_HOUR } else { SIGNED_OUT_PER_HOUR };
    // Signed-in senders each have their own allowance; everyone signed out
    // shares one ("").
    let key = user.as_ref().map(|user| user.id.to_string()).unwrap_or_default();
    if !db::rate_limits::allow(&state.db, "contact", &key, max).await.or_internal()? {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!("that's a lot of messages for one hour; try again later, or email {SUPPORT_EMAIL}"),
        ));
    }

    let who = match &user {
        Some(user) => match &user.username {
            Some(username) => format!("{reply_to} (signed in as @{username}, user {})", user.id),
            None => format!("{reply_to} (signed in, user {})", user.id),
        },
        None => format!("{reply_to} (signed out, so the address is unconfirmed)"),
    };
    let subject = format!("SandHouse contact form: {}", subject_line(&message));
    let body = format!("From: {who}\nSent with the contact form on {}.\n\n{message}\n", state.public_url);

    match &state.mailer {
        Some(mailer) => mailer.send_with_reply_to(SUPPORT_EMAIL, &reply_to, &subject, body),
        None => tracing::info!("no SMTP configured; contact message:\n{subject}\n{body}"),
    }
    tracing::info!(user_id = ?user.map(|user| user.id), "sent a contact message");
    Ok(())
}

/// The message's first line, cut short, so support's inbox shows what each
/// is about.
#[cfg(feature = "server")]
fn subject_line(message: &str) -> String {
    const MAX: usize = 60;
    let first = message.lines().next().unwrap_or_default().trim();
    if first.chars().count() <= MAX {
        first.to_owned()
    } else {
        format!("{}…", first.chars().take(MAX).collect::<String>().trim_end())
    }
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::subject_line;

    #[test]
    fn subjects_are_the_first_line_cut_short() {
        assert_eq!(subject_line("Hello\nmore"), "Hello");
        let long = "word ".repeat(30);
        let subject = subject_line(&long);
        assert!(subject.ends_with('…'));
        assert_eq!(subject.chars().count(), 60);
    }
}
