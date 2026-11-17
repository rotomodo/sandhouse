//! `db::push`: who gets told about what (the `push_notices` triggers), and
//! the iOS devices to tell.

use backend::{
    db::{boards, channels, direct, friends, inbox, notify, push, sessions},
    push::render,
};
use models::{inbox::NoticeKind, notify::NotifyLevel};
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn a_message_is_for_everyone_in_the_conversation_but_its_sender(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = direct::open(&pool, maya.id, jonah.id).await.unwrap();
    channels::send(&pool, id, maya.id, "Hi!\nFree later?", &[]).await.unwrap().unwrap();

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
    let id = direct::open(&pool, maya.id, jonah.id).await.unwrap();
    channels::send(&pool, id, maya.id, "Hi!", &[]).await.unwrap().unwrap();
    channels::mark_read(&pool, id, jonah.id).await.unwrap();
    assert!(push::unpushed(&pool, 10).await.unwrap()[0].read);

    let cursor = push::latest_id(&pool, jonah.id).await.unwrap();
    direct::decline(&pool, id, jonah.id).await.unwrap();
    // Declined requests don't let maya send more; a row would come from a
    // trigger regardless, so check it directly.
    sqlx::query("INSERT INTO channel_messages (channel_id, author_id, body) VALUES ($1, $2, 'Again?')")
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
async fn channel_messages_go_to_whoever_sees_them_and_hears_it_all(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = boards::create(&pool, maya.id, "Rockets").await.unwrap();
    for who in [jonah.id, priya.id] {
        boards::request(&pool, board, who).await.unwrap();
        boards::accept(&pool, board, maya.id, who).await.unwrap();
    }
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    // Everyone but the sender, by default.
    channels::send(&pool, general, maya.id, "Launch at noon", &[]).await.unwrap().unwrap();
    let rows = push::unpushed(&pool, 10).await.unwrap();
    let mut told: Vec<_> = rows.iter().map(|row| row.user_id).collect();
    told.sort();
    let mut expected = vec![jonah.id, priya.id];
    expected.sort();
    assert_eq!(told, expected);
    let notice = render(&rows[0]).unwrap();
    assert_eq!(notice.title, "#general · Rockets");
    assert_eq!(notice.body, "maya: Launch at noon");
    assert_eq!(notice.path, format!("/boards/{board}/c/{general}"));
    push::mark_pushed(&pool, &rows.iter().map(|row| row.id).collect::<Vec<_>>()).await.unwrap();

    // Read before it's sent: not worth sending.
    channels::send(&pool, general, maya.id, "Moved to one", &[]).await.unwrap().unwrap();
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    let rows = push::unpushed(&pool, 10).await.unwrap();
    assert!(rows.iter().find(|row| row.user_id == jonah.id).unwrap().read);
    assert!(!rows.iter().find(|row| row.user_id == priya.id).unwrap().read);
    push::mark_pushed(&pool, &rows.iter().map(|row| row.id).collect::<Vec<_>>()).await.unwrap();

    // Turned down for the board, or for the channel alone: nothing.
    notify::set_board(&pool, board, jonah.id, NotifyLevel::Mentions).await.unwrap();
    notify::set_channel(&pool, Some(board), general, priya.id, Some(NotifyLevel::Nothing)).await.unwrap();
    channels::send(&pool, general, maya.id, "Scrubbed", &[]).await.unwrap().unwrap();
    assert!(push::unpushed(&pool, 10).await.unwrap().is_empty());

    // A private channel: only its members.
    let ops = channels::create_members_only(&pool, board, "ops", maya.id, &[jonah.id], false).await.unwrap().id;
    notify::set_channel(&pool, Some(board), ops, jonah.id, Some(NotifyLevel::All)).await.unwrap();
    channels::send(&pool, ops, maya.id, "Fuel check", &[]).await.unwrap().unwrap();
    let told: Vec<_> = push::unpushed(&pool, 10).await.unwrap().into_iter().map(|row| row.user_id).collect();
    assert_eq!(told, [jonah.id]);
}

#[sqlx::test]
async fn mentions_are_pushed_to_those_who_only_hear_mentions(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = boards::create(&pool, maya.id, "Rockets").await.unwrap();
    for who in [jonah.id, priya.id] {
        boards::request(&pool, board, who).await.unwrap();
        boards::accept(&pool, board, maya.id, who).await.unwrap();
    }
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    notify::set_board(&pool, board, jonah.id, NotifyLevel::Mentions).await.unwrap();
    notify::set_board(&pool, board, priya.id, NotifyLevel::Nothing).await.unwrap();

    channels::send(&pool, general, maya.id, "Status?", &[]).await.unwrap().unwrap();
    assert!(push::unpushed(&pool, 10).await.unwrap().is_empty());
    channels::send(&pool, general, maya.id, "@jonah @priya status?", &[]).await.unwrap().unwrap();
    let told: Vec<_> = push::unpushed(&pool, 10).await.unwrap().into_iter().map(|row| row.user_id).collect();
    assert_eq!(told, [jonah.id]);
}

#[sqlx::test]
async fn levels_are_kept_per_board_and_channel(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Rockets").await.unwrap();
    let other = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    assert_eq!(notify::settings(&pool, board, maya.id).await.unwrap(), Default::default());

    notify::set_board(&pool, board, maya.id, NotifyLevel::Mentions).await.unwrap();
    notify::set_board(&pool, board, maya.id, NotifyLevel::Nothing).await.unwrap();
    assert!(notify::set_channel(&pool, Some(board), general, maya.id, Some(NotifyLevel::All)).await.unwrap());
    // Not a channel on that board.
    assert!(!notify::set_channel(&pool, Some(other), general, maya.id, Some(NotifyLevel::All)).await.unwrap());

    let settings = notify::settings(&pool, board, maya.id).await.unwrap();
    assert_eq!(settings.board, Some(NotifyLevel::Nothing));
    assert_eq!(settings.for_channel(general), NotifyLevel::All);
    assert_eq!(notify::settings(&pool, other, maya.id).await.unwrap(), Default::default());

    assert!(notify::set_channel(&pool, Some(board), general, maya.id, None).await.unwrap());
    assert_eq!(notify::settings(&pool, board, maya.id).await.unwrap().for_channel(general), NotifyLevel::Nothing);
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
async fn only_its_owner_turns_a_device_off(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    sessions::create(&pool, b"maya-session", maya.id, 30).await.unwrap();
    push::register_device(&pool, "ab12", maya.id, b"maya-session", false).await.unwrap();

    push::forget_own_device(&pool, "ab12", jonah.id).await.unwrap();
    assert_eq!(push::devices(&pool, maya.id).await.unwrap().len(), 1, "not Jonah's to forget");
    push::forget_own_device(&pool, "ab12", maya.id).await.unwrap();
    assert!(push::devices(&pool, maya.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn old_rows_are_pruned(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = direct::open(&pool, maya.id, jonah.id).await.unwrap();
    channels::send(&pool, id, maya.id, "Hi!", &[]).await.unwrap().unwrap();
    sqlx::query("UPDATE push_notices SET created_at = now() - interval '4 days'").execute(&pool).await.unwrap();

    assert_eq!(push::prune(&pool, 3).await.unwrap(), 1);
    assert!(push::recent(&pool, jonah.id, 0, 60 * 24 * 7).await.unwrap().is_empty());
}
