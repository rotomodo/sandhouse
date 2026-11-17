//! `db::guests`: boards started without signing in, and handing them over
//! on sign-in.

use backend::{auth::session, db};
use models::board::{Membership, Visibility};
use sqlx::PgPool;

use crate::{notes, user, without_username};

#[sqlx::test]
async fn guests_have_no_email_or_profile_and_any_number_can_exist(pool: PgPool) {
    let one = db::guests::create(&pool).await.unwrap();
    let two = db::guests::create(&pool).await.unwrap();
    assert!(one.is_guest && two.is_guest);
    assert_eq!(one.email, "");
    assert_eq!(one.display_name(), "Guest");

    assert!(db::users::find_profile(&pool, &one.id.to_string()).await.unwrap().is_none());
    // Accounts' emails are still unique, guests or not.
    without_username(&pool, "maya@test.invalid").await;
    let again = db::passwords::create_user(&pool, "MAYA@test.invalid", "hash").await.unwrap();
    assert!(again.is_none());
}

#[sqlx::test]
async fn a_guests_boards_start_private_and_by_invite(pool: PgPool) {
    let guest = db::guests::create(&pool).await.unwrap();
    let board = db::guests::create_board(&pool, guest.id, "Level ideas").await.unwrap();

    let seen = db::boards::find(&pool, Some(guest.id), board).await.unwrap().unwrap();
    assert_eq!(seen.visibility, Visibility::Private);
    assert_eq!(seen.membership, Membership::Owner);
    assert_eq!(db::boards::owned_count(&pool, guest.id).await.unwrap(), 1);
}

#[sqlx::test]
async fn a_new_guest_its_session_and_board_are_made_together_or_not_at_all(pool: PgPool) {
    let (_, token_hash) = session::new_token();
    let mut tx = pool.begin().await.unwrap();
    let guest = db::guests::create(&mut *tx).await.unwrap();
    db::sessions::create(&mut *tx, &token_hash, guest.id, db::guests::SESSION_DAYS).await.unwrap();
    let board = db::guests::create_board(&mut *tx, guest.id, "Level ideas").await.unwrap();
    drop(tx);
    assert!(db::users::find_by_id(&pool, guest.id).await.unwrap().is_none());
    assert!(db::sessions::find_user(&pool, &token_hash).await.unwrap().is_none());
    assert!(db::boards::owner(&pool, board).await.unwrap().is_none());

    let mut tx = pool.begin().await.unwrap();
    let guest = db::guests::create(&mut *tx).await.unwrap();
    db::sessions::create(&mut *tx, &token_hash, guest.id, db::guests::SESSION_DAYS).await.unwrap();
    let board = db::guests::create_board(&mut *tx, guest.id, "Level ideas").await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(db::sessions::find_user(&pool, &token_hash).await.unwrap().map(|user| user.id), Some(guest.id));
    let seen = db::boards::find(&pool, Some(guest.id), board).await.unwrap().unwrap();
    assert_eq!((seen.visibility, seen.membership), (Visibility::Private, Membership::Owner));
}

#[sqlx::test]
async fn signing_in_moves_the_guests_boards_to_the_account(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let guest = db::guests::create(&pool).await.unwrap();
    let board = db::guests::create_board(&pool, guest.id, "Level ideas").await.unwrap();
    let space = notes(&pool, board).await;
    let page = db::pages::create(&pool, board, space, None, guest.id, "Ice world", "").await.unwrap().unwrap();
    let (_, token_hash) = session::new_token();
    db::sessions::create(&pool, &token_hash, guest.id, db::guests::SESSION_DAYS).await.unwrap();

    db::guests::merge(&pool, guest.id, maya.id).await.unwrap();

    let mine = db::boards::mine(&pool, maya.id).await.unwrap();
    assert!(mine.boards.iter().any(|b| b.id == board && b.membership == Membership::Owner));
    assert_eq!(db::boards::owner(&pool, board).await.unwrap(), Some(maya.id));
    let page = db::pages::find(&pool, board, page).await.unwrap().unwrap();
    assert_eq!(page.created_by.map(|by| by.id), Some(maya.id));

    // The guest is gone, and its session didn't become Maya's.
    assert!(db::users::find_by_id(&pool, guest.id).await.unwrap().is_none());
    assert!(db::sessions::find_user(&pool, &token_hash).await.unwrap().is_none());
}

#[sqlx::test]
async fn only_guests_can_be_merged(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let theo = user(&pool, "theo").await;
    assert!(db::guests::merge(&pool, theo.id, maya.id).await.is_err());
    assert!(db::users::find_by_id(&pool, theo.id).await.unwrap().is_some());
}

#[sqlx::test]
async fn the_sweep_deletes_guests_whose_sessions_ran_out(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let gone = db::guests::create(&pool).await.unwrap();
    let kept = db::guests::create(&pool).await.unwrap();
    let fresh = db::guests::create(&pool).await.unwrap();
    let board = db::guests::create_board(&pool, gone.id, "Forgotten").await.unwrap();
    let (_, token_hash) = session::new_token();
    db::sessions::create(&pool, &token_hash, kept.id, db::guests::SESSION_DAYS).await.unwrap();
    // A day old, but for `fresh`, which may be about to get its session.
    sqlx::query!("UPDATE users SET created_at = now() - interval '2 days' WHERE id = ANY($1)", &[gone.id, kept.id, maya.id])
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(db::guests::sweep(&pool).await.unwrap(), 1);
    assert!(db::users::find_by_id(&pool, gone.id).await.unwrap().is_none());
    assert!(db::boards::owner(&pool, board).await.unwrap().is_none());
    for id in [kept.id, fresh.id, maya.id] {
        assert!(db::users::find_by_id(&pool, id).await.unwrap().is_some());
    }
}
