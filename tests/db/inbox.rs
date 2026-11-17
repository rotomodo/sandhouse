//! `db::inbox` and the board invites in `db::boards`: who's told what, what
//! still waits on them, and channels with unread messages.

use backend::db::{blocks, boards, channels, inbox, notify, work_items};
use models::{
    board::Membership,
    channel::ChannelKind,
    inbox::{Invited, NoticeKind},
    notify::NotifyLevel,
    work_item::{WorkItemInput, WorkItemState},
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
async fn joining_leaving_and_inviting_tell_who_they_should(pool: PgPool) {
    use backend::db::boards::Joining;
    use models::board::{JoinPolicy, Visibility};

    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();

    // Asking: the managers hear of it, until it's taken back.
    boards::set_access(&pool, board, Visibility::Public, JoinPolicy::Request).await.unwrap();
    assert_eq!(boards::join(&pool, board, jonah.id).await.unwrap(), Joining::Now(Membership::Requested));
    assert_eq!(boards::join(&pool, board, jonah.id).await.unwrap(), Joining::Now(Membership::Requested));
    assert_eq!(inbox::notices(&pool, maya.id, 10).await.unwrap().len(), 1, "asking twice tells once");
    boards::leave(&pool, board, jonah.id).await.unwrap();
    assert_eq!(boards::membership(&pool, board, jonah.id).await.unwrap(), Some(Membership::None));
    assert!(inbox::notices(&pool, maya.id, 10).await.unwrap().is_empty());

    // Anyone can join: in at once, and the owner hears of it.
    boards::set_access(&pool, board, Visibility::Public, JoinPolicy::Open).await.unwrap();
    assert_eq!(boards::join(&pool, board, jonah.id).await.unwrap(), Joining::Now(Membership::Member));
    let notices = inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert_eq!(notices.iter().map(|n| n.kind).collect::<Vec<_>>(), [NoticeKind::MemberJoined]);

    // Invite only: an invite (which tells them) is the way in.
    boards::set_access(&pool, board, Visibility::Public, JoinPolicy::Invite).await.unwrap();
    assert_eq!(boards::join(&pool, board, ines.id).await.unwrap(), Joining::InviteOnly);
    assert_eq!(boards::invite_and_tell(&pool, board, jonah.id, ines.id).await.unwrap(), None, "not a manager");
    let invited = boards::invite_and_tell(&pool, board, maya.id, ines.id).await.unwrap();
    assert_eq!(invited, Some(Invited::Sent));
    assert_eq!(inbox::notices(&pool, ines.id, 10).await.unwrap()[0].kind, NoticeKind::BoardInvite);
    assert!(boards::take_invite(&pool, board, ines.id).await.unwrap());
    assert!(!boards::take_invite(&pool, board, ines.id).await.unwrap(), "taken up already");
    assert_eq!(boards::membership(&pool, board, ines.id).await.unwrap(), Some(Membership::Member));
    assert_eq!(boards::join(&pool, uuid::Uuid::new_v4(), ines.id).await.unwrap(), Joining::NoBoard);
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
    assert_eq!(
        notices.iter().map(|n| (n.kind, n.work_item.clone())).collect::<Vec<_>>(),
        [(NoticeKind::WorkItem, Some((number, "Draw the title screen".to_owned())))]
    );
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap().is_empty(), "not the one who added it");
    assert!(inbox::notices(&pool, asker.id, 10).await.unwrap().is_empty(), "not someone who's only asked");

    // Blocked since: their notices go quiet.
    blocks::block(&pool, maya.id, jonah.id).await.unwrap();
    assert!(inbox::notices(&pool, maya.id, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn unread_channels_show_until_read_unless_turned_down(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    let general =
        channels::list(&pool, board).await.unwrap().into_iter().find(|c| c.kind == ChannelKind::Text).unwrap();

    channels::send(&pool, general.id, jonah.id, "one", &[]).await.unwrap().unwrap();
    channels::send(&pool, general.id, jonah.id, "two", &[]).await.unwrap().unwrap();
    let busy = inbox::busy_channels(&pool, maya.id).await.unwrap();
    assert_eq!(busy.iter().map(|c| (c.channel_id, c.unread)).collect::<Vec<_>>(), [(general.id, 2)]);
    assert_eq!(inbox::busy_count(&pool, maya.id).await.unwrap(), 1);
    assert!(inbox::busy_channels(&pool, jonah.id).await.unwrap().is_empty(), "their own messages don't count");
    assert_eq!(inbox::busy_count(&pool, jonah.id).await.unwrap(), 0);

    channels::mark_read(&pool, general.id, maya.id).await.unwrap();
    assert!(inbox::busy_channels(&pool, maya.id).await.unwrap().is_empty());
    assert_eq!(inbox::busy_count(&pool, maya.id).await.unwrap(), 0);

    // Only mentions, or nothing, from the board or the channel: not shown.
    channels::send(&pool, general.id, jonah.id, "three", &[]).await.unwrap().unwrap();
    notify::set_board(&pool, board, maya.id, NotifyLevel::Mentions).await.unwrap();
    assert!(inbox::busy_channels(&pool, maya.id).await.unwrap().is_empty());
    assert_eq!(inbox::busy_count(&pool, maya.id).await.unwrap(), 0);
    assert!(notify::set_channel(&pool, Some(board), general.id, maya.id, Some(NotifyLevel::All)).await.unwrap());
    assert_eq!(inbox::busy_channels(&pool, maya.id).await.unwrap().len(), 1);
    assert_eq!(inbox::busy_count(&pool, maya.id).await.unwrap(), 1);
    assert!(notify::set_channel(&pool, Some(board), general.id, maya.id, Some(NotifyLevel::Nothing)).await.unwrap());
    assert!(inbox::busy_channels(&pool, maya.id).await.unwrap().is_empty());
    assert_eq!(inbox::busy_count(&pool, maya.id).await.unwrap(), 0);
}

#[sqlx::test]
async fn mentions_reach_people_who_see_the_channel_until_they_read_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let outsider = user(&pool, "olga").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    for who in [jonah.id, priya.id] {
        boards::request(&pool, board, who).await.unwrap();
        boards::accept(&pool, board, maya.id, who).await.unwrap();
    }
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    let leads = channels::create_members_only(&pool, board, "leads", maya.id, &[jonah.id], false).await.unwrap().id;

    // Not the author, not someone off the board, not someone who can't see
    // the channel; any case.
    channels::send(&pool, general, maya.id, "@JONAH @maya @olga look", &[]).await.unwrap().unwrap();
    channels::send(&pool, leads, maya.id, "@priya @jonah plan", &[]).await.unwrap().unwrap();
    let mentioned = |who| {
        let pool = pool.clone();
        async move { inbox::mentions(&pool, who, 50).await.unwrap() }
    };
    let jonahs = mentioned(jonah.id).await;
    let bodies: Vec<_> = jonahs.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["@priya @jonah plan", "@JONAH @maya @olga look"]);
    assert!(jonahs.iter().all(|m| !m.read && m.author.id == maya.id));
    assert!(mentioned(maya.id).await.is_empty());
    assert!(mentioned(priya.id).await.is_empty());
    assert!(mentioned(outsider.id).await.is_empty());

    // Read: still there, but read. Nothing from the channel: gone.
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    let jonahs = mentioned(jonah.id).await;
    assert_eq!(jonahs.iter().map(|m| (m.channel_id, m.read)).collect::<Vec<_>>(), [(leads, false), (general, true)]);
    notify::set_channel(&pool, Some(board), leads, jonah.id, Some(NotifyLevel::Nothing)).await.unwrap();
    assert_eq!(mentioned(jonah.id).await.len(), 1);
}

#[sqlx::test]
async fn unread_mentions_count_once(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    let general = channels::list(&pool, board).await.unwrap()[0].id;
    channels::send(&pool, general, maya.id, "@jonah look", &[]).await.unwrap().unwrap();

    // Hearing everything, the channel is what counts.
    assert_eq!(inbox::counts(&pool, jonah.id).await.unwrap().inbox, 1);
    // Hearing only mentions, the mention does.
    notify::set_board(&pool, board, jonah.id, NotifyLevel::Mentions).await.unwrap();
    assert_eq!(inbox::counts(&pool, jonah.id).await.unwrap().inbox, 1);
    channels::mark_read(&pool, general, jonah.id).await.unwrap();
    assert_eq!(inbox::counts(&pool, jonah.id).await.unwrap().inbox, 0);
}
