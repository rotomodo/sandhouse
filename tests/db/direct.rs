//! Direct chats (`db::direct`, `actions::chats`): message requests,
//! folders, and who may do what, through the actions the app calls.

use models::{
    conversation::{ConversationSummary, Folder},
    user::User,
};
use backend::{
    actions::{
        ActionError, Actor,
        chats::{self, ChatNeed},
    },
    db::{self, direct, friends},
    state::AppState,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, signed_in, state},
    user,
};

/// `user`'s view of the chat, from their inbox list.
async fn seen_by(pool: &PgPool, user: Uuid, id: Uuid) -> Option<ConversationSummary> {
    direct::list(pool, user).await.unwrap().into_iter().find(|row| row.id == id)
}

/// `from` messages `to`, as `api::conversations::start_conversation` does.
async fn start(state: &AppState, from: &User, to: &User, body: &str) -> Uuid {
    chats::start_direct(&Actor::app(state, &signed_in(from.clone())), to.id, body).await.unwrap().0
}

/// What `who` may `need` in the chat: `Ok`, or how they're refused.
async fn may(state: &AppState, who: &User, chat: Uuid, need: ChatNeed) -> Result<(), &'static str> {
    match Actor::app(state, &signed_in(who.clone())).chat(None, chat, need).await {
        Ok(_) => Ok(()),
        Err(ActionError::NotFound(_)) => Err("not found"),
        Err(ActionError::Forbidden(_)) => Err("forbidden"),
        Err(err) => panic!("{err:?}"),
    }
}

async fn say(state: &AppState, who: &User, chat: Uuid, body: &str) -> Result<Uuid, ActionError> {
    let actor = Actor::app(state, &signed_in(who.clone()));
    chats::send(&actor, None, chat, None, body, &[]).await.map(|sent| sent.id)
}

#[sqlx::test]
async fn a_message_from_a_stranger_is_a_request_with_one_message(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi! Saw your capstone post.").await;

    let theirs = seen_by(&pool, jonah.id, id).await.unwrap();
    assert_eq!(theirs.folder, Folder::Requests);
    assert_eq!(theirs.unread_count, 1);
    assert_eq!(theirs.last_message.unwrap().body, "Hi! Saw your capstone post.");
    let counts = direct::counts(&pool, jonah.id).await.unwrap();
    assert_eq!((counts.unread, counts.requests), (0, 1));

    let mine = seen_by(&pool, maya.id, id).await.unwrap();
    assert_eq!(mine.folder, Folder::Messages);
    assert!(mine.request_pending);
    assert_eq!(may(&state, &maya, id, ChatNeed::Send).await, Err("forbidden"));
    assert_eq!(may(&state, &jonah, id, ChatNeed::Send).await, Ok(()));
}

#[sqlx::test]
async fn a_request_is_locked_but_its_sender_may_change_or_take_back_their_message(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;
    let first = db::channels::messages(&pool, id, None, 10).await.unwrap()[0].id;

    // Neither may react, pin, attach, reply in a thread or type.
    assert_eq!(may(&state, &maya, id, ChatNeed::Act).await, Err("forbidden"));
    assert_eq!(may(&state, &jonah, id, ChatNeed::Act).await, Err("forbidden"));
    let as_jonah = Actor::app(&state, &signed_in(jonah.clone()));
    assert!(matches!(chats::react(&as_jonah, None, id, first, "👍").await, Err(ActionError::Forbidden(_))));

    // Maya may still fix her message, or take it back, which takes back
    // the request: it's gone from jonah's lists, and she may write again.
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    chats::edit(&as_maya, None, id, first, "Hi! (edited)").await.unwrap();
    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().last_message.unwrap().body, "Hi! (edited)");
    chats::delete(&as_maya, None, id, first).await.unwrap();
    assert!(seen_by(&pool, jonah.id, id).await.is_none());
    assert_eq!(direct::counts(&pool, jonah.id).await.unwrap().requests, 0);
    assert!(!seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(may(&state, &maya, id, ChatNeed::Send).await, Ok(()));
}

#[sqlx::test]
async fn replying_accepts_the_request_and_unlocks_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    say(&state, &jonah, id, "Hey, what's up?").await.unwrap();

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
    assert!(!seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(may(&state, &maya, id, ChatNeed::Send).await, Ok(()));
    assert_eq!(may(&state, &maya, id, ChatNeed::Act).await, Ok(()));
    // Writing is reading: jonah has nothing unread, maya has his reply.
    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().unread_count, 0);
    let counts = direct::counts(&pool, maya.id).await.unwrap();
    assert_eq!((counts.unread, counts.requests), (1, 0));
}

