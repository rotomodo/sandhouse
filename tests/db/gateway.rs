//! The gateway's server side: the triggers that announce changes (the
//! `change_notices` migration), the bus that carries them and carets between
//! servers (`bus`), and who may hear about what (`gateway::allowed`).

use std::{collections::HashSet, sync::Arc, time::Duration};

use backend::{
    bus::{self, Bus, Notice},
    carets::CaretNotice,
    db::{boards, channels, diagrams, direct, pages, space_docs::WriteOpts, spaces, work_items},
    gateway, presence,
};
use models::{
    channel::ChannelKind,
    collab::Bytes,
    diagram::{DiagramDoc, Shape, ShapeKind},
    gateway::{Caret, MAX_TOPICS, Topic},
    space::SpaceKind,
    work_item::{WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, postgres::PgListener, types::Uuid};

use crate::{actions::state, diagrams::new_diagram, notes, space_of, todo, user};

/// Listens on the notices' channel, as each server's bus does.
async fn listen(pool: &PgPool) -> PgListener {
    let mut listener = PgListener::connect_with(pool).await.unwrap();
    listener.listen(bus::CHANNEL).await.unwrap();
    listener
}

/// The topics announced since the last call: everything that arrives within
/// a moment of each other.
async fn heard(listener: &mut PgListener) -> HashSet<Topic> {
    let mut topics = HashSet::new();
    while let Ok(Ok(notice)) = tokio::time::timeout(Duration::from_millis(300), listener.recv()).await {
        topics.insert(serde_json::from_str(notice.payload()).expect("a topic"));
    }
    topics
}

#[sqlx::test]
async fn a_channel_message_reaches_the_channel_and_its_boards_nav(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let mut listener = listen(&pool).await;

    let message = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();
    // Sending reads the channel for its author, which her inbox shows.
    assert_eq!(
        heard(&mut listener).await,
        HashSet::from([Topic::Channel(general), Topic::BoardNav(board), Topic::Inbox(maya.id)])
    );

    assert!(channels::delete_message(&pool, general, message.id, maya.id).await.unwrap());
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Channel(general), Topic::BoardNav(board)]));
}

#[sqlx::test]
async fn reactions_and_edits_reach_the_channel_but_not_its_boards_nav(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let message = channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();
    let mut listener = listen(&pool).await;

    assert_eq!(channels::react(&pool, general, message.id, maya.id, "🎉").await.unwrap(), Some(true));
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Channel(general)]));
    channels::unreact(&pool, general, message.id, maya.id, "🎉").await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Channel(general)]));
    assert!(channels::edit_message(&pool, general, message.id, maya.id, "Level 4 is done").await.unwrap());
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Channel(general)]));
}

#[sqlx::test]
async fn typing_reaches_its_own_topic_not_the_channels(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let mut listener = listen(&pool).await;

    channels::typing(&pool, general, maya.id).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::ChannelTyping(general)]));
    // Again straight away: left be, so nobody's woken.
    channels::typing(&pool, general, maya.id).await.unwrap();
    // Sending stops it.
    channels::send(&pool, general, maya.id, "Done", &[]).await.unwrap().unwrap();
    let topics = heard(&mut listener).await;
    assert!(topics.contains(&Topic::ChannelTyping(general)) && topics.contains(&Topic::Channel(general)));
}

#[sqlx::test]
async fn a_direct_message_reaches_the_conversation_and_the_others_badges(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = direct::open(&pool, maya.id, jonah.id).await.unwrap();
    let mut listener = listen(&pool).await;

    channels::send(&pool, id, maya.id, "Want to team up?", &[]).await.unwrap().unwrap();
    let topics = heard(&mut listener).await;
    assert!(topics.contains(&Topic::Conversation(id)));
    assert!(topics.contains(&Topic::Inbox(jonah.id)), "the one it's for gets a badge");
    // Sending also reads the conversation for the sender (and accepts a
    // request), which her own badges can show.
    assert!(topics.contains(&Topic::Inbox(maya.id)));
}

