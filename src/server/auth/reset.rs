//! "Forgot password?": a one-time link mailed to the account's address.
//! Opening it (`/reset`) lets the owner pick a new password, which also
//! verifies the email and signs out every other session.

use crate::{
    models::user::User,
    server::{auth::session, db, state::AppState},
};

/// How long a link works: short, since it can take over the account.
pub const LINK_MINUTES: i32 = 60;
/// The least time between two links for one account.
pub const RESEND_SECONDS: f64 = 60.0;

/// Mails a reset link to `user`, replacing any sent before, unless one went
/// out within `RESEND_SECONDS`. Without SMTP configured, logs the link.
pub async fn send_link(state: &AppState, user: &User) -> sqlx::Result<()> {
    if db::password_resets::sent_within(&state.db, user.id, RESEND_SECONDS).await? {
        tracing::info!(user_id = %user.id, "password reset asked for again too soon; not sent");
        return Ok(());
    }
    let (token, token_hash) = session::new_token();
    db::password_resets::create(&state.db, user.id, &user.email, &token_hash, LINK_MINUTES).await?;
    let link = format!("{}/reset?token={token}", state.public_url);

    let Some(mailer) = &state.mailer else {
        tracing::info!(user_id = %user.id, "no SMTP configured; password reset link: {link}");
        return Ok(());
    };
    mailer.send(&user.email, "Reset your SandHouse password", body(&link));
    tracing::info!(user_id = %user.id, "queued a password reset email");
    Ok(())
}

fn body(link: &str) -> String {
    format!(
        "Hi,\n\n\
         Someone asked to reset the password for your SandHouse account. To pick a new one, \
         open this link:\n\n\
         {link}\n\n\
         It works for {LINK_MINUTES} minutes. If it wasn't you, ignore this email; your \
         password stays the same.\n\n\
         SandHouse\n"
    )
}
