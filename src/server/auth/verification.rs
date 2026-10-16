//! Email verification: a one-time link mailed to the address, proving its
//! owner can read it. Sent on password sign-up and on email changes; Google
//! vouches for its own addresses. Opening the link (`/api/auth/verify`) sets
//! `users.email_verified`.

use crate::{
    models::user::User,
    server::{auth::session, db, state::AppState},
};

/// How long a link works.
pub const LINK_HOURS: i32 = 24;
/// The least time between two links, so the resend button can't flood an
/// inbox (or our sending quota).
pub const RESEND_SECONDS: f64 = 60.0;

/// Stores a fresh link for the user's current email and mails it, replacing
/// any link sent before. Without SMTP configured, logs the link instead.
pub async fn send_link(state: &AppState, user: &User) -> sqlx::Result<()> {
    let (token, token_hash) = session::new_token();
    db::email_verifications::create(&state.db, user.id, &user.email, &token_hash, LINK_HOURS).await?;
    let link = format!("{}/api/auth/verify?token={token}", state.public_url);

    let Some(mailer) = &state.mailer else {
        tracing::info!(user_id = %user.id, "no SMTP configured; verification link: {link}");
        return Ok(());
    };
    mailer.send(&user.email, "Confirm your email for SandHouse", body(&link));
    tracing::info!(user_id = %user.id, "queued a verification email");
    Ok(())
}

fn body(link: &str) -> String {
    format!(
        "Hi,\n\n\
         Confirm this is your email address for SandHouse by opening this link:\n\n\
         {link}\n\n\
         It works for {LINK_HOURS} hours. If you didn't sign up for SandHouse, ignore this \
         email and nothing will happen.\n\n\
         SandHouse\n"
    )
}