#[sqlx::test]
async fn the_nav_hears_of_renames_but_not_of_page_bodies_or_heartbeats(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let page = pages::create(&pool, board, space, None, maya.id, "Ideas", "").await.unwrap().unwrap();
    let lounge =
        channels::list(&pool, board).await.unwrap().into_iter().find(|c| c.kind == ChannelKind::Voice).unwrap().id;
    let laptop = crate::channels::device(1, "Mac app");
    channels::join_voice(&pool, lounge, maya.id, &laptop).await.unwrap();
    let mut listener = listen(&pool).await;

    assert!(crate::save_page(&pool, board, page, maya.id, "Ideas", "Ice world, lava world.").await.unwrap());
    assert!(channels::voice_heartbeat(&pool, lounge, maya.id, laptop.session, false).await.unwrap());
    // Only apps keeping the board's documents hear of its body.
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardDocs(board)]), "nothing the nav shows changed");

    let renamed = crate::edit_page(&pool, board, page, maya.id, Some("Level ideas"), crate::Body::Keep).await.unwrap();
    assert_eq!(renamed, backend::db::space_docs::Changed::Done(()));
    // The board's list of documents shows the title too.
    assert_eq!(
        heard(&mut listener).await,
        HashSet::from([Topic::BoardNav(board), Topic::BoardDocs(board), Topic::BoardList(board)])
    );
    // Muting shows next to your name.
    assert!(channels::voice_heartbeat(&pool, lounge, maya.id, laptop.session, true).await.unwrap());
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardNav(board)]));
    // So does where she's connected from.
    let phone = crate::channels::device(2, "iPhone app");
    channels::join_voice(&pool, lounge, maya.id, &phone).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardNav(board)]));
    channels::leave_voice(&pool, lounge, maya.id, phone.session).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardNav(board)]));
}

#[sqlx::test]
async fn a_work_item_reaches_its_space(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let items = todo(&pool, board).await;
    let mut listener = listen(&pool).await;

    let item = WorkItemInput::new("Fix the lever".into(), WorkItemState::Todo);
    work_items::create(&pool, board, items, maya.id, &item).await.unwrap().unwrap();
    // And its body, a document of the board's, new to its list.
    assert_eq!(
        heard(&mut listener).await,
        HashSet::from([Topic::Space(items), Topic::BoardDocs(board), Topic::BoardList(board)])
    );
}

#[sqlx::test]
async fn a_diagram_save_and_a_pointer_reach_their_own_topics(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = new_diagram(&pool, board, space, maya.id, "Architecture", &DiagramDoc::default()).await;
    let mut listener = listen(&pool).await;

    // A diagram is a space document: a save is announced as one.
    let doc = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Rect, 0.0, 0.0, 100.0, 60.0)], edges: Vec::new() };
    let file = serde_json::json!({ "title": "Architecture", "shapes": doc.shapes, "edges": doc.edges });
    backend::db::space_docs::write(&pool, board, id, file, maya.id, WriteOpts::at(None)).await.unwrap();
    // A shape more is a size the board's list shows.
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardDocs(board), Topic::BoardList(board)]));

    // A pointer moving isn't a change to the drawing.
    diagrams::point(&pool, id, maya.id, 10.0, 20.0).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::DiagramCursors(id)]));
    diagrams::unpoint(&pool, id, maya.id).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::DiagramCursors(id)]));
}

