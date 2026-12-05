//! Invites from outside the app (`models::invite`): a new link each time
//! someone copies one, and an emailed link that works once. Both are rows
//! of `db::boards::invite_links`, holding only the code's hash; the code
//! itself is in the link and nowhere else. Callers check the inviter may
//! invite (`Permission::Invite`).

use models::{
    invite::{INVITE_EXPIRY_DAYS, InviteLink},
    user::User,
};
use sqlx::types::Uuid;

use crate::{auth::session, db, state::AppState};

/// How many invite emails one person may send an hour, against spam.
pub const EMAILS_PER_HOUR: i64 = 20;

/// How many links one person may make an hour, against filling the table.
pub const LINKS_PER_HOUR: i64 = 100;

/// Where a code leads: `/invite/<code>`, which `ui::pages::invite` shows.
pub fn path(code: &str) -> String {
    format!("/invite/{code}")
}

/// A new link onto `board` from `by`, for `models::invite::INVITE_EXPIRY`.
pub async fn link(state: &AppState, board: Uuid, by: Uuid) -> sqlx::Result<InviteLink> {
    let (code, token_hash) = session::new_token();
    let made = db::boards::invite_links::create(&state.db, board, by, &token_hash, None).await?;
    Ok(InviteLink { code, expires_at: made.expires_at })
}

/// Emails `to` a link onto `board` from `by` that works once. Without SMTP
/// configured, logs the link instead.
pub async fn email(state: &AppState, board: Uuid, by: &User, to: &str) -> sqlx::Result<()> {
    let (code, token_hash) = session::new_token();
    let made = db::boards::invite_links::create(&state.db, board, by.id, &token_hash, Some(to)).await?;
    let link = state.url(&path(&code));
    let Some(mailer) = &state.mailer else {
        tracing::info!(board = %board, "no SMTP configured; invite link: {link}");
        return Ok(());
    };
    // Their username, never their address, which isn't the invitee's to see.
    let inviter = by.username.as_deref().unwrap_or("Someone");
    mailer.send(
        to,
        &format!("{inviter} invited you to {} on SandHouse", made.board_name),
        body(inviter, &made.board_name, &link),
    );
    tracing::info!(board = %board, "queued an invite email");
    Ok(())
}

fn body(inviter: &str, board: &str, link: &str) -> String {
    format!(
        "Hi,\n\n\
         {inviter} invited you to join {board} on SandHouse. To join, open this link:\n\n\
         {link}\n\n\
         It works once, for {INVITE_EXPIRY_DAYS} days. If you weren't expecting it, ignore this email.\n\n\
         SandHouse\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_email_names_the_board_and_inviter_and_has_the_link() {
        let body = body("maya", "Kiln", "https://sandhouse.app/invite/abc");
        assert!(body.contains("maya invited you to join Kiln"));
        assert!(body.contains("\n\nhttps://sandhouse.app/invite/abc\n\n"));
        assert!(body.contains("for 7 days"));
    }
}
