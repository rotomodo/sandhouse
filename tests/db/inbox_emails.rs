//! `db::inbox_emails`: who's emailed about unopened notices, once, and
//! unsubscribing; and the inbox's dot going once the inbox is opened.

use backend::db::{boards, channels, inbox, inbox_emails};
use models::inbox::NoticeKind;
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// Makes `user`'s notices `hours` old.
async fn age_notices(pool: &PgPool, user: Uuid, hours: i32) {
    sqlx::query("UPDATE notifications SET created_at = now() - make_interval(hours => $2) WHERE user_id = $1")
        .bind(user)
        .bind(hours)
        .execute(pool)
        .await
        .unwrap();
}

async fn verify(pool: &PgPool, user: Uuid) {
    sqlx::query("UPDATE users SET email_verified = true WHERE id = $1").bind(user).execute(pool).await.unwrap();
}

#[sqlx::test]
async fn opening_the_inbox_clears_its_dot_until_something_new(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    channels::send(&pool, general, jonah.id, "hello", &[]).await.unwrap().unwrap();
    inbox::notify_owner(&pool, board, NoticeKind::MemberJoined, jonah.id).await.unwrap();
    assert_eq!(inbox::counts(&pool, maya.id).await.unwrap().inbox, 2);

    inbox::mark_read(&pool, maya.id).await.unwrap();
    assert_eq!(inbox::counts(&pool, maya.id).await.unwrap().inbox, 0, "seen, if not read");
    assert_eq!(inbox::busy_channels(&pool, maya.id).await.unwrap().len(), 1, "still listed");

    channels::send(&pool, general, jonah.id, "again", &[]).await.unwrap().unwrap();
    assert_eq!(inbox::counts(&pool, maya.id).await.unwrap().inbox, 1);
}

#[sqlx::test]
async fn unopened_notices_are_emailed_once(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    inbox::notify_owner(&pool, board, NoticeKind::JoinRequest, jonah.id).await.unwrap();

    // Too new, then unconfirmed: nobody.
    verify(&pool, maya.id).await;
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty(), "under a day old");
    sqlx::query("UPDATE users SET email_verified = false WHERE id = $1").bind(maya.id).execute(&pool).await.unwrap();
    age_notices(&pool, maya.id, 30).await;
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty(), "unconfirmed email");

    verify(&pool, maya.id).await;
    assert_eq!(inbox_emails::due(&pool, 10).await.unwrap(), [maya.id]);
    let digest = inbox_emails::claim(&pool, maya.id).await.unwrap().expect("due");
    assert_eq!(digest.email, maya.email);
    assert_eq!(digest.notices.len(), 1);
    assert_eq!(digest.notices[0].who.as_deref(), Some("jonah"));
    assert_eq!(digest.notices[0].kind.as_deref(), Some("join_request"));

    // Claimed: not again, even run twice.
    assert!(inbox_emails::claim(&pool, maya.id).await.unwrap().is_none());
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty());

    // A new one a day old, but one email a day: waits.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    inbox::notify_owner(&pool, zine, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    sqlx::query("UPDATE notifications SET created_at = now() - interval '25 hours' WHERE emailed_at IS NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty());
    sqlx::query("UPDATE inbox_emails SET last_sent_at = now() - interval '25 hours'").execute(&pool).await.unwrap();
    assert_eq!(inbox_emails::due(&pool, 10).await.unwrap(), [maya.id]);

    // Opened: nothing to tell.
    inbox::mark_read(&pool, maya.id).await.unwrap();
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn old_notices_are_never_emailed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    verify(&pool, maya.id).await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    inbox::notify_owner(&pool, board, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    age_notices(&pool, maya.id, 24 * 8).await;
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn unsubscribing_stops_them_and_preferences_bring_them_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    verify(&pool, maya.id).await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    inbox::notify_owner(&pool, board, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    age_notices(&pool, maya.id, 30).await;
    assert!(inbox_emails::enabled(&pool, maya.id).await.unwrap(), "on by default");

    let token = inbox_emails::claim(&pool, maya.id).await.unwrap().expect("due").token;
    assert!(!inbox_emails::unsubscribe(&pool, Uuid::new_v4()).await.unwrap(), "nobody's token");
    assert!(inbox_emails::unsubscribe(&pool, token).await.unwrap());
    assert!(!inbox_emails::enabled(&pool, maya.id).await.unwrap());

    // Off: not due, whatever's waiting.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    inbox::notify_owner(&pool, zine, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    age_notices(&pool, maya.id, 30).await;
    sqlx::query("UPDATE inbox_emails SET last_sent_at = NULL").execute(&pool).await.unwrap();
    assert!(inbox_emails::due(&pool, 10).await.unwrap().is_empty());

    inbox_emails::set_enabled(&pool, maya.id, true).await.unwrap();
    assert_eq!(inbox_emails::due(&pool, 10).await.unwrap(), [maya.id]);
}