#[sqlx::test]
async fn the_bus_passes_notices_from_postgres_to_this_servers_connections(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let bus = Bus::start(pool.clone());
    let mut notices = bus.subscribe();
    // Once it's listening it says to resync: anything before was missed.
    let first = tokio::time::timeout(Duration::from_secs(5), notices.recv()).await.unwrap().unwrap();
    assert_eq!(first, Notice::Resync);

    channels::send(&pool, general, maya.id, "Hello", &[]).await.unwrap().unwrap();
    let mut heard = HashSet::new();
    while heard.len() < 2 {
        match tokio::time::timeout(Duration::from_secs(5), notices.recv()).await.unwrap().unwrap() {
            Notice::Changed(topic) => heard.insert(topic),
            Notice::Resync => panic!("no reason to resync"),
            Notice::Edit { .. } | Notice::Missed { .. } | Notice::Caret(_) => panic!("no document is open"),
        };
    }
    assert_eq!(heard, HashSet::from([Topic::Channel(general), Topic::BoardNav(board)]));
}

#[sqlx::test]
async fn carets_reach_only_the_servers_with_their_document_open(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let bus = Bus::start(pool.clone());
    let mut notices = bus.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(5), notices.recv()).await.unwrap().unwrap();
    assert_eq!(first, Notice::Resync);

    let (open, closed) = (Uuid::new_v4(), Uuid::new_v4());
    bus.open_doc(open);
    let caret = Caret { anchor: Bytes(vec![1, 2]), head: Bytes(vec![3]) };
    for doc in [closed, open] {
        let notice = CaretNotice { doc, user: maya.id, caret: Some(caret.clone()) };
        backend::db::carets::announce(&pool, &serde_json::to_string(&notice).unwrap()).await.unwrap();
    }
    // In order: the one for the document nobody here has open never came.
    let heard = tokio::time::timeout(Duration::from_secs(5), notices.recv()).await.unwrap().unwrap();
    assert_eq!(heard, Notice::Caret(Arc::new(CaretNotice { doc: open, user: maya.id, caret: Some(caret) })));
}

#[sqlx::test]
async fn you_only_hear_about_what_you_could_read(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let state = state(&pool);
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let shared = todo(&pool, board).await;
    let private = spaces::create(&pool, board, SpaceKind::Pages, "Diary", None, maya.id, true).await.unwrap().id;
    let chat = direct::open(&pool, maya.id, jonah.id).await.unwrap();
    let theirs = direct::open(&pool, jonah.id, user(&pool, "ana").await.id).await.unwrap();

    let all = vec![
        Topic::BoardNav(board),
        Topic::Channel(general),
        Topic::Space(shared),
        Topic::Space(private),
        Topic::Conversation(chat),
        Topic::Conversation(theirs),
        Topic::Inbox(maya.id),
        Topic::Inbox(jonah.id),
        Topic::Channel(Uuid::new_v4()),
    ];
    let mayas = gateway::allowed(&state, maya.id, all.clone(), &HashSet::new()).await;
    assert_eq!(
        mayas,
        [
            Topic::BoardNav(board),
            Topic::Channel(general),
            Topic::Space(shared),
            Topic::Space(private),
            Topic::Conversation(chat),
            Topic::Inbox(maya.id)
        ],
        "her board, her own private space, her conversation, her badges; nothing that isn't there"
    );
    // Jonah isn't on the board.
    let jonahs = gateway::allowed(&state, jonah.id, all, &HashSet::new()).await;
    assert_eq!(jonahs, [Topic::Conversation(chat), Topic::Conversation(theirs), Topic::Inbox(jonah.id)]);
}

#[sqlx::test]
async fn subscriptions_are_capped_and_repeats_dropped(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let state = state(&pool);
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let mut wanted = vec![Topic::Inbox(maya.id), Topic::Inbox(maya.id)];
    for n in 0..MAX_TOPICS + 5 {
        let channel = channels::create(&pool, board, ChannelKind::Text, &format!("room-{n}")).await.unwrap();
        wanted.push(Topic::Channel(channel.id));
    }
    let allowed = gateway::allowed(&state, maya.id, wanted.clone(), &HashSet::new()).await;
    assert_eq!(allowed.len(), MAX_TOPICS);
    assert_eq!(allowed[0], Topic::Inbox(maya.id), "in the order asked");
    assert_eq!(allowed[1..], wanted[2..MAX_TOPICS + 1], "the repeat taken out");
}

