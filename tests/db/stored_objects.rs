//! Uploaded files' bytes as objects (`backend::files`, `db::stored_objects`):
//! kept in Postgres without R2, the `stored_object_gone` trigger clearing
//! out an object once nothing has its key, and moving objects to R2.

use axum::{
    body::to_bytes,
    http::{StatusCode, header},
};
use backend::{
    db::{self, account::Avatar, latex::Stored, stored_objects},
    files::{Access, FileStore, Serve, keys},
};
use models::{latex::BuildResult, space::SpaceKind};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    space_of, user,
};

async fn gone(pool: &PgPool) -> Vec<String> {
    let mut keys = stored_objects::gone(pool, 100).await.unwrap();
    keys.sort();
    keys
}

/// Deletes what's queued to go and nothing uses, as the background job
/// does.
async fn clear(pool: &PgPool) {
    FileStore::database(pool.clone()).clear_gone(std::time::Duration::ZERO).await.unwrap();
}

async fn kept(pool: &PgPool, key: &str) -> bool {
    stored_objects::get(pool, key).await.unwrap().is_some()
}

#[sqlx::test]
async fn without_r2_objects_are_kept_and_served_from_postgres(pool: PgPool) {
    let files = FileStore::database(pool.clone());
    files.put("users/x/avatar/1", "image/png", vec![1, 2, 3]).await.unwrap();
    assert_eq!(files.get("users/x/avatar/1").await.unwrap(), Some(vec![1, 2, 3]));
    assert_eq!(files.get("users/x/avatar/2").await.unwrap(), None);

    let how = Serve { content_type: "image/png", disposition: None, access: Access::Public, same_object: true };
    let response = files.serve("users/x/avatar/1", &how).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
    assert_eq!(to_bytes(response.into_body(), 1024).await.unwrap().as_ref(), [1, 2, 3]);

    // Not here and no R2 to look in.
    assert!(files.serve("users/x/avatar/2", &how).await.is_err());

    files.discard("users/x/avatar/1").await;
    assert!(!kept(&pool, "users/x/avatar/1").await);
}

#[sqlx::test]
async fn a_new_avatar_takes_the_old_ones_object_with_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let first = Avatar { content_type: "image/jpeg".into(), object_key: keys::avatar(maya.id) };
    stored_objects::put(&pool, &first.object_key, "image/jpeg", b"one").await.unwrap();
    db::account::save_avatar(&pool, maya.id, &first).await.unwrap();

    let second = Avatar { content_type: "image/jpeg".into(), object_key: keys::avatar(maya.id) };
    stored_objects::put(&pool, &second.object_key, "image/jpeg", b"two").await.unwrap();
    db::account::save_avatar(&pool, maya.id, &second).await.unwrap();
    assert_eq!(gone(&pool).await, std::slice::from_ref(&first.object_key), "the old one's queued to go");
    clear(&pool).await;
    assert!(!kept(&pool, &first.object_key).await, "the old one's bytes went");
    assert!(kept(&pool, &second.object_key).await);
    assert_eq!(db::account::avatar(&pool, maya.id).await.unwrap().unwrap().object_key, second.object_key);

    db::account::remove_avatar(&pool, maya.id).await.unwrap();
    clear(&pool).await;
    assert!(!kept(&pool, &second.object_key).await);
    assert!(gone(&pool).await.is_empty());
}

#[sqlx::test]
async fn a_board_deleted_takes_its_objects_with_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let (here, there) = (Uuid::new_v4(), Uuid::new_v4());
    let (here_key, there_key) = (keys::picture(board, here), keys::picture(board, there));
    stored_objects::put(&pool, &here_key, "image/png", b"here").await.unwrap();
    db::study::save_card_image(&pool, here, board, maya.id, "image/png", &here_key).await.unwrap();
    // As if R2 had it: no bytes here.
    db::study::save_card_image(&pool, there, board, maya.id, "image/png", &there_key).await.unwrap();

    sqlx::query("DELETE FROM boards WHERE id = $1").bind(board).execute(&pool).await.unwrap();
    let mut both = vec![here_key.clone(), there_key.clone()];
    both.sort();
    assert_eq!(gone(&pool).await, both, "both queued, wherever they are");
    clear(&pool).await;
    assert!(!kept(&pool, &here_key).await);
    assert!(gone(&pool).await.is_empty());
}

