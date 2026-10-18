//! `db::inbox` and the board invites in `db::boards`: who's told what, what
//! still waits on them, and busy channels.

use ant::{
    models::{
        board::Membership,
        channel::ChannelKind,
        inbox::{BUSY_CHANNEL, Invited, NoticeKind},
        work_item::{WorkItemInput, WorkItemState},
    },
    server::db::{blocks, boards, channels, inbox, work_items},
};
use sqlx::PgPool;

use crate::{todo, user};

#[sqlx::test]
async fn owners_hear_of_requests_until_theyre_answered_or_taken_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();

    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(!boards::request(&pool, board, jonah.id).await.unwrap(), "asking twice isn't new");
    inbox::notify_owner(&pool, board, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    // The owner doing something on their own board tells nobody.
    inbox::notify_owner(&pool, board, NoticeKind::JoinRequest, maya.id).await.unwrap();

    let notices = inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert_eq!(notices.len(), 1);
    let notice = &notices[0];
    assert_eq!((notice.kind, notice.board_name.as_str()), (NoticeKind::JoinRequest, "Co-op puzzle game"));
    assert_eq!(notice.actor.as_ref().unwrap().id, jonah.id);
    assert!(notice.pending && !notice.read);
    assert_eq!(inbox::unread(&pool, maya.id).await.unwrap(), 1);

    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());
    assert!(!inbox::notices(&pool, maya.id, 10).await.unwrap()[0].pending, "answered");

    inbox::mark_read(&pool, maya.id).await.unwrap();
    assert!(inbox::notices(&pool, maya.id, 10).await.unwrap()[0].read);
    assert_eq!(inbox::unread(&pool, maya.id).await.unwrap(), 0);

    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    boards::request(&pool, zine, jonah.id).await.unwrap();
    inbox::notify_owner(&pool, zine, NoticeKind::JoinRequest, jonah.id).await.unwrap();
    boards::withdraw(&pool, zine, jonah.id).await.unwrap();
    inbox::forget_request(&pool, zine, jonah.id).await.unwrap();
    assert_eq!(inbox::notices(&pool, maya.id, 10).await.unwrap().len(), 1, "only the first board's");
}

#[sqlx::test]
async fn invites_wait_until_taken_up_and_answer_requests(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();

    // Only the owner can invite.
    assert_eq!(boards::invite(&pool, board, jonah.id, ines.id).await.unwrap(), None);

    assert_eq!(boards::invite(&pool, board, maya.id, jonah.id).await.unwrap(), Some(Invited::Sent));
    assert_eq!(boards::invite(&pool, board, maya.id, jonah.id).await.unwrap(), Some(Invited::AlreadyInvited));
    inbox::notify(&pool, &[jonah.id], NoticeKind::BoardInvite, board, maya.id, None).await.unwrap();
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap()[0].pending);

    assert_eq!(boards::accept_invite(&pool, board, jonah.id).await.unwrap(), Some(Some(maya.id)));
    assert_eq!(boards::membership(&pool, board, jonah.id).await.unwrap(), Some(Membership::Member));
    assert!(!inbox::notices(&pool, jonah.id, 10).await.unwrap()[0].pending, "taken up");
    assert_eq!(boards::accept_invite(&pool, board, jonah.id).await.unwrap(), None);
    assert_eq!(boards::invite(&pool, board, maya.id, jonah.id).await.unwrap(), Some(Invited::AlreadyMember));

    // Asked already: inviting lets them in.
    boards::request(&pool, board, ines.id).await.unwrap();
    assert_eq!(boards::invite(&pool, board, maya.id, ines.id).await.unwrap(), Some(Invited::Joined));
    assert_eq!(boards::membership(&pool, board, ines.id).await.unwrap(), Some(Membership::Member));

    // Turned down before, an invite still lets them in.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    boards::request(&pool, zine, jonah.id).await.unwrap();
    assert!(boards::decline(&pool, zine, maya.id, jonah.id).await.unwrap());
    assert_eq!(boards::invite(&pool, zine, maya.id, jonah.id).await.unwrap(), Some(Invited::Sent));
    assert!(boards::accept_invite(&pool, zine, jonah.id).await.unwrap().is_some());
    assert_eq!(boards::membership(&pool, zine, jonah.id).await.unwrap(), Some(Membership::Member));

    let rides = boards::create(&pool, maya.id, "Night rides").await.unwrap();
    boards::invite(&pool, rides, maya.id, ines.id).await.unwrap();
    assert!(boards::decline_invite(&pool, rides, ines.id).await.unwrap());
    assert!(!boards::decline_invite(&pool, rides, ines.id).await.unwrap());
    assert_eq!(boards::accept_invite(&pool, rides, ines.id).await.unwrap(), None);
}

#[sqlx::test]
async fn new_work_items_tell_the_other_members(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let asker = user(&pool, "asker").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    boards::request(&pool, board, asker.id).await.unwrap();

    let input = WorkItemInput::new("Draw the title screen".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, todo(&pool, board).await, jonah.id, &input).await.unwrap().unwrap();
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    inbox::notify_members(&pool, board, NoticeKind::WorkItem, jonah.id, Some(item.id)).await.unwrap();

    let notices = inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert_eq!(notices.iter().map(|n| (n.kind, n.work_item.clone())).collect::<Vec<_>>(), [(
        NoticeKind::WorkItem,
        Some((number, "Draw the title screen".to_owned()))
    )]);
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap().is_empty(), "not the one who added it");
    assert!(inbox::notices(&pool, asker.id, 10).await.unwrap().is_empty(), "not someone who's only asked");

    // Blocked since: their notices go quiet.
    blocks::block(&pool, maya.id, jonah.id).await.unwrap();
    assert!(inbox::notices(&pool, maya.id, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn channels_are_busy_past_the_threshold_until_read(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    let general = channels::list(&pool, board).await.unwrap().into_iter().find(|c| c.kind == ChannelKind::Text).unwrap();

    for i in 0..BUSY_CHANNEL {
        channels::send(&pool, general.id, jonah.id, &format!("message {i}")).await.unwrap();
    }
    assert!(inbox::busy_channels(&pool, maya.id).await.unwrap().is_empty(), "not past it yet");
    channels::send(&pool, general.id, jonah.id, "one more").await.unwrap();
    let busy = inbox::busy_channels(&pool, maya.id).await.unwrap();
    assert_eq!(busy.iter().map(|c| (c.channel_id, c.unread)).collect::<Vec<_>>(), [(general.id, BUSY_CHANNEL + 1)]);
    assert!(inbox::busy_channels(&pool, jonah.id).await.unwrap().is_empty(), "their own messages don't count");

    channels::mark_read(&pool, general.id, maya.id).await.unwrap();
    assert!(inbox::busy_channels(&pool, maya.id).await.unwrap().is_empty());
}