#[sqlx::test]
async fn resubscribing_checks_only_whats_new(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let state = state(&pool);
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let rooms = channels::list(&pool, board).await.unwrap();
    let (general, other) = (Topic::Channel(rooms[0].id), Topic::Channel(rooms[1].id));
    let first = gateway::allowed(&state, maya.id, vec![Topic::BoardNav(board), general], &HashSet::new()).await;
    let heard: HashSet<Topic> = first.iter().copied().collect();

    // A page change sends the whole set again: what's heard isn't checked.
    let (again, sent) =
        crate::statements(gateway::allowed(&state, maya.id, vec![Topic::BoardNav(board), general], &heard)).await;
    assert_eq!(again, first);
    assert_eq!(sent, 0);
    let (more, sent) =
        crate::statements(gateway::allowed(&state, maya.id, vec![Topic::BoardNav(board), general, other], &heard))
            .await;
    assert_eq!(more, [Topic::BoardNav(board), general, other]);
    assert!(sent > 0, "the new one is checked");
}

#[sqlx::test]
async fn a_chats_messages_and_typing_are_checked_once(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let state = state(&pool);
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    // Warms the connection: its first use of a type looks it up.
    gateway::allowed(&state, maya.id, vec![Topic::Channel(general)], &HashSet::new()).await;

    let (one, alone) =
        crate::statements(gateway::allowed(&state, maya.id, vec![Topic::Channel(general)], &HashSet::new())).await;
    assert_eq!(one, [Topic::Channel(general)]);
    let both = vec![Topic::Channel(general), Topic::ChannelTyping(general)];
    let (allowed, together) = crate::statements(gateway::allowed(&state, maya.id, both.clone(), &HashSet::new())).await;
    assert_eq!(allowed, both);
    assert_eq!(together, alone);
}

#[sqlx::test]
async fn reading_a_channel_again_with_nothing_new_is_quiet(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = crate::actions::board_with(&pool, maya.id, &[jonah.id]).await;
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    channels::send(&pool, general, maya.id, "Level 3 is done", &[]).await.unwrap().unwrap();
    let mut listener = listen(&pool).await;

    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Inbox(jonah.id)]));
    // Each refetch of an open channel reads it: no badge to fetch again.
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert!(heard(&mut listener).await.is_empty());
    channels::send(&pool, general, maya.id, "And level 4", &[]).await.unwrap().unwrap();
    heard(&mut listener).await;
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::Inbox(jonah.id)]));
}

#[sqlx::test]
async fn opening_a_board_and_leaving_it_are_each_said_once(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let theirs = boards::create(&pool, jonah.id, "Album").await.unwrap();
    let (none, open) = (HashSet::new(), HashSet::from([board]));
    let active = async || boards::active(&pool, board).await.unwrap().into_iter().map(|u| u.id).collect::<Vec<_>>();
    let mut listener = listen(&pool).await;

    // Two tabs: the first says she's here, the second and the refresh
    // don't say it again.
    presence::moved(&state, maya.id, &none, &open).await;
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardNav(board)]));
    presence::moved(&state, maya.id, &none, &open).await;
    presence::still(&state, maya.id, &open).await;
    assert!(heard(&mut listener).await.is_empty());
    assert_eq!(active().await, [maya.id]);

    // Closing one of them isn't leaving; closing both is, at once.
    presence::moved(&state, maya.id, &open, &none).await;
    assert!(heard(&mut listener).await.is_empty());
    assert_eq!(active().await, [maya.id]);
    presence::moved(&state, maya.id, &open, &none).await;
    assert_eq!(heard(&mut listener).await, HashSet::from([Topic::BoardNav(board)]));
    assert!(active().await.is_empty());

    // A board she's not on: nothing noted, nothing said.
    presence::moved(&state, maya.id, &none, &HashSet::from([theirs])).await;
    assert!(heard(&mut listener).await.is_empty());
    assert!(boards::active(&pool, theirs).await.unwrap().is_empty());
}
