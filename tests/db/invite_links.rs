//! `db::boards::invite_links`: links to copy or email, what they show, and
//! who they let in.

use backend::db::{
    blocks,
    boards::{self, invite_links::Redeemed},
    inbox,
};
use models::{
    board::{JoinPolicy, Membership, Role, RoleRef, Visibility},
    inbox::NoticeKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// A private board of `owner`'s, which only an invite gets anyone onto.
async fn private_board(pool: &PgPool, owner: Uuid) -> Uuid {
    let board = boards::create(pool, owner, "Co-op puzzle game").await.unwrap();
    assert!(boards::set_access(pool, board, Visibility::Private, JoinPolicy::Invite).await.unwrap());
    board
}

#[sqlx::test]
async fn a_copied_link_lets_anyone_onto_a_private_board_until_it_expires(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let jonah = user(&pool, "jonah").await;
    let board = private_board(&pool, maya.id).await;
    let made = boards::invite_links::create(&pool, board, maya.id, b"link", None).await.unwrap();
    assert_eq!(made.board_name, "Co-op puzzle game");
    let days = (made.expires_at - chrono::Utc::now()).num_hours() as f64 / 24.0;
    assert!((6.9..=7.0).contains(&days), "a week: {days}");

    let seen = boards::invite_links::preview(&pool, b"link", Some(sam.id)).await.unwrap().expect("live");
    assert_eq!((seen.board, seen.name.as_str(), seen.member_count), (board, "Co-op puzzle game", 1));
    assert_eq!(seen.invited_by.map(|by| by.id), Some(maya.id));
    assert_eq!(seen.membership, Membership::None);
    assert!(boards::invite_links::preview(&pool, b"nope", None).await.unwrap().is_none());

    assert_eq!(boards::invite_links::redeem(&pool, b"link", sam.id).await.unwrap(), Redeemed::Joined(board));
    assert_eq!(boards::membership(&pool, board, sam.id).await.unwrap(), Some(Membership::Member));
    assert_eq!(boards::role(&pool, board, sam.id).await.unwrap(), Some(Role::Collaborator), "the default role");
    let told = inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert_eq!(told.iter().map(|n| n.kind).collect::<Vec<_>>(), [NoticeKind::MemberJoined]);

    // Anyone else with it, too.
    assert_eq!(boards::invite_links::redeem(&pool, b"link", jonah.id).await.unwrap(), Redeemed::Joined(board));

    sqlx::query("UPDATE board_invite_links SET expires_at = now() - interval '1 minute'").execute(&pool).await.unwrap();
    let late = user(&pool, "late").await;
    assert!(boards::invite_links::preview(&pool, b"link", None).await.unwrap().is_none());
    assert_eq!(boards::invite_links::redeem(&pool, b"link", late.id).await.unwrap(), Redeemed::Dead);
    assert_eq!(boards::membership(&pool, board, late.id).await.unwrap(), Some(Membership::None));
    assert_eq!(boards::invite_links::prune(&pool).await.unwrap(), 1);
}

#[sqlx::test]
async fn an_emailed_link_works_once_but_not_for_someone_already_on(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let jonah = user(&pool, "jonah").await;
    let board = private_board(&pool, maya.id).await;
    boards::invite_links::create(&pool, board, maya.id, b"mail", Some("sam@test.invalid")).await.unwrap();

    // The maker opening it changes nothing, and doesn't use it up.
    assert_eq!(boards::invite_links::redeem(&pool, b"mail", maya.id).await.unwrap(), Redeemed::Joined(board));
    assert_eq!(boards::invite_links::redeem(&pool, b"mail", sam.id).await.unwrap(), Redeemed::Joined(board));
    assert_eq!(boards::invite_links::redeem(&pool, b"mail", jonah.id).await.unwrap(), Redeemed::Dead);
    assert!(boards::invite_links::preview(&pool, b"mail", Some(sam.id)).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_link_dies_with_its_makers_right_to_invite(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let ada = user(&pool, "ada").await;
    let sam = user(&pool, "sam").await;
    let board = private_board(&pool, maya.id).await;
    boards::invite_links::create(&pool, board, maya.id, b"ada-in", None).await.unwrap();
    assert_eq!(boards::invite_links::redeem(&pool, b"ada-in", ada.id).await.unwrap(), Redeemed::Joined(board));
    assert!(boards::set_role(&pool, board, ada.id, RoleRef::Builtin(Role::Admin)).await.unwrap());
    boards::invite_links::create(&pool, board, ada.id, b"from-ada", None).await.unwrap();

    assert!(boards::set_role(&pool, board, ada.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    assert!(boards::invite_links::preview(&pool, b"from-ada", None).await.unwrap().is_none());
    assert_eq!(boards::invite_links::redeem(&pool, b"from-ada", sam.id).await.unwrap(), Redeemed::Dead);
}

#[sqlx::test]
async fn a_link_takes_up_a_request_and_lets_in_someone_turned_down(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(boards::request(&pool, board, sam.id).await.unwrap());
    assert!(boards::decline(&pool, board, maya.id, sam.id).await.unwrap());
    boards::invite_links::create(&pool, board, maya.id, b"link", None).await.unwrap();

    assert_eq!(boards::invite_links::redeem(&pool, b"link", sam.id).await.unwrap(), Redeemed::Joined(board));
    assert_eq!(boards::membership(&pool, board, sam.id).await.unwrap(), Some(Membership::Member));
    assert!(boards::find(&pool, Some(maya.id), board).await.unwrap().unwrap().requests.is_empty());
}

#[sqlx::test]
async fn blocked_people_cant_use_a_link(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let board = private_board(&pool, maya.id).await;
    boards::invite_links::create(&pool, board, maya.id, b"link", None).await.unwrap();
    blocks::block(&pool, maya.id, sam.id).await.unwrap();

    assert_eq!(boards::invite_links::redeem(&pool, b"link", sam.id).await.unwrap(), Redeemed::Blocked);
    assert_eq!(boards::membership(&pool, board, sam.id).await.unwrap(), Some(Membership::None));
}
