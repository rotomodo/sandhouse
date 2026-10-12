//! `db::conversations`: message requests, folders, and who can send.

use ant::{
    models::conversation::{ConversationSummary, Folder},
    server::db::{conversations, friends},
};
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// `user`'s view of the conversation, from their inbox list.
async fn seen_by(pool: &PgPool, user: Uuid, id: Uuid) -> Option<ConversationSummary> {
    conversations::list(pool, user).await.unwrap().into_iter().find(|row| row.id == id)
}

/// `from` messages `to`, the way `api::conversations::start_conversation`
/// does.
async fn start(pool: &PgPool, from: Uuid, to: Uuid, body: &str) -> Uuid {
    let id = conversations::open_direct(pool, from, to).await.unwrap();
    assert_eq!(conversations::can_send(pool, id, from).await.unwrap(), Some(true));
    conversations::send(pool, id, from, body).await.unwrap();
    id
}

#[sqlx::test]
async fn a_message_from_a_stranger_is_a_request_with_one_message(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&pool, maya.id, jonah.id, "Hi! Saw your capstone post.").await;

    let theirs = seen_by(&pool, jonah.id, id).await.unwrap();
    assert_eq!(theirs.folder, Folder::Requests);
    assert_eq!(theirs.unread_count, 1);
    let counts = conversations::counts(&pool, jonah.id).await.unwrap();
    assert_eq!((counts.unread, counts.requests), (0, 1));

    let mine = seen_by(&pool, maya.id, id).await.unwrap();
    assert_eq!(mine.folder, Folder::Messages);
    assert!(mine.request_pending);
    assert_eq!(conversations::can_send(&pool, id, maya.id).await.unwrap(), Some(false));
    assert_eq!(conversations::can_send(&pool, id, jonah.id).await.unwrap(), Some(true));
}

#[sqlx::test]
async fn replying_accepts_the_request(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    conversations::send(&pool, id, jonah.id, "Hey, what's up?").await.unwrap();

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
    assert!(!seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(conversations::can_send(&pool, id, maya.id).await.unwrap(), Some(true));
    let counts = conversations::counts(&pool, maya.id).await.unwrap();
    assert_eq!((counts.unread, counts.requests), (1, 0));
}

#[sqlx::test]
async fn friends_skip_the_requests(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();

    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    let theirs = seen_by(&pool, jonah.id, id).await.unwrap();
    assert_eq!(theirs.folder, Folder::Messages);
    assert!(theirs.friends);
    assert!(!seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(conversations::can_send(&pool, id, maya.id).await.unwrap(), Some(true));
}

#[sqlx::test]
async fn becoming_friends_moves_a_request_to_messages(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
}

#[sqlx::test]
async fn accepting_lets_the_sender_send_more(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    assert!(conversations::accept(&pool, id, jonah.id).await.unwrap());

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
    assert_eq!(conversations::can_send(&pool, id, maya.id).await.unwrap(), Some(true));
}

#[sqlx::test]
async fn a_declined_request_disappears_and_stays_closed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    // Only a request can be declined, and only by the one it's to.
    assert!(!conversations::decline(&pool, id, maya.id).await.unwrap());
    assert!(conversations::decline(&pool, id, jonah.id).await.unwrap());

    assert!(seen_by(&pool, jonah.id, id).await.is_none());
    assert_eq!(conversations::counts(&pool, jonah.id).await.unwrap().requests, 0);
    // Still there for maya, still waiting.
    assert!(seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(conversations::can_send(&pool, id, maya.id).await.unwrap(), Some(false));

    // Messaging maya later brings it back.
    assert_eq!(conversations::open_direct(&pool, jonah.id, maya.id).await.unwrap(), id);
    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
}

#[sqlx::test]
async fn a_pair_has_one_conversation_and_others_cant_see_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let leo = user(&pool, "leo").await;
    let id = start(&pool, maya.id, jonah.id, "Hi!").await;

    assert_eq!(conversations::open_direct(&pool, jonah.id, maya.id).await.unwrap(), id);
    assert_eq!(conversations::direct_with(&pool, maya.id, jonah.id).await.unwrap(), Some(id));
    assert_eq!(conversations::direct_with(&pool, leo.id, jonah.id).await.unwrap(), None);

    assert_eq!(conversations::can_send(&pool, id, leo.id).await.unwrap(), None);
    assert!(conversations::find(&pool, leo.id, id).await.unwrap().is_none());
    assert!(!conversations::accept(&pool, id, leo.id).await.unwrap());
}
