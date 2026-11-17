//! Files sent in text channels (`db::channel_files`, and
//! `db::channels::send` with files): waiting to be sent, who may have
//! them, what's queued to go from R2, and clearing out those never sent.
//! Also turning a channel the whole board sees into a members-only one and
//! back (`db::channels::make_members_only`, `make_whole_board`).

use backend::{
    db::{channel_files, channels, stored_objects},
    files::{Prepared, keys},
};
use sqlx::{PgPool, types::Uuid};

use crate::{actions::board_with, user};

fn prepared(name: &str) -> Prepared {
    Prepared {
        name: name.to_owned(),
        content_type: "application/octet-stream".to_owned(),
        data: b"hello".to_vec(),
        is_image: false,
        width: None,
        height: None,
    }
}

/// A file `uploader` uploaded to `channel`, kept in Postgres.
async fn upload(pool: &PgPool, channel: Uuid, uploader: Uuid, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    let key = keys::channel_file(Uuid::nil(), channel, id);
    stored_objects::put(pool, &key, "application/octet-stream", b"hello").await.unwrap();
    channel_files::create(pool, id, channel, uploader, &prepared(name), 5, &key).await.unwrap().id
}

/// The same, as if it were in R2: its key isn't in Postgres.
async fn upload_to_r2(pool: &PgPool, channel: Uuid, uploader: Uuid, name: &str) -> (Uuid, String) {
    let id = Uuid::new_v4();
    let key = keys::channel_file(Uuid::nil(), channel, id);
    channel_files::create(pool, id, channel, uploader, &prepared(name), 5, &key).await.unwrap();
    (id, key)
}

async fn gone(pool: &PgPool) -> Vec<String> {
    let mut keys = stored_objects::gone(pool, 100).await.unwrap();
    keys.sort();
    keys
}

#[sqlx::test]
async fn files_go_with_the_message_that_takes_them(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let stranger = user(&pool, "stranger").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    let plan = upload(&pool, general, maya.id, "plan.pdf").await;
    let map = upload(&pool, general, maya.id, "map.png").await;
    // Waiting to be sent, only its uploader has it.
    assert!(channel_files::find_for(&pool, plan, maya.id).await.unwrap().is_some());
    assert!(channel_files::find_for(&pool, plan, jonah.id).await.unwrap().is_none());
    let key = channel_files::find_for(&pool, plan, maya.id).await.unwrap().unwrap().object_key;
    assert_eq!(stored_objects::get(&pool, &key).await.unwrap().as_deref(), Some(&b"hello"[..]));

    // Sent with no text, in the order given.
    let sent = channels::send(&pool, general, maya.id, "", &[map, plan]).await.unwrap().unwrap();
    assert_eq!(sent.body, "");
    assert_eq!(sent.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["map.png", "plan.pdf"]);
    let page = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(page[0].files.iter().map(|file| file.id).collect::<Vec<_>>(), [map, plan]);

    // Now the board's members have it; nobody else does.
    assert!(channel_files::find_for(&pool, plan, jonah.id).await.unwrap().is_some());
    assert!(channel_files::find_for(&pool, plan, stranger.id).await.unwrap().is_none());

    // Sent once is sent: not again, and not by someone else.
    let other = upload(&pool, general, jonah.id, "other.txt").await;
    assert!(channels::send(&pool, general, maya.id, "again", &[plan]).await.unwrap().is_none());
    assert!(channels::send(&pool, general, maya.id, "theirs", &[other]).await.unwrap().is_none());
    // Neither went out.
    assert_eq!(channels::messages(&pool, general, None, 50).await.unwrap().len(), 1);
    // And Jonah's file still waits for him.
    assert!(channel_files::find_for(&pool, other, jonah.id).await.unwrap().is_some());
}

