//! Threads in `db::channels`: replies under a message, who hears of them
//! (`db::inbox`, `db::push`), and deleting a message with replies.

use backend::db::{
    boards,
    channels::{self, NotSent},
    inbox, notify, push,
};
use models::{channel::ChannelKind, notify::NotifyLevel};
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// A board of maya's with jonah and priya on it, and its first channel.
async fn board_of_three(pool: &PgPool) -> (Uuid, Uuid, [Uuid; 3]) {
    let maya = user(pool, "maya").await;
    let jonah = user(pool, "jonah").await;
    let priya = user(pool, "priya").await;
    let board = boards::create(pool, maya.id, "Rockets").await.unwrap();
    for who in [jonah.id, priya.id] {
        boards::request(pool, board, who).await.unwrap();
        boards::accept(pool, board, maya.id, who).await.unwrap();
    }
    let general = channels::list(pool, board).await.unwrap()[0].id;
    (board, general, [maya.id, jonah.id, priya.id])
}

async fn reply(pool: &PgPool, channel: Uuid, thread: Uuid, author: Uuid, body: &str) -> Uuid {
    channels::send_in(pool, channel, Some(thread), author, body, &[]).await.unwrap().unwrap().id
}

#[sqlx::test]
async fn replies_stay_under_their_message(pool: PgPool) {
    let (board, general, [maya, jonah, priya]) = board_of_three(&pool).await;
    let root = channels::send(&pool, general, maya, "Launch Friday?", &[]).await.unwrap().unwrap();
    let first = reply(&pool, general, root.id, jonah, "Yes").await;
    reply(&pool, general, root.id, priya, "Maybe").await;
    reply(&pool, general, root.id, jonah, "Friday it is").await;

    // The channel shows the message, with how many replied and who last.
    let shown = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(shown.len(), 1);
    let summary = shown[0].thread.as_ref().unwrap();
    assert_eq!(summary.count, 3);
    assert_eq!(summary.people.iter().map(|person| person.id).collect::<Vec<_>>(), [jonah, priya]);

    // The thread: the message, then its replies oldest first.
    let (top, replies) = channels::thread(&pool, general, root.id).await.unwrap().unwrap();
    assert_eq!(top.id, root.id);
    let bodies: Vec<_> = replies.iter().map(|reply| reply.body.as_str()).collect();
    assert_eq!(bodies, ["Yes", "Maybe", "Friday it is"]);
    assert!(replies.iter().all(|reply| reply.thread_id == Some(root.id)));

    // No replies to a reply, or across channels; a reply isn't a thread.
    let elsewhere = channels::create(&pool, board, ChannelKind::Text, "art").await.unwrap().id;
    for (channel, thread) in [(general, first), (elsewhere, root.id)] {
        let sent = channels::send_in(&pool, channel, Some(thread), maya, "no", &[]).await.unwrap();
        assert_eq!(sent.unwrap_err(), NotSent::Thread);
    }
    assert!(channels::thread(&pool, general, first).await.unwrap().is_none());
    assert!(channels::thread(&pool, elsewhere, root.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn those_in_a_thread_hear_of_its_replies_until_they_open_it(pool: PgPool) {
    let (board, general, [maya, jonah, priya]) = board_of_three(&pool).await;
    let root = channels::send(&pool, general, maya, "Launch Friday?", &[]).await.unwrap().unwrap().id;
    channels::mark_read(&pool, general, jonah).await.unwrap();
    channels::mark_read(&pool, general, priya).await.unwrap();

    // Replies don't make the channel unread.
    reply(&pool, general, root, jonah, "Yes").await;
    assert!(inbox::busy_channels(&pool, priya).await.unwrap().is_empty());

    // Maya started it: she hears of it. Priya isn't in it, until she's
    // mentioned; then she hears of what comes after too.
    let replies_to = |who| {
        let pool = pool.clone();
        async move { inbox::mentions(&pool, who, 50).await.unwrap() }
    };
    let mayas = replies_to(maya).await;
    assert_eq!(mayas.len(), 1);
    assert!(mayas[0].reply && mayas[0].thread_id == Some(root) && !mayas[0].read);
    assert!(replies_to(jonah).await.is_empty(), "not their own");
    assert!(replies_to(priya).await.is_empty());

    reply(&pool, general, root, jonah, "@priya can you check?").await;
    reply(&pool, general, root, maya, "Thanks").await;
    let priyas = replies_to(priya).await;
    assert_eq!(
        priyas.iter().map(|m| (m.body.as_str(), m.reply)).collect::<Vec<_>>(),
        [("Thanks", true), ("@priya can you check?", false)]
    );
    // Jonah replied: he hears of Maya's.
    assert_eq!(replies_to(jonah).await.len(), 1);

    // Even hearing everything, they're counted: the channel isn't unread.
    assert_eq!(inbox::counts(&pool, priya).await.unwrap().inbox, 2);
    channels::mark_read(&pool, general, priya).await.unwrap();
    assert_eq!(inbox::counts(&pool, priya).await.unwrap().inbox, 2, "reading the channel isn't reading the thread");
    channels::mark_thread_read(&pool, root, priya).await.unwrap();
    assert_eq!(inbox::counts(&pool, priya).await.unwrap().inbox, 0);
    assert!(replies_to(priya).await.iter().all(|m| m.read));
    // Replying reads it.
    assert!(replies_to(maya).await.iter().all(|m| m.read));

    // Hearing nothing from there: not shown.
    notify::set_board(&pool, board, jonah, NotifyLevel::Nothing).await.unwrap();
    assert!(replies_to(jonah).await.is_empty());
}

#[sqlx::test]
async fn replies_are_pushed_to_those_in_the_thread(pool: PgPool) {
    let (board, general, [maya, jonah, priya]) = board_of_three(&pool).await;
    let root = channels::send(&pool, general, maya, "Launch Friday?", &[]).await.unwrap().unwrap().id;
    push::mark_pushed(&pool, &push::unpushed(&pool, 10).await.unwrap().iter().map(|row| row.id).collect::<Vec<_>>())
        .await
        .unwrap();

    // Only Maya's in it; hearing just mentions, she still hears of replies.
    notify::set_board(&pool, board, maya, NotifyLevel::Mentions).await.unwrap();
    reply(&pool, general, root, jonah, "Yes").await;
    let rows = push::unpushed(&pool, 10).await.unwrap();
    assert_eq!(rows.iter().map(|row| row.user_id).collect::<Vec<_>>(), [maya]);
    assert_eq!(rows[0].channel_thread_id, Some(root));
    push::mark_pushed(&pool, &[rows[0].id]).await.unwrap();

    // Hearing nothing: not even replies.
    notify::set_board(&pool, board, maya, NotifyLevel::Nothing).await.unwrap();
    reply(&pool, general, root, priya, "Maybe").await;
    let told: Vec<_> = push::unpushed(&pool, 10).await.unwrap().into_iter().map(|row| row.user_id).collect();
    assert_eq!(told, [jonah]);
}

#[sqlx::test]
async fn a_message_with_replies_is_emptied_not_deleted(pool: PgPool) {
    let (_, general, [maya, jonah, _]) = board_of_three(&pool).await;
    let root = channels::send(&pool, general, maya, "Launch Friday?", &[]).await.unwrap().unwrap().id;
    channels::react(&pool, general, root, jonah, "👍").await.unwrap();
    let answer = reply(&pool, general, root, jonah, "Yes").await;

    assert!(channels::delete_message(&pool, general, root, maya).await.unwrap());
    let shown = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].deleted && shown[0].body.is_empty() && shown[0].reactions.is_empty());
    assert_eq!(shown[0].thread.as_ref().map(|thread| thread.count), Some(1));
    // Gone, as far as changing it goes.
    assert!(!channels::edit_message(&pool, general, root, maya, "Back").await.unwrap());
    assert_eq!(channels::react(&pool, general, root, jonah, "🎉").await.unwrap(), None);
    assert!(!channels::delete_message(&pool, general, root, maya).await.unwrap());
    assert_eq!(channels::pin(&pool, general, root, maya, true).await.unwrap(), channels::Pinned::Missing);
    // Still a thread to reply in.
    reply(&pool, general, root, maya, "Oops").await;

    // With its last reply, it goes.
    let oops = channels::thread(&pool, general, root).await.unwrap().unwrap().1[1].id;
    assert!(channels::delete_message(&pool, general, answer, jonah).await.unwrap());
    assert_eq!(channels::messages(&pool, general, None, 50).await.unwrap().len(), 1);
    assert!(channels::delete_message(&pool, general, oops, maya).await.unwrap());
    assert!(channels::messages(&pool, general, None, 50).await.unwrap().is_empty());
}
