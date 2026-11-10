//! `space_order`: the new space menu's order. A board's own spaces and work
//! count live, and a new board goes by the boards its vector is near.

use backend::{
    db::{self, boards, pages},
    embed::HalfVector,
    space_order,
};
use models::space::SpaceKind;
use sqlx::{PgPool, types::Uuid};

use crate::{space_of, user};

const MODEL: &str = backend::embed::MODEL_ID;

/// A board vector pointing mostly along `axis`, a little apart from its
/// group by `wobble`.
fn vector(axis: usize, wobble: f32) -> HalfVector {
    let mut v = vec![0.0f32; 768];
    v[axis] = 1.0;
    v[axis + 1] = wobble;
    HalfVector::from_f32_slice(&v)
}

async fn embed(pool: &PgPool, board: Uuid, axis: usize, wobble: f32) {
    db::embeddings::save_board(pool, board, MODEL, b"hash", chrono::Utc::now(), &vector(axis, wobble)).await.unwrap();
}

#[sqlx::test]
async fn a_boards_own_spaces_lead_as_soon_as_theyre_made(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Thesis").await.unwrap();
    assert_eq!(space_order::order(&pool, board).await.unwrap(), SpaceKind::ALL, "nothing to go on yet");

    space_of(&pool, board, SpaceKind::Latex).await;
    assert_eq!(space_order::order(&pool, board).await.unwrap()[0], SpaceKind::Latex);

    // Work in a space counts, by the day, on top of the space itself.
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    pages::create(&pool, board, notes, None, maya.id, "Reading list", "").await.unwrap();
    let used = db::space_order::usage(&pool, board, space_order::ACTIVE_DAYS, space_order::HALF_LIFE_DAYS).await.unwrap();
    let of = |kind| used.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n).unwrap();
    assert_eq!(of(SpaceKind::Latex), 1.0);
    assert_eq!(of(SpaceKind::Pages), 2.0, "the space, and today's page");
    assert_eq!(space_order::order(&pool, board).await.unwrap()[0], SpaceKind::Pages);
}

#[sqlx::test]
async fn a_new_board_goes_by_the_boards_like_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    // Two kinds of board, enough of each to cluster: study groups (near
    // axis 0) with decks, and teams (near axis 10) with todo boards.
    for i in 0..space_order::MIN_BOARDS {
        let (axis, kind) = if i % 2 == 0 { (0, SpaceKind::Study) } else { (10, SpaceKind::Todo) };
        let board = boards::create(&pool, maya.id, &format!("Board {i}")).await.unwrap();
        space_of(&pool, board, kind).await;
        embed(&pool, board, axis, 0.01 * i as f32).await;
    }
    let clusters = space_order::rebuild(&pool).await.unwrap();
    assert!(clusters >= 2, "{clusters}");

    // A new study group, with nothing in it yet.
    let fresh = boards::create(&pool, maya.id, "Organic chemistry study group").await.unwrap();
    embed(&pool, fresh, 0, 0.3).await;
    space_order::place(&pool, &[(fresh, vector(0, 0.3))]).await.unwrap();
    let order = space_order::order(&pool, fresh).await.unwrap();
    assert_eq!(order[0], SpaceKind::Study, "{order:?}");
    assert!(order.iter().position(|&k| k == SpaceKind::Todo) < order.iter().position(|&k| k == SpaceKind::Wiki));

    // Its own first space soon outweighs them.
    let drawings = space_of(&pool, fresh, SpaceKind::Diagram).await;
    sqlx::query!("INSERT INTO space_activity (space_id, day) SELECT $1, current_date - n FROM generate_series(0, 4) n", drawings)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(space_order::order(&pool, fresh).await.unwrap()[0], SpaceKind::Diagram);

    // Rebuilt, everyone keeps a place, and the board still leans the same way.
    space_order::rebuild(&pool).await.unwrap();
    let other_fresh = boards::create(&pool, maya.id, "Physics study group").await.unwrap();
    embed(&pool, other_fresh, 0, 0.25).await;
    space_order::place(&pool, &[(other_fresh, vector(0, 0.25))]).await.unwrap();
    assert_eq!(space_order::order(&pool, other_fresh).await.unwrap()[0], SpaceKind::Study);
}

#[sqlx::test]
async fn too_few_boards_means_everyones_average(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let busy = boards::create(&pool, maya.id, "Busy").await.unwrap();
    space_of(&pool, busy, SpaceKind::Slides).await;
    embed(&pool, busy, 0, 0.0).await;
    assert_eq!(space_order::rebuild(&pool).await.unwrap(), 0, "no clusters");
    let fresh = boards::create(&pool, maya.id, "Fresh").await.unwrap();
    assert_eq!(space_order::order(&pool, fresh).await.unwrap()[0], SpaceKind::Slides, "everyone's average stands in");
}

#[sqlx::test]
async fn old_activity_is_pruned(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Thesis").await.unwrap();
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    sqlx::query!("INSERT INTO space_activity (space_id, day) VALUES ($1, current_date - 90), ($1, current_date)", notes)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(db::space_order::prune_activity(&pool, space_order::ACTIVE_DAYS).await.unwrap(), 1);
}
