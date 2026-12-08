//! `backend::actions` for pages (see actions.rs for the shared setup), from both
//! ways in: the app's (`Actor::app`) and MCP's (`Actor::mcp`).

use backend::{
    actions::{self, ActionError, Actor},
    auth::session::CurrentUser,
    db::{self, api_tokens::Bearer, boards},
};
use models::{
    board::{Role, RoleRef},
    collab::Bytes,
    space::SpaceKind,
    sync::{DocPlace, PushDoc, Pushed},
    user::User,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    notes, user,
};

/// A read-write token of `user`'s, verified, for all their boards.
fn token(user: Uuid) -> Bearer {
    bearer(user, true)
}

/// A board by maya, with priya a collaborator and vic a viewer, MCP on.
async fn board(pool: &PgPool) -> (Uuid, User, User, User) {
    let maya = user(pool, "maya").await;
    let priya = user(pool, "priya").await;
    let vic = user(pool, "vic").await;
    let board = board_with(pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    db::boards::set_mcp_enabled(pool, board, true).await.unwrap();
    (board, maya, priya, vic)
}

async fn page(pool: &PgPool, board: Uuid, by: &User, parent: Option<Uuid>, title: &str) -> Uuid {
    let state = state(pool);
    let space = notes(pool, board).await;
    crate::new_page(&Actor::app(&state, &signed_in(by.clone())), board, space, parent, title, "Some text.")
        .await
        .unwrap()
}

#[sqlx::test]
async fn pages_are_copied_by_collaborators_in_the_app_and_through_mcp(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let top = page(&pool, board, &maya, None, "Levels").await;
    page(&pool, board, &maya, Some(top), "Ice world").await;

    let copy =
        actions::space_docs::duplicate(&Actor::app(&state, &signed_in(priya.clone())), board, top, None).await.unwrap();
    assert_ne!(copy, top);
    let pages = crate::page_list(&pool, board, priya.id).await.unwrap();
    assert_eq!(pages.iter().filter(|p| p.parent_id == Some(copy)).count(), 1, "the page under it comes along");

    let bearer = token(priya.id);
    let again = actions::space_docs::duplicate(&Actor::mcp(&state, &bearer), board, top, None).await.unwrap();
    assert!(db::pages::find(&pool, board, again).await.unwrap().is_some());

    forbidden(actions::space_docs::duplicate(&Actor::app(&state, &signed_in(vic.clone())), board, top, None).await);
    forbidden(actions::space_docs::duplicate(&Actor::mcp(&state, &token(vic.id)), board, top, None).await);

    // The app wants a confirmed email to add a copy.
    let unconfirmed = CurrentUser(priya);
    forbidden(actions::space_docs::duplicate(&Actor::app(&state, &unconfirmed), board, top, None).await);
}

#[sqlx::test]
async fn pages_move_within_their_space_but_not_under_themselves(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let levels = page(&pool, board, &maya, None, "Levels").await;
    let ice = page(&pool, board, &maya, None, "Ice world").await;

    let bearer = token(priya.id);
    let mcp = Actor::mcp(&state, &bearer);
    actions::space_docs::place(&mcp, board, ice, None, Some(levels), None).await.unwrap();
    assert_eq!(db::pages::find(&pool, board, ice).await.unwrap().unwrap().parent_id, Some(levels));

    // Not under a page inside it.
    let result = actions::space_docs::place(&mcp, board, levels, None, Some(ice), None).await;
    assert!(matches!(result, Err(ActionError::BadRequest(ref message)) if message.contains("parent_id")), "{result:?}");
    let app = Actor::app(&state, &signed_in(priya.clone()));
    let result = actions::space_docs::place(&app, board, levels, None, Some(ice), None).await;
    assert!(matches!(result, Err(ActionError::BadRequest(ref message)) if message.contains("inside it")), "{result:?}");

    // Back to the top.
    actions::space_docs::place(&app, board, ice, None, None, Some(levels)).await.unwrap();
    assert_eq!(db::pages::find(&pool, board, ice).await.unwrap().unwrap().parent_id, None);

    forbidden(
        actions::space_docs::place(&Actor::app(&state, &signed_in(vic)), board, ice, None, Some(levels), None).await,
    );
}

#[sqlx::test]
async fn pages_move_into_another_space_with_the_pages_under_them(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let app = Actor::app(&state, &signed_in(priya.clone()));
    let notes = crate::notes(&pool, board).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let wiki = actions::spaces::create(&owner, board, SpaceKind::Wiki, "Guide", None, false).await.unwrap();
    let home = wiki.home_page.expect("a home page");
    let rules = crate::new_page(&app, board, wiki.id, Some(home), "Rules", "").await.unwrap();
    let levels = page(&pool, board, &maya, None, "Levels").await;
    let space_and_parent = async |id| {
        let page = db::pages::find(&pool, board, id).await.unwrap().unwrap();
        (page.space_id, page.parent_id)
    };

    // The wiki's home page, under a page of the pages space: the page under
    // it comes along, and the wiki opens at its first page instead.
    actions::space_docs::place(&app, board, home, Some(notes), Some(levels), None).await.unwrap();
    assert_eq!(space_and_parent(home).await, (notes, Some(levels)));
    assert_eq!(space_and_parent(rules).await, (notes, Some(home)));
    assert_eq!(db::spaces::find(&pool, board, wiki.id).await.unwrap().unwrap().0.home_page, None);

    // Back to the wiki's top level, through MCP.
    let bearer = token(priya.id);
    actions::space_docs::place(&Actor::mcp(&state, &bearer), board, home, Some(wiki.id), None, None).await.unwrap();
    assert_eq!(space_and_parent(home).await, (wiki.id, None));
    assert_eq!(space_and_parent(rules).await, (wiki.id, Some(home)));

    // Not under a page of another space than the one it's going to, nor
    // into a space that doesn't hold pages.
    let result = actions::space_docs::place(&app, board, rules, Some(wiki.id), Some(levels), None).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    let todo = crate::todo(&pool, board).await;
    let result = actions::space_docs::place(&app, board, home, Some(todo), None, None).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    assert_eq!(space_and_parent(home).await, (wiki.id, None), "a move turned down changes nothing");

    // Editing in both spaces: not for viewers, nor into someone else's
    // private space.
    forbidden(
        actions::space_docs::place(&Actor::app(&state, &signed_in(vic)), board, home, Some(notes), None, None).await,
    );
    let own = db::spaces::create(&pool, board, SpaceKind::Pages, "Mine", None, maya.id, true).await.unwrap().id;
    let result = actions::space_docs::place(&app, board, home, Some(own), None, None).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");

    // As the app pushes it.
    let to = DocPlace { space: Some(notes), parent: None, before: None };
    let push = PushDoc { id: rules, new: None, edit: Bytes::default(), place: Some(to), trash: None };
    let pushed = actions::sync::push(&app, board, &[push]).await.unwrap();
    assert!(matches!(pushed[..], [Pushed::Kept { .. }]), "{pushed:?}");
    assert_eq!(space_and_parent(rules).await, (notes, None));
}

#[sqlx::test]
async fn editors_restore_pages_from_the_trash(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, _) = board(&pool).await;
    let levels = page(&pool, board, &maya, None, "Levels").await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));

    // Not in the trash yet.
    let result = actions::space_docs::restore(&owner, board, levels).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");

    actions::space_docs::trash(&owner, board, levels).await.unwrap();
    // Collaborators can't take things out of the trash, as in the app.
    forbidden(actions::space_docs::restore(&Actor::app(&state, &signed_in(priya.clone())), board, levels).await);
    forbidden(actions::space_docs::restore(&Actor::mcp(&state, &token(priya.id)), board, levels).await);

    let bearer = token(maya.id);
    actions::space_docs::restore(&Actor::mcp(&state, &bearer), board, levels).await.unwrap();
    assert!(db::pages::find(&pool, board, levels).await.unwrap().unwrap().trashed_at.is_none());
}

