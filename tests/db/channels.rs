//! `db::channels`: the channels a board starts with, messages, and who's in
//! voice.

use backend::{
    actions::{Actor, chats},
    db::{
        boards,
        channels::{self, Pinned, VoiceJoin},
    },
};
use models::{
    channel::{ChannelKind, MAX_PINS, Reaction, VOICE_TIMEOUT_SECS},
    voice::{MAX_IN_CALL, VoiceDevice},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    statements, user,
};

/// An app or tab to be in voice from.
pub(crate) fn device(n: u128, label: &str) -> VoiceDevice {
    VoiceDevice { session: Uuid::from_u128(n), label: label.into() }
}

/// Joined, without leaving another channel.
const JOINED: VoiceJoin = VoiceJoin::Joined { left: None };

/// The voice channel a new board starts with.
async fn lounge(pool: &PgPool, board: Uuid) -> Uuid {
    let all = channels::list(pool, board).await.unwrap();
    all.into_iter().find(|channel| channel.kind == ChannelKind::Voice).unwrap().id
}

#[sqlx::test]
async fn a_new_board_has_general_and_a_voice_channel(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();

    let all = channels::list(&pool, board).await.unwrap();
    let kinds: Vec<_> = all.iter().map(|channel| (channel.kind, channel.name.as_str())).collect();
    assert_eq!(kinds, [(ChannelKind::Text, "general"), (ChannelKind::Voice, "Lounge")]);

    // Added ones come after, and only show on their own board.
    let art = channels::create(&pool, board, ChannelKind::Text, "art").await.unwrap();
    assert_eq!(channels::list(&pool, board).await.unwrap().last().unwrap().id, art.id);
    let other = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(channels::find(&pool, other, art.id).await.unwrap().is_none());
    assert!(!channels::delete(&pool, other, art.id).await.unwrap());
    assert!(channels::delete(&pool, board, art.id).await.unwrap());
}