#[sqlx::test]
async fn a_private_channels_files_stay_with_its_members(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;
    let leads = channels::create_members_only(&pool, board, "leads", maya.id, &[jonah.id], false).await.unwrap();

    let file = upload(&pool, leads.id, maya.id, "budget.xlsx").await;
    channels::send(&pool, leads.id, maya.id, "numbers", &[file]).await.unwrap().unwrap();
    assert!(channel_files::find_for(&pool, file, jonah.id).await.unwrap().is_some());
    assert!(channel_files::find_for(&pool, file, priya.id).await.unwrap().is_none());

    // Off the channel, off its files.
    assert!(channels::set_members(&pool, board, leads.id, maya.id, &[]).await.unwrap());
    assert!(channel_files::find_for(&pool, file, jonah.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn deleting_queues_their_objects_to_go(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let art = channels::create(&pool, board, models::channel::ChannelKind::Text, "art").await.unwrap().id;

    let (one, one_key) = upload_to_r2(&pool, general, maya.id, "one.png").await;
    let (_, two_key) = upload_to_r2(&pool, art, maya.id, "two.png").await;
    let kept_here = upload(&pool, general, maya.id, "here.txt").await;
    let message = channels::send(&pool, general, maya.id, "look", &[one, kept_here]).await.unwrap().unwrap();
    assert!(gone(&pool).await.is_empty());

    let here_key = channel_files::find_for(&pool, kept_here, maya.id).await.unwrap().unwrap().object_key;

    // A message deleted takes its files: their objects are queued to go,
    // wherever they are (`FileStore::clear_gone` deletes them).
    assert!(channels::delete_message(&pool, general, message.id, maya.id).await.unwrap());
    let mut both = vec![one_key.clone(), here_key.clone()];
    both.sort();
    assert_eq!(gone(&pool).await, both);

    // So does a channel deleted, files never sent included.
    assert!(channels::delete(&pool, board, art).await.unwrap());
    assert_eq!(gone(&pool).await.len(), 3);
    assert!(gone(&pool).await.contains(&two_key));

    let files = backend::files::FileStore::database(pool.clone());
    files.clear_gone(std::time::Duration::ZERO).await.unwrap();
    assert!(stored_objects::get(&pool, &here_key).await.unwrap().is_none());
    assert!(gone(&pool).await.is_empty());
}

#[sqlx::test]
async fn files_never_sent_are_cleared_out_and_can_be_taken_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    let fresh = upload(&pool, general, maya.id, "fresh.txt").await;
    let (stale, stale_key) = upload_to_r2(&pool, general, maya.id, "stale.txt").await;
    let sent = upload(&pool, general, maya.id, "sent.txt").await;
    channels::send(&pool, general, maya.id, "here", &[sent]).await.unwrap().unwrap();
    sqlx::query("UPDATE channel_files SET created_at = now() - interval '2 days' WHERE id = ANY($1)")
        .bind(vec![stale, sent])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(channel_files::uploaded_last_hour(&pool, maya.id).await.unwrap(), 1);

    // A day on, unsent ones go; sent ones stay.
    assert_eq!(channel_files::prune_unsent(&pool).await.unwrap(), 1);
    assert!(channel_files::find_for(&pool, stale, maya.id).await.unwrap().is_none());
    assert!(channel_files::find_for(&pool, sent, maya.id).await.unwrap().is_some());
    assert_eq!(gone(&pool).await, [stale_key]);

    // Taking one back: only yours, only before it's sent.
    assert!(!channel_files::discard(&pool, general, fresh, jonah.id).await.unwrap());
    assert!(!channel_files::discard(&pool, general, sent, maya.id).await.unwrap());
    assert!(channel_files::discard(&pool, general, fresh, maya.id).await.unwrap());
    assert!(channel_files::find_for(&pool, fresh, maya.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_channel_can_close_to_chosen_members_and_open_again(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;
    let all = channels::list(&pool, board).await.unwrap();
    let general = all[0].id;
    let lounge = all[1].id;

    // Whoever closes it stays on it.
    assert!(channels::make_members_only(&pool, board, general, maya.id, &[jonah.id]).await.unwrap());
    let found = channels::find(&pool, board, general).await.unwrap().unwrap();
    assert_eq!(found.members, Some(vec![maya.id, jonah.id]));
    assert!(!channels::visible(&pool, general, priya.id).await.unwrap());
    // Only once, and only text channels.
    assert!(!channels::make_members_only(&pool, board, general, maya.id, &[]).await.unwrap());
    assert!(!channels::make_members_only(&pool, board, lounge, maya.id, &[]).await.unwrap());

    let opened = channels::make_whole_board(&pool, board, general).await.unwrap().unwrap();
    let found = channels::find(&pool, board, general).await.unwrap().unwrap();
    assert_eq!(found.members, None);
    assert_eq!(opened, found, "it returns the channel as it is now");
    assert!(channels::visible(&pool, general, priya.id).await.unwrap());
    assert!(channels::make_whole_board(&pool, board, general).await.unwrap().is_none());

    // A chat stays a chat.
    let chat = channels::create_members_only(&pool, board, "", maya.id, &[jonah.id], true).await.unwrap();
    assert!(channels::make_whole_board(&pool, board, chat.id).await.unwrap().is_none());
}