#[sqlx::test]
async fn latex_files_and_pdfs_get_a_new_object_each_write(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = backend::actions::Actor::app(&state, &signed_in(maya.clone()));
    let doc = backend::actions::latex::create(&owner, board, space, "Paper").await.unwrap();
    let key_of = |path: &'static str| {
        let pool = pool.clone();
        async move {
            match db::latex::read(&pool, board, doc.id, path).await.unwrap().unwrap().1 {
                Stored::Object { key, .. } => Some(key),
                Stored::Text(_) => None,
            }
        }
    };

    backend::actions::latex::write_file(&owner, board, doc.id, "fig.png", vec![1, 2, 3]).await.unwrap();
    let first = key_of("fig.png").await.unwrap();
    assert!(kept(&pool, &first).await);
    backend::actions::latex::write_file(&owner, board, doc.id, "fig.png", vec![4, 5]).await.unwrap();
    let second = key_of("fig.png").await.unwrap();
    assert_ne!(first, second);
    clear(&pool).await;
    assert!(!kept(&pool, &first).await, "the old bytes went");
    let files = db::latex::files(&pool, board, doc.id).await.unwrap();
    assert_eq!(files.iter().find(|file| file.path == "fig.png").unwrap().size, 2);
    // Deleted: the object goes too.
    backend::actions::latex::delete_file(&owner, board, doc.id, "fig.png").await.unwrap();
    clear(&pool).await;
    assert!(!kept(&pool, &second).await);
    // Text written over an upload (a .tex that wasn't UTF-8): so does its.
    backend::actions::latex::write_file(&owner, board, doc.id, "notes.tex", vec![0xff]).await.unwrap();
    let third = key_of("notes.tex").await.unwrap();
    db::latex::write(&pool, board, doc.id, "notes.tex", &Stored::Text("now text".into()), maya.id).await.unwrap();
    assert_eq!(key_of("notes.tex").await, None);
    clear(&pool).await;
    assert!(!kept(&pool, &third).await);

    // A compile's PDF, replaced by the next compile's.
    let result = BuildResult {
        status: models::latex::CompileStatus::Success,
        diagnostics: vec![],
        log: String::new(),
        output: String::new(),
        took_ms: 1,
    };
    let pdf = keys::latex_pdf(board, doc.id);
    stored_objects::put(&pool, &pdf, "application/pdf", b"%PDF").await.unwrap();
    db::latex::save_build(&pool, doc.id, Some(&pdf), &result, maya.id).await.unwrap();
    assert_eq!(backend::actions::latex::pdf(&owner, board, doc.id).await.unwrap(), b"%PDF");
    db::latex::save_build(&pool, doc.id, None, &result, maya.id).await.unwrap();
    clear(&pool).await;
    assert!(!kept(&pool, &pdf).await);
}

#[sqlx::test]
async fn moving_to_r2_takes_one_object_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (a_key, b_key) = (keys::picture(board, a), keys::picture(board, b));
    for (id, key) in [(a, &a_key), (b, &b_key)] {
        stored_objects::put(&pool, key, "image/png", b"x").await.unwrap();
        db::study::save_card_image(&pool, id, board, maya.id, "image/png", key).await.unwrap();
    }
    assert!(stored_objects::any(&pool).await.unwrap());

    // Skipping one that failed, then moving the other.
    let mut tx = pool.begin().await.unwrap();
    let first = stored_objects::next_to_move(&mut tx, &[]).await.unwrap().unwrap();
    let skip = vec![first.key.clone()];
    drop(tx);
    let mut tx = pool.begin().await.unwrap();
    let next = stored_objects::next_to_move(&mut tx, &skip).await.unwrap().unwrap();
    assert_ne!(next.key, first.key);
    stored_objects::moved(&mut tx, &next.key).await.unwrap();
    tx.commit().await.unwrap();
    assert!(!kept(&pool, &next.key).await);

    // Its row deleted once it's in R2: queued to be deleted there.
    let moved_id = if next.key == a_key { a } else { b };
    sqlx::query("DELETE FROM card_images WHERE id = $1").bind(moved_id).execute(&pool).await.unwrap();
    assert_eq!(gone(&pool).await, std::slice::from_ref(&next.key));
    // The other is still waiting.
    assert!(stored_objects::any(&pool).await.unwrap());
}