#[sqlx::test]
async fn accepting_lets_the_sender_send_more(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    assert!(direct::accept(&pool, id, jonah.id).await.unwrap());

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
    assert!(say(&state, &maya, id, "Thanks!").await.is_ok());
    assert_eq!(may(&state, &jonah, id, ChatNeed::Act).await, Ok(()));
}

#[sqlx::test]
async fn friends_skip_the_requests(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();

    let id = start(&state, &maya, &jonah, "Hi!").await;

    let theirs = seen_by(&pool, jonah.id, id).await.unwrap();
    assert_eq!(theirs.folder, Folder::Messages);
    assert!(theirs.friends);
    assert!(!seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(may(&state, &jonah, id, ChatNeed::Act).await, Ok(()));
}

#[sqlx::test]
async fn becoming_friends_moves_a_request_to_messages(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();

    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
}

#[sqlx::test]
async fn a_declined_request_disappears_and_stays_closed(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    // Only a request can be declined, and only by the one it's to.
    assert!(!direct::decline(&pool, id, maya.id).await.unwrap());
    assert!(direct::decline(&pool, id, jonah.id).await.unwrap());

    assert!(seen_by(&pool, jonah.id, id).await.is_none());
    assert_eq!(direct::counts(&pool, jonah.id).await.unwrap().requests, 0);
    // Still there for maya, still waiting.
    assert!(seen_by(&pool, maya.id, id).await.unwrap().request_pending);
    assert_eq!(may(&state, &maya, id, ChatNeed::Send).await, Err("forbidden"));

    // Messaging maya later brings it back.
    assert_eq!(direct::open(&pool, jonah.id, maya.id).await.unwrap(), id);
    assert_eq!(seen_by(&pool, jonah.id, id).await.unwrap().folder, Folder::Messages);
}

#[sqlx::test]
async fn a_pair_has_one_chat_and_others_cant_see_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let leo = user(&pool, "leo").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    assert_eq!(direct::open(&pool, jonah.id, maya.id).await.unwrap(), id);
    assert_eq!(direct::with(&pool, maya.id, jonah.id).await.unwrap(), Some(id));
    assert_eq!(direct::with(&pool, leo.id, jonah.id).await.unwrap(), None);

    assert_eq!(may(&state, &leo, id, ChatNeed::Read).await, Err("not found"));
    assert!(direct::find(&pool, leo.id, id).await.unwrap().is_none());
    assert!(!direct::accept(&pool, id, leo.id).await.unwrap());
}

#[sqlx::test]
async fn a_direct_chat_isnt_on_any_board_or_reachable_through_mcp(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    assert!(matches!(as_maya.chat(Some(board), id, ChatNeed::Read).await, Err(ActionError::NotFound(_))));
    let token = bearer(maya.id, true);
    let through_mcp = Actor::mcp(&state, &token);
    assert!(matches!(through_mcp.chat(None, id, ChatNeed::Read).await, Err(ActionError::NotFound(_))));
    // Not a busy channel in anyone's inbox: it has the Messages dot.
    assert!(db::inbox::busy_channels(&pool, jonah.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn blocking_stops_writing_but_not_reading(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();
    let id = start(&state, &maya, &jonah, "Hi!").await;

    db::blocks::block(&pool, jonah.id, maya.id).await.unwrap();

    for who in [&maya, &jonah] {
        assert_eq!(may(&state, who, id, ChatNeed::Read).await, Ok(()));
        assert_eq!(may(&state, who, id, ChatNeed::Own).await, Ok(()));
        assert_eq!(may(&state, who, id, ChatNeed::Send).await, Err("forbidden"));
        assert_eq!(may(&state, who, id, ChatNeed::Act).await, Err("forbidden"));
    }
    // And no new chat either.
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    assert!(matches!(chats::start_direct(&as_maya, jonah.id, "Hello?").await, Err(ActionError::Forbidden(_))));
}

#[sqlx::test]
async fn deleting_an_account_deletes_its_direct_chats(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = start(&state, &maya, &jonah, "Hi!").await;

    assert!(db::users::delete(&pool, maya.id).await.unwrap());

    assert!(seen_by(&pool, jonah.id, id).await.is_none());
    assert!(db::channels::find_any(&pool, id).await.unwrap().is_none());
}