#[sqlx::test]
async fn an_old_revision_comes_back_as_a_new_one(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let levels = page(&pool, board, &maya, None, "Levels").await;
    let first = db::space_docs::versions(&pool, board, levels).await.unwrap().unwrap()[0].id;
    // A later save by someone else, which makes a revision of its own.
    let app = Actor::app(&state, &signed_in(priya.clone()));
    crate::edit_page(&pool, board, levels, priya.id, Some("Levels"), crate::Body::Replace("Rewritten.")).await.unwrap();
    let before = db::space_docs::versions(&pool, board, levels).await.unwrap().unwrap().len();
    assert!(before >= 2, "the edit by someone else is a revision of its own");

    let bearer = token(priya.id);
    actions::space_docs::restore_version(&Actor::mcp(&state, &bearer), board, levels, first).await.unwrap();
    let page = db::pages::find(&pool, board, levels).await.unwrap().unwrap();
    assert_eq!(page.body, "Some text.");
    let history = db::space_docs::versions(&pool, board, levels).await.unwrap().unwrap();
    assert!(history.len() > before, "kept as a new revision, the later one still there");

    let result = actions::space_docs::restore_version(&app, board, levels, Uuid::new_v4()).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
    forbidden(actions::space_docs::restore_version(&Actor::app(&state, &signed_in(vic)), board, levels, first).await);
}
