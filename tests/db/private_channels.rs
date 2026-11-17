//! Text channels only chosen members see, and chats among a few of a
//! board's members (`db::channels::create_members_only` and the rest):
//! who finds them, who hears about them, naming chats, and leaving.

use backend::{
    db::{boards, channels, inbox},
    gateway,
};
use models::gateway::Topic;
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

    // Only its members hear about its messages, or see them in the inbox.
    let state = state(&pool);
    assert!(
        gateway::allowed(&state, jonah.id, vec![Topic::Channel(leads.id)], &Default::default())
            .await
            .contains(&Topic::Channel(leads.id))
    );
    assert!(gateway::allowed(&state, priya.id, vec![Topic::Channel(leads.id)], &Default::default()).await.is_empty());
    channels::send(&pool, leads.id, maya.id, "plan", &[]).await.unwrap().unwrap();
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
async fn members_keep_the_order_they_were_added_in(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let ines = user(&pool, "ines").await;
    let omar = user(&pool, "omar").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id, ines.id, omar.id]).await;

    // Not sorted by id or name: the order they were given in, repeats once.
    let chat = channels::create_members_only(&pool, board, "", maya.id, &[priya.id, omar.id, jonah.id, priya.id], true)
        .await
        .unwrap();
    assert_eq!(chat.members, Some(vec![maya.id, priya.id, omar.id, jonah.id]));

    // Those added later come after.
    assert!(channels::add_to_chat(&pool, board, chat.id, &[ines.id, jonah.id]).await.unwrap());
    let found = channels::find(&pool, board, chat.id).await.unwrap().unwrap();
    assert_eq!(found.members, Some(vec![maya.id, priya.id, omar.id, jonah.id, ines.id]));
}

#[sqlx::test]
async fn a_named_chat_stands_apart_and_can_be_renamed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let name_of = |id| (id == jonah.id).then(|| "jonah".to_owned());

    let plain = channels::create_members_only(&pool, board, "", maya.id, &[jonah.id], true).await.unwrap();
    let named =
        channels::create_members_only(&pool, board, "Launch planning", maya.id, &[jonah.id], true).await.unwrap();
    assert_eq!(named.title(Some(maya.id), name_of), "Launch planning");
    // The same people's unnamed chat is still the one found again.
    assert_eq!(channels::chat_among(&pool, board, &[jonah.id, maya.id]).await.unwrap(), Some(plain.id));

    // Renamed for everyone in it; emptied, it goes by who's in it again.
    let renamed = channels::rename_chat(&pool, board, named.id, "Launch").await.unwrap().unwrap();
    let found = channels::find(&pool, board, named.id).await.unwrap().unwrap();
    assert_eq!(found.title(Some(jonah.id), name_of), "Launch");
    assert_eq!(renamed, found, "it returns the chat as it is now, members and all");
    channels::rename_chat(&pool, board, named.id, "").await.unwrap().unwrap();
    let found = channels::find(&pool, board, named.id).await.unwrap().unwrap();
    assert_eq!(found.title(Some(maya.id), name_of), "jonah");

    // Only chats, and only on their own board.
    let leads = channels::create_members_only(&pool, board, "leads", maya.id, &[jonah.id], false).await.unwrap();
    assert!(channels::rename_chat(&pool, board, leads.id, "Leads").await.unwrap().is_none());
    let other = board_with(&pool, maya.id, &[]).await;
    assert!(channels::rename_chat(&pool, other, named.id, "Elsewhere").await.unwrap().is_none());
}

#[sqlx::test]
async fn starting_a_chat_opens_the_one_among_the_same_people_and_needs_someone_on_the_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let stranger = user(&pool, "stranger").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;

    let chat = channels::start_chat(&pool, board, maya.id, "", &[priya.id, jonah.id]).await.unwrap().unwrap();
    assert_eq!(chat.members, Some(vec![maya.id, priya.id, jonah.id]), "in the order given, the starter first");
    let again = channels::start_chat(&pool, board, maya.id, "", &[jonah.id, priya.id]).await.unwrap().unwrap();
    assert_eq!(again.id, chat.id);
    let named = channels::start_chat(&pool, board, maya.id, "Launch", &[jonah.id, priya.id]).await.unwrap().unwrap();
    assert_ne!(named.id, chat.id, "a named chat is always new");

    // Nobody on the board: no chat at all, nothing left behind.
    let before = channels::list_for(&pool, board, maya.id).await.unwrap().len();
    assert!(channels::start_chat(&pool, board, maya.id, "", &[stranger.id]).await.unwrap().is_none());
    assert_eq!(channels::list_for(&pool, board, maya.id).await.unwrap().len(), before);
    // Someone who isn't is left off.
    let some = channels::start_chat(&pool, board, maya.id, "Pair", &[stranger.id, jonah.id]).await.unwrap().unwrap();
    assert_eq!(some.members, Some(vec![maya.id, jonah.id]));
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