#[sqlx::test]
async fn messages_page_back_newest_first_and_only_their_author_deletes_them(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    let first = channels::send(&pool, general, maya.id, "first", &[]).await.unwrap().unwrap();
    assert_eq!(first.author.id, maya.id);
    let second = channels::send(&pool, general, jonah.id, "second", &[]).await.unwrap().unwrap();

    let page = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(page.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(), ["second", "first"]);
    let older = channels::messages(&pool, general, Some((second.created_at, second.id)), 50).await.unwrap();
    assert_eq!(older.iter().map(|m| m.id).collect::<Vec<_>>(), [first.id]);
    assert_eq!(channels::messages(&pool, general, None, 1).await.unwrap().len(), 1);

    assert!(!channels::delete_message(&pool, general, first.id, jonah.id).await.unwrap());
    assert!(channels::delete_message(&pool, general, first.id, maya.id).await.unwrap());
    assert_eq!(channels::messages(&pool, general, None, 50).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn only_the_author_edits_a_message_and_it_says_so(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let art = channels::create(&pool, board, ChannelKind::Text, "art").await.unwrap().id;
    let message = channels::send(&pool, general, maya.id, "Levle 3 is done", &[]).await.unwrap().unwrap();
    assert!(message.edited_at.is_none());

    assert!(!channels::edit_message(&pool, general, message.id, jonah.id, "mine now").await.unwrap());
    assert!(!channels::edit_message(&pool, art, message.id, maya.id, "elsewhere").await.unwrap());
    // Text alone can't be emptied.
    assert!(!channels::edit_message(&pool, general, message.id, maya.id, "").await.unwrap());
    assert!(channels::edit_message(&pool, general, message.id, maya.id, "Level 3 is done").await.unwrap());

    let shown = &channels::messages(&pool, general, None, 50).await.unwrap()[0];
    assert_eq!(shown.body, "Level 3 is done");
    assert!(shown.edited_at.is_some());
}

#[sqlx::test]
async fn sites_messages_link_to_are_saved_for_their_icons(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let body = "See https://github.com/a and http://plain.org";
    let message = channels::send(&pool, general, maya.id, body, &[]).await.unwrap().unwrap();
    assert!(channels::edit_message(&pool, general, message.id, maya.id, "Now https://docs.rs/sqlx").await.unwrap());

    let sites: Vec<String> =
        sqlx::query_scalar("SELECT domain FROM link_sites ORDER BY domain").fetch_all(&pool).await.unwrap();
    assert_eq!(sites, ["docs.rs", "github.com"]);
}

#[sqlx::test]
async fn reactions_come_with_their_messages_in_the_order_given(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let message = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();
    assert!(message.reactions.is_empty());

    assert_eq!(channels::react(&pool, general, message.id, jonah.id, "🎉").await.unwrap(), Some(true));
    assert_eq!(channels::react(&pool, general, message.id, maya.id, "👍").await.unwrap(), Some(true));
    assert_eq!(channels::react(&pool, general, message.id, maya.id, "🎉").await.unwrap(), Some(true));
    // Twice is once.
    assert_eq!(channels::react(&pool, general, message.id, maya.id, "🎉").await.unwrap(), Some(true));

    let page = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(
        page[0].reactions,
        [
            Reaction { emoji: "🎉".to_owned(), users: vec![jonah.id, maya.id] },
            Reaction { emoji: "👍".to_owned(), users: vec![maya.id] },
        ]
    );

    // Only your own come off.
    channels::unreact(&pool, general, message.id, maya.id, "🎉").await.unwrap();
    channels::unreact(&pool, general, message.id, jonah.id, "👍").await.unwrap();
    let page = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(
        page[0].reactions,
        [
            Reaction { emoji: "🎉".to_owned(), users: vec![jonah.id] },
            Reaction { emoji: "👍".to_owned(), users: vec![maya.id] },
        ]
    );

    // They go with the message.
    assert!(channels::delete_message(&pool, general, message.id, maya.id).await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM channel_reactions").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test]
async fn reactions_stay_in_their_channel_and_have_a_limit(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let art = channels::create(&pool, board, ChannelKind::Text, "art").await.unwrap().id;
    let message = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();

    // Asked about through another channel, there's no such message.
    assert_eq!(channels::react(&pool, art, message.id, maya.id, "👍").await.unwrap(), None);
    assert_eq!(channels::react(&pool, general, Uuid::new_v4(), maya.id, "👍").await.unwrap(), None);
    channels::react(&pool, general, message.id, maya.id, "👍").await.unwrap();
    channels::unreact(&pool, art, message.id, maya.id, "👍").await.unwrap();
    assert_eq!(channels::messages(&pool, general, None, 50).await.unwrap()[0].reactions.len(), 1);

    // Full: no new emoji, but more of one it has.
    let emoji = ["😀", "😃", "😄", "😁", "😆", "😅", "🤣", "😂", "🙂", "🙃"];
    let more = ["😉", "😊", "😇", "🥰", "😍", "🤩", "😘", "😗", "😚"];
    for e in emoji.iter().chain(&more) {
        assert_eq!(channels::react(&pool, general, message.id, maya.id, e).await.unwrap(), Some(true));
    }
    assert_eq!(emoji.len() + more.len() + 1, Reaction::MAX_PER_MESSAGE);
    let jonah = user(&pool, "jonah").await;
    assert_eq!(channels::react(&pool, general, message.id, jonah.id, "🚀").await.unwrap(), Some(false));
    assert_eq!(channels::react(&pool, general, message.id, jonah.id, "👍").await.unwrap(), Some(true));
    let page = channels::messages(&pool, general, None, 50).await.unwrap();
    assert_eq!(page[0].reactions.len(), Reaction::MAX_PER_MESSAGE);
}

#[sqlx::test]
async fn anyone_pins_messages_up_to_a_limit(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let first = channels::send(&pool, general, maya.id, "Rules", &[]).await.unwrap().unwrap().id;
    let second = channels::send(&pool, general, maya.id, "Schedule", &[]).await.unwrap().unwrap().id;

    assert_eq!(channels::pin(&pool, general, first, jonah.id, true).await.unwrap(), Pinned::Done);
    assert_eq!(channels::pin(&pool, general, second, maya.id, true).await.unwrap(), Pinned::Done);
    assert_eq!(channels::pin(&pool, general, second, maya.id, true).await.unwrap(), Pinned::Done, "again is fine");
    let pins = channels::pinned(&pool, general).await.unwrap();
    assert_eq!(
        pins.iter().map(|pin| (pin.id, pin.pinned_by)).collect::<Vec<_>>(),
        [(second, Some(maya.id)), (first, Some(jonah.id))]
    );
    let shown = channels::messages(&pool, general, None, 50).await.unwrap();
    assert!(shown.iter().all(|message| message.pinned_at.is_some()));

    // Unpinned; not in another channel; full at the limit.
    assert_eq!(channels::pin(&pool, general, first, maya.id, false).await.unwrap(), Pinned::Done);
    assert_eq!(channels::pinned(&pool, general).await.unwrap().len(), 1);
    let lounge = lounge(&pool, board).await;
    assert_eq!(channels::pin(&pool, lounge, first, maya.id, true).await.unwrap(), Pinned::Missing);
    for _ in 0..MAX_PINS {
        channels::send(&pool, general, maya.id, "More", &[]).await.unwrap().unwrap();
    }
    sqlx::query("UPDATE channel_messages SET pinned_at = now() WHERE channel_id = $1")
        .bind(general)
        .execute(&pool)
        .await
        .unwrap();
    let newest = channels::send(&pool, general, maya.id, "One too many", &[]).await.unwrap().unwrap().id;
    assert_eq!(channels::pin(&pool, general, newest, maya.id, true).await.unwrap(), Pinned::Full);
}

#[sqlx::test]
async fn search_finds_words_and_parts_of_them_newest_first_in_one_channel(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let mut sent = Vec::new();
    for body in ["Level designs are up", "Notes at https://example.com/api/v2_draft", "A level we cut"] {
        sent.push(channels::send(&pool, general, maya.id, body, &[]).await.unwrap().unwrap().id);
    }
    let [designs, link, gone] = sent[..] else { unreachable!() };
    let reply =
        channels::send_in(&pool, general, Some(designs), maya.id, "Love the level", &[]).await.unwrap().unwrap().id;
    channels::delete_message(&pool, general, gone, maya.id).await.unwrap();
    let ids = |found: Vec<models::channel::ChannelMessage>| found.into_iter().map(|m| m.id).collect::<Vec<_>>();

    // Replies too, newest first, none deleted; by word ("designing" finds
    // "designs").
    assert_eq!(ids(channels::search(&pool, general, "level", 50).await.unwrap()), [reply, designs]);
    assert_eq!(ids(channels::search(&pool, general, "designing", 50).await.unwrap()), [designs]);
    // Part of a word, as typed; `_` and `%` mean themselves.
    assert_eq!(ids(channels::search(&pool, general, "api/v2_dr", 50).await.unwrap()), [link]);
    assert!(channels::search(&pool, general, "v2%", 50).await.unwrap().is_empty());
    // Only that channel's, and no more than asked.
    let lounge = lounge(&pool, board).await;
    assert!(channels::search(&pool, lounge, "level", 50).await.unwrap().is_empty());
    assert_eq!(channels::search(&pool, general, "level", 1).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn whos_typing_is_everyone_lately_but_you_until_they_send(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    channels::typing(&pool, general, maya.id).await.unwrap();
    channels::typing(&pool, general, jonah.id).await.unwrap();
    assert_eq!(channels::typing_now(&pool, general, maya.id).await.unwrap(), [jonah.id]);
    assert_eq!(channels::typing_now(&pool, general, jonah.id).await.unwrap(), [maya.id]);

    // Sending stops it; so does stopping for long enough.
    channels::send(&pool, general, jonah.id, "Done", &[]).await.unwrap().unwrap();
    assert!(channels::typing_now(&pool, general, maya.id).await.unwrap().is_empty());
    sqlx::query("UPDATE channel_typing SET at = now() - interval '1 minute'").execute(&pool).await.unwrap();
    assert!(channels::typing_now(&pool, general, jonah.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn the_last_read_is_kept_for_the_new_line(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;

    assert_eq!(channels::read_at(&pool, general, maya.id).await.unwrap(), None);
    channels::mark_read(&pool, general, maya.id).await.unwrap();
    let first = channels::read_at(&pool, general, maya.id).await.unwrap().unwrap();
    channels::mark_read(&pool, general, maya.id).await.unwrap();
    assert!(channels::read_at(&pool, general, maya.id).await.unwrap().unwrap() >= first);
}

#[sqlx::test]
async fn reading_again_with_nothing_new_leaves_the_last_read_be(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let message = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();

    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    let first = channels::read_at(&pool, general, jonah.id).await.unwrap().unwrap();
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert_eq!(channels::read_at(&pool, general, jonah.id).await.unwrap(), Some(first), "nothing came since");

    // A reply in a thread moves it, as it always has.
    channels::send_in(&pool, general, Some(message.id), maya.id, "And level 4", &[]).await.unwrap().unwrap();
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert!(channels::read_at(&pool, general, jonah.id).await.unwrap().unwrap() > first);
}

#[sqlx::test]
async fn opening_a_chat_is_a_few_queries_however_long_it_is(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let app = || Actor::app(&state, &signed_in(jonah.clone()));
    let root = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap().id;
    channels::send_in(&pool, general, Some(root), jonah.id, "Nice", &[]).await.unwrap().unwrap();
    channels::react(&pool, general, root, jonah.id, "🎉").await.unwrap();
    // Warms the connections: their first use of a type looks it up.
    chats::open(&app(), None, general, Some(root), true).await.unwrap();

    let (few, small) = statements(chats::open(&app(), None, general, None, true)).await;
    let few = few.unwrap();
    assert_eq!(few.messages.len(), 1, "replies stay in their thread");
    assert_eq!(few.messages[0].reactions.len(), 1);
    assert_eq!(few.messages[0].thread.as_ref().map(|thread| thread.count), Some(1));

    for _ in 0..60 {
        channels::send(&pool, general, maya.id, "More", &[]).await.unwrap().unwrap();
    }
    let (many, large) = statements(chats::open(&app(), None, general, None, true)).await;
    assert_eq!(many.unwrap().messages.len() as i64, chats::PAGE_SIZE);
    assert_eq!(large, small, "its queries don't grow with its messages");
    // The access check (the channel, then the board), the last read
    // (marking it) beside the page, then what's on the page beside each
    // other: files, reactions and threads.
    assert!(small <= 7, "opening a chat sent {small} statements");

    // A thread asked for with it comes in the same two rounds: its
    // messages, and marking it read.
    let (with_thread, threaded) = statements(chats::open(&app(), None, general, Some(root), true)).await;
    let thread = with_thread.unwrap().thread.expect("the thread");
    assert_eq!((thread.root.id, thread.replies.len()), (root, 1));
    assert_eq!(thread.root.reactions.len(), 1, "the thread's message is complete too");
    assert!(threaded <= small + 2, "opening a chat with its thread sent {threaded} statements");
}

#[sqlx::test]
async fn opening_a_chat_says_when_it_was_last_read_and_reads_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let app = || Actor::app(&state, &signed_in(jonah.clone()));
    channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();

    // A look ahead (pointing at its link) leaves it unread.
    let peeked = chats::open(&app(), None, general, None, false).await.unwrap();
    assert_eq!((peeked.read_at, peeked.messages.len()), (None, 1));
    assert_eq!(channels::read_at(&pool, general, jonah.id).await.unwrap(), None);

    // Opening it says it was never read, and reads it.
    let opened = chats::open(&app(), None, general, None, true).await.unwrap();
    assert_eq!(opened.read_at, None);
    let read = channels::read_at(&pool, general, jonah.id).await.unwrap().expect("read");

    // Again, with nothing new: the last read, and nothing written.
    let again = chats::open(&app(), None, general, None, true).await.unwrap();
    assert_eq!(again.read_at, Some(read));
    assert_eq!(channels::read_at(&pool, general, jonah.id).await.unwrap(), Some(read));

    // Something new moves it.
    channels::send(&pool, general, maya.id, "Level 4 too", &[]).await.unwrap().unwrap();
    let after = chats::open(&app(), None, general, None, true).await.unwrap();
    assert_eq!((after.read_at, after.messages.len()), (Some(read), 2));
    assert!(channels::read_at(&pool, general, jonah.id).await.unwrap().unwrap() > read);

    // A reply's id isn't a thread; the rest still comes.
    let reply =
        channels::send_in(&pool, general, Some(after.messages[0].id), maya.id, "Hm", &[]).await.unwrap().unwrap();
    let odd = chats::open(&app(), None, general, Some(reply.id), true).await.unwrap();
    assert!(odd.thread.is_none());
    assert_eq!(odd.messages.len(), 2);

    // Someone not on the board gets nothing.
    let vic = user(&pool, "vic").await;
    assert!(chats::open(&Actor::app(&state, &signed_in(vic)), None, general, None, true).await.is_err());
}

#[sqlx::test]
async fn paging_back_doesnt_skip_messages_sent_at_the_same_moment(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    // A state the app can't reach on its own: three messages at one time.
    sqlx::query(
        "INSERT INTO channel_messages (channel_id, author_id, body, created_at)
         SELECT $1, $2, 'same time', now() FROM generate_series(1, 3)",
    )
    .bind(general)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();

    let first = channels::messages(&pool, general, None, 2).await.unwrap();
    let last = first.last().unwrap();
    let rest = channels::messages(&pool, general, Some((last.created_at, last.id)), 2).await.unwrap();
    assert_eq!(first.len() + rest.len(), 3);
}

#[sqlx::test]
async fn people_are_in_one_voice_channel_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let (puzzle_lounge, zine_lounge) = (lounge(&pool, puzzle).await, lounge(&pool, zine).await);
    let laptop = device(1, "Chrome on Mac");

    assert_eq!(channels::join_voice(&pool, puzzle_lounge, maya.id, &laptop).await.unwrap(), JOINED);
    let inside = channels::voice_members(&pool, puzzle, maya.id).await.unwrap();
    assert_eq!(inside.iter().map(|m| (m.channel_id, m.user.id)).collect::<Vec<_>>(), [(puzzle_lounge, maya.id)]);
    assert!(!inside[0].muted);
    assert_eq!(inside[0].device, "Chrome on Mac");

    // Muting shows; checking in for a channel you're not in says so.
    assert!(channels::voice_heartbeat(&pool, puzzle_lounge, maya.id, laptop.session, true).await.unwrap());
    assert!(channels::voice_members(&pool, puzzle, maya.id).await.unwrap()[0].muted);
    assert!(!channels::voice_heartbeat(&pool, zine_lounge, maya.id, laptop.session, false).await.unwrap());

    // Joining another moves you, even on another board, and says where
    // from, to hang up there.
    let moved = channels::join_voice(&pool, zine_lounge, maya.id, &laptop).await.unwrap();
    assert_eq!(moved, VoiceJoin::Joined { left: Some(puzzle_lounge) });
    assert!(channels::voice_members(&pool, puzzle, maya.id).await.unwrap().is_empty());
    assert_eq!(channels::voice_members(&pool, zine, maya.id).await.unwrap().len(), 1);
    assert!(!channels::voice_heartbeat(&pool, puzzle_lounge, maya.id, laptop.session, false).await.unwrap());

    // A late leave for the channel she's moved from leaves her where she is.
    assert!(!channels::leave_voice(&pool, puzzle_lounge, maya.id, laptop.session).await.unwrap());
    assert_eq!(channels::voice_members(&pool, zine, maya.id).await.unwrap().len(), 1);
    assert!(channels::leave_voice(&pool, zine_lounge, maya.id, laptop.session).await.unwrap());
    assert!(channels::voice_members(&pool, zine, maya.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn voice_is_one_device_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let tom = user(&pool, "tom").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let lounge = lounge(&pool, board).await;
    let (laptop, phone) = (device(1, "Mac app"), device(2, "iPhone app"));

    channels::join_voice(&pool, lounge, maya.id, &laptop).await.unwrap();
    let joined_at = channels::voice_members(&pool, board, maya.id).await.unwrap()[0].joined_at;
    // Which app or tab is hers, she sees; nobody else does.
    assert_eq!(channels::voice_members(&pool, board, maya.id).await.unwrap()[0].session, Some(laptop.session));
    let seen_by_tom = channels::voice_members(&pool, board, tom.id).await.unwrap();
    assert_eq!((seen_by_tom[0].session, seen_by_tom[0].device.as_str()), (None, "Mac app"));

    // Connecting from her phone moves her there, in the same place.
    assert_eq!(channels::join_voice(&pool, lounge, maya.id, &phone).await.unwrap(), JOINED);
    let now = channels::voice_members(&pool, board, maya.id).await.unwrap();
    assert_eq!((now.len(), now[0].session, now[0].device.as_str()), (1, Some(phone.session), "iPhone app"));
    assert_eq!(now[0].joined_at, joined_at);
    assert!(channels::in_voice(&pool, lounge, maya.id, phone.session).await.unwrap());
    assert!(!channels::in_voice(&pool, lounge, maya.id, laptop.session).await.unwrap());

    // The laptop hears it's out, and can't take her out from there.
    assert!(!channels::voice_heartbeat(&pool, lounge, maya.id, laptop.session, false).await.unwrap());
    assert!(!channels::leave_voice(&pool, lounge, maya.id, laptop.session).await.unwrap());
    assert!(channels::voice_heartbeat(&pool, lounge, maya.id, phone.session, false).await.unwrap());

    // Who may stay in each room: those in the channel.
    let present = channels::voice_present(&pool, &[lounge, Uuid::from_u128(9)]).await.unwrap();
    assert_eq!(present.get(&lounge), Some(&vec![maya.id]));
    assert_eq!(present.len(), 1);
}

#[sqlx::test]
async fn a_tab_that_stops_checking_in_drops_out(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let lounge = lounge(&pool, board).await;
    let laptop = device(1, "Mac app");
    channels::join_voice(&pool, lounge, maya.id, &laptop).await.unwrap();
    assert!(channels::in_voice(&pool, lounge, maya.id, laptop.session).await.unwrap());

    // A state the app only reaches by waiting.
    sqlx::query("UPDATE voice_presence SET seen_at = now() - make_interval(secs => $1)")
        .bind((VOICE_TIMEOUT_SECS + 1) as f64)
        .execute(&pool)
        .await
        .unwrap();
    assert!(channels::voice_members(&pool, board, maya.id).await.unwrap().is_empty());
    // So she's out of the call too, once it's swept.
    assert!(!channels::in_voice(&pool, lounge, maya.id, laptop.session).await.unwrap());
    assert!(channels::voice_present(&pool, &[lounge]).await.unwrap().is_empty());
}

#[sqlx::test]
async fn a_voice_channel_fills_up(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let lounge = lounge(&pool, board).await;
    let mut people = Vec::new();
    for n in 0..MAX_IN_CALL {
        let person = user(&pool, &format!("player{n}")).await;
        assert_eq!(channels::join_voice(&pool, lounge, person.id, &device(n as u128, "")).await.unwrap(), JOINED);
        people.push(person);
    }

    // One more doesn't fit, and isn't let in.
    let mayas = device(100, "");
    assert_eq!(channels::join_voice(&pool, lounge, maya.id, &mayas).await.unwrap(), VoiceJoin::Full);
    assert!(!channels::in_voice(&pool, lounge, maya.id, mayas.session).await.unwrap());
    assert_eq!(channels::voice_members(&pool, board, maya.id).await.unwrap().len(), MAX_IN_CALL);
    // Someone in it can join again (another device, say).
    assert_eq!(channels::join_voice(&pool, lounge, people[0].id, &device(101, "")).await.unwrap(), JOINED);

    // Someone who's gone quiet doesn't count.
    sqlx::query("UPDATE voice_presence SET seen_at = now() - make_interval(secs => $1) WHERE user_id = $2")
        .bind((VOICE_TIMEOUT_SECS + 1) as f64)
        .bind(people[1].id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(channels::join_voice(&pool, lounge, maya.id, &mayas).await.unwrap(), JOINED);
}
