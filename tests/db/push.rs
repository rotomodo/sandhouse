//! `db::push`: who gets told about what (the `push_notices` triggers), and
//! the iOS devices to tell.

use backend::{
    db::{boards, conversations, friends, inbox, push, sessions},
    push::render,
};
use models::inbox::NoticeKind;
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn a_message_is_for_everyone_in_the_conversation_but_its_sender(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = conversations::open_direct(&pool, maya.id, jonah.id).await.unwrap();
    conversations::send(&pool, id, maya.id, "Hi!\nFree later?").await.unwrap();

    let rows = push::unpushed(&pool, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].user_id, jonah.id);
    assert!(!rows[0].read);
    // From someone who isn't a friend yet.
    let notice = render(&rows[0]).unwrap();
    assert_eq!(notice.title, "Message request from maya");
    assert_eq!(notice.body, "Hi! Free later?");
    assert_eq!(notice.path, format!("/messages/{id}"));

    push::mark_pushed(&pool, &[rows[0].id]).await.unwrap();
    assert!(push::unpushed(&pool, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn read_and_declined_ones_stay_quiet(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = conversations::open_direct(&pool, maya.id, jonah.id).await.unwrap();
    conversations::send(&pool, id, maya.id, "Hi!").await.unwrap();
    conversations::mark_read(&pool, id, jonah.id).await.unwrap();
    assert!(push::unpushed(&pool, 10).await.unwrap()[0].read);

    let cursor = push::latest_id(&pool, jonah.id).await.unwrap();
    conversations::decline(&pool, id, jonah.id).await.unwrap();
    // Declined requests don't let maya send more; a row would come from a
    // trigger regardless, so check it directly.
    sqlx::query("INSERT INTO messages (conversation_id, sender_id, body) VALUES ($1, $2, 'Again?')")
        .bind(id)
        .bind(maya.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(push::recent(&pool, jonah.id, cursor, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn notices_and_friend_requests_are_told_too(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Rockets").await.unwrap();
    inbox::notify(&pool, &[jonah.id], NoticeKind::BoardInvite, board, maya.id, None).await.unwrap();
    friends::request(&pool, maya.id, jonah.id).await.unwrap();

    let rows = push::recent(&pool, jonah.id, 0, 10).await.unwrap();
    let said: Vec<_> = rows.iter().map(|row| render(row).unwrap()).map(|n| (n.title, n.body)).collect();
    assert_eq!(
        said,
        [
            ("Rockets".to_owned(), "maya invited you to join".to_owned()),
            ("Friend request".to_owned(), "maya wants to be friends".to_owned()),
        ]
    );
    // Nothing for maya, who did it all.
    assert!(push::recent(&pool, maya.id, 0, 10).await.unwrap().is_empty());

    friends::accept(&pool, jonah.id, maya.id).await.unwrap();
    assert!(push::recent(&pool, jonah.id, 0, 10).await.unwrap()[1].read);
}

#[sqlx::test]
async fn a_device_goes_with_its_session(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    sessions::create(&pool, b"maya-session", maya.id, 30).await.unwrap();
    sessions::create(&pool, b"jonah-session", jonah.id, 30).await.unwrap();

    push::register_device(&pool, "ab12", maya.id, b"maya-session", false).await.unwrap();
    assert_eq!(push::devices(&pool, maya.id).await.unwrap().len(), 1);

    // Jonah signs in on the same phone: it's his now.
    push::register_device(&pool, "ab12", jonah.id, b"jonah-session", true).await.unwrap();
    assert!(push::devices(&pool, maya.id).await.unwrap().is_empty());
    assert!(push::devices(&pool, jonah.id).await.unwrap()[0].sandbox);

    // And signs out.
    sessions::delete(&pool, b"jonah-session").await.unwrap();
    assert!(push::devices(&pool, jonah.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn old_rows_are_pruned(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = conversations::open_direct(&pool, maya.id, jonah.id).await.unwrap();
    conversations::send(&pool, id, maya.id, "Hi!").await.unwrap();
    sqlx::query("UPDATE push_notices SET created_at = now() - interval '4 days'").execute(&pool).await.unwrap();

    assert_eq!(push::prune(&pool, 3).await.unwrap(), 1);
    assert!(push::recent(&pool, jonah.id, 0, 60 * 24 * 7).await.unwrap().is_empty());
}
