//! `backend::actions::images`: pictures for Markdown, from both ways in:
//! the app's (`Actor::app`) and MCP's (`Actor::mcp`). See actions.rs for
//! the shared setup.

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards, spaces::Holder},
};
use models::{
    board::{Role, RoleRef},
    space::SpaceKind,
    study::{CARD_IMAGE_HOURLY_LIMIT, CARD_IMAGE_PATH},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    notes, user,
};

/// A 2×2 red PNG.
const PNG: [u8; 73] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0, 0, 0, 253, 212, 154,
    115, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 68, 12, 16, 10, 0, 31, 238, 3, 253, 139, 95, 20,
    212, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn image_id(url: &str) -> Uuid {
    url.strip_prefix(CARD_IMAGE_PATH)
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("not a picture's address: {url}"))
}

#[sqlx::test]
async fn members_who_may_edit_add_pictures_from_the_app_and_mcp(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let space = notes(&pool, board).await;
    let page =
        crate::new_page(&Actor::app(&state, &signed_in(maya.clone())), board, space, None, "Art", "").await.unwrap();

    let url = actions::images::upload(
        &Actor::app(&state, &signed_in(priya.clone())),
        board,
        Holder::Page(page),
        PNG.to_vec(),
    )
    .await
    .unwrap();
    // Redrawn, and shown to the board's members.
    let (content_type, key) = db::study::card_image(&pool, image_id(&url), Some(maya.id)).await.unwrap().unwrap();
    // Without transparency it comes back a JPEG, kept under the board.
    assert_eq!(content_type, "image/jpeg");
    assert!(key.starts_with(&format!("boards/{board}/pictures/")), "{key}");
    let data = state.files.get(&key).await.unwrap().unwrap();
    assert_ne!(data, PNG.to_vec(), "what's kept is redrawn, not what was sent");

    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(priya.id, true);
    let url =
        actions::images::upload(&Actor::mcp(&state, &token), board, Holder::Page(page), PNG.to_vec()).await.unwrap();
    assert!(db::study::card_image(&pool, image_id(&url), Some(maya.id)).await.unwrap().is_some());
}

#[sqlx::test]
async fn viewers_may_not_add_pictures(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let space = notes(&pool, board).await;
    let page =
        crate::new_page(&Actor::app(&state, &signed_in(maya.clone())), board, space, None, "Art", "").await.unwrap();

    let result =
        actions::images::upload(&Actor::app(&state, &signed_in(vic.clone())), board, Holder::Page(page), PNG.to_vec())
            .await;
    forbidden(result);
    assert_eq!(db::study::card_images_last_hour(&pool, vic.id).await.unwrap(), 0, "nothing kept");
}

#[sqlx::test]
async fn not_in_someone_elses_private_space(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let priya_app = Actor::app(&state, &signed_in(priya.clone()));
    let hers = actions::spaces::create(&priya_app, board, SpaceKind::Pages, "Diary", None, true).await.unwrap();
    let page = crate::new_page(&priya_app, board, hers.id, None, "Monday", "").await.unwrap();

    let result =
        actions::images::upload(&Actor::app(&state, &signed_in(maya)), board, Holder::Page(page), PNG.to_vec()).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
    // Their own, whatever their role.
    assert!(actions::images::upload(&priya_app, board, Holder::Page(page), PNG.to_vec()).await.is_ok());
}

#[sqlx::test]
async fn only_pictures_and_only_so_many_an_hour(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = notes(&pool, board).await;
    let actor = Actor::app(&state, &signed_in(maya.clone()));
    let page = crate::new_page(&actor, board, space, None, "Art", "").await.unwrap();
    let thing = Holder::Page(page);

    for junk in [Vec::new(), b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(), b"hello".to_vec()] {
        let result = actions::images::upload(&actor, board, thing, junk).await;
        assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    }
    for _ in 0..CARD_IMAGE_HOURLY_LIMIT {
        actions::images::upload(&actor, board, thing, PNG.to_vec()).await.unwrap();
    }
    let result = actions::images::upload(&actor, board, thing, PNG.to_vec()).await;
    assert!(matches!(result, Err(ActionError::TooMany(_))), "{result:?}");
}
