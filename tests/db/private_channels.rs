//! Text channels only chosen members see, and chats among a few of a
//! board's members (`db::channels::create_members_only` and the rest):
//! who finds them, who hears about them, and leaving.

use backend::{
    db::{boards, channels, inbox},
    gateway,
};
use models::{gateway::Topic, inbox::BUSY_CHANNEL};
use sqlx::PgPool;

use crate::{
    actions::{board_with, state},
    user,
};

#[sqlx::test]
async fn only_its_members_find_a_private_channel(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let stranger = user(&pool, "stranger").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;

    // Someone not on the board is left off the list.
    let leads =
        channels::create_members_only(&pool, board, "leads", maya.id, &[jonah.id, stranger.id], false).await.unwrap();
    assert_eq!(leads.members, Some(vec![maya.id, jonah.id]));
    assert!(!leads.is_chat);
    for (who, sees) in [(maya.id, true), (jonah.id, true), (priya.id, false)] {
        let listed = channels::list_for(&pool, board, who).await.unwrap().iter().any(|it| it.id == leads.id);
        assert_eq!(listed, sees);
        assert_eq!(channels::visible(&pool, leads.id, who).await.unwrap(), sees);
    }
    // The board-wide list leaves it out (meetings' places, MCP).
    assert!(channels::list(&pool, board).await.unwrap().iter().all(|it| it.id != leads.id));

    // Only its members hear about its messages, or see it busy.
    let state = state(&pool);
    assert!(
        gateway::allowed(&state, jonah.id, vec![Topic::Channel(leads.id)]).await.contains(&Topic::Channel(leads.id))
    );
    assert!(gateway::allowed(&state, priya.id, vec![Topic::Channel(leads.id)]).await.is_empty());
    for n in 0..=BUSY_CHANNEL {
        channels::send(&pool, leads.id, maya.id, &format!("plan {n}"), &[]).await.unwrap().unwrap();
    }
    assert!(inbox::busy_channels(&pool, jonah.id).await.unwrap().iter().any(|busy| busy.channel_id == leads.id));
    assert!(inbox::busy_channels(&pool, priya.id).await.unwrap().is_empty());

    // New members: Priya in, Jonah out; whoever changes it stays.
    assert!(channels::set_members(&pool, board, leads.id, maya.id, &[priya.id]).await.unwrap());
    let found = channels::find(&pool, board, leads.id).await.unwrap().unwrap();
    assert_eq!(found.members, Some(vec![maya.id, priya.id]));
    // Not for a channel the whole board sees.
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    assert!(!channels::set_members(&pool, board, general, maya.id, &[priya.id]).await.unwrap());

    // Leaving the board takes you off it.
    assert!(boards::remove(&pool, board, priya.id).await.unwrap());
    let found = channels::find(&pool, board, leads.id).await.unwrap().unwrap();
    assert_eq!(found.members, Some(vec![maya.id]));
}

#[sqlx::test]
async fn a_chat_is_found_again_grows_and_goes_when_everyone_leaves(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;

    let chat = channels::create_members_only(&pool, board, "", maya.id, &[jonah.id], true).await.unwrap();
    assert!(chat.is_chat && chat.name.is_empty());
    assert_eq!(chat.title(Some(maya.id), |id| (id == jonah.id).then(|| "jonah".to_owned())), "jonah");
    // The same people, in any order, find it again; others don't.
    assert_eq!(channels::chat_among(&pool, board, &[jonah.id, maya.id]).await.unwrap(), Some(chat.id));
    assert_eq!(channels::chat_among(&pool, board, &[maya.id, priya.id]).await.unwrap(), None);
    assert!(!channels::visible(&pool, chat.id, priya.id).await.unwrap());

    // Anyone in it adds people.
    assert!(channels::add_to_chat(&pool, board, chat.id, &[priya.id]).await.unwrap());
    assert!(channels::visible(&pool, chat.id, priya.id).await.unwrap());
    assert_eq!(channels::chat_among(&pool, board, &[jonah.id, maya.id]).await.unwrap(), None, "it's three now");

    // Leaving; the last one out takes it.
    for who in [maya.id, jonah.id] {
        assert!(channels::leave(&pool, board, chat.id, who).await.unwrap());
        assert!(channels::find(&pool, board, chat.id).await.unwrap().is_some());
    }
    assert!(!channels::leave(&pool, board, chat.id, maya.id).await.unwrap(), "already out");
    assert!(channels::leave(&pool, board, chat.id, priya.id).await.unwrap());
    assert!(channels::find(&pool, board, chat.id).await.unwrap().is_none());
}
