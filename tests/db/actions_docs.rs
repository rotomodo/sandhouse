//! `backend::actions` for diagrams, presentations and decks (see actions.rs
//! for the shared setup), from both ways in: the app's (`Actor::app`) and
//! MCP's (`Actor::mcp`). Collaborators rename and copy; only editors and up
//! trash and restore; viewers do neither.

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards},
};
use models::{
    board::{Role, RoleRef},
    diagram::DiagramDoc,
    slides::SlideDoc,
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    space_of, user,
};

/// A board by maya (owner) with collaborator cole and viewer vic.
async fn people(pool: &PgPool) -> (Uuid, models::user::User, models::user::User, models::user::User) {
    let maya = user(pool, "maya").await;
    let cole = user(pool, "cole").await;
    let vic = user(pool, "vic").await;
    let board = board_with(pool, maya.id, &[cole.id, vic.id]).await;
    assert!(boards::set_role(pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    db::boards::set_mcp_enabled(pool, board, true).await.unwrap();
    (board, maya, cole, vic)
}

fn not_found<T: std::fmt::Debug>(result: Result<T, ActionError>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

#[sqlx::test]
async fn diagrams_are_renamed_copied_trashed_and_restored(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya.clone())),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );
    let diagram = actions::diagrams::create(&owner, board, space, "Flow", &DiagramDoc::default()).await.unwrap();

    actions::diagrams::rename(&collaborator, board, diagram, "  Login flow ").await.unwrap();
    assert_eq!(db::diagrams::find(&pool, board, diagram).await.unwrap().unwrap().title, "Login flow");
    assert!(matches!(
        actions::diagrams::rename(&collaborator, board, diagram, " ").await,
        Err(ActionError::BadRequest(_))
    ));
    forbidden(actions::diagrams::rename(&viewer, board, diagram, "Mine").await);

    let copy = actions::diagrams::duplicate(&collaborator, board, diagram).await.unwrap();
    assert_ne!(copy, diagram);
    assert_eq!(db::diagrams::list(&pool, board, space).await.unwrap().len(), 2);
    forbidden(actions::diagrams::duplicate(&viewer, board, diagram).await);

    // Trashing takes an editor or up; collaborators may not.
    forbidden(actions::diagrams::trash(&collaborator, board, diagram).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::diagrams::trash(&mcp, board, diagram).await.unwrap();
    assert!(db::diagrams::find(&pool, board, diagram).await.unwrap().unwrap().trashed_at.is_some());
    not_found(actions::diagrams::trash(&owner, board, diagram).await);
    // A trashed one can't be renamed or copied.
    not_found(actions::diagrams::rename(&mcp, board, diagram, "Gone").await);
    not_found(actions::diagrams::duplicate(&mcp, board, diagram).await);

    forbidden(actions::diagrams::restore(&collaborator, board, diagram).await);
    actions::diagrams::restore(&mcp, board, diagram).await.unwrap();
    assert!(db::diagrams::find(&pool, board, diagram).await.unwrap().unwrap().trashed_at.is_none());
    not_found(actions::diagrams::restore(&owner, board, diagram).await);
}

#[sqlx::test]
async fn presentations_are_renamed_copied_trashed_and_restored(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya.clone())),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );
    let presentation = actions::slides::create(&owner, board, space, "Pitch", &SlideDoc::starter()).await.unwrap();

    actions::slides::rename(&collaborator, board, presentation, " Investor pitch ").await.unwrap();
    assert_eq!(db::presentations::find(&pool, board, presentation).await.unwrap().unwrap().title, "Investor pitch");
    forbidden(actions::slides::rename(&viewer, board, presentation, "Mine").await);

    let copy = actions::slides::duplicate(&collaborator, board, presentation).await.unwrap();
    assert_ne!(copy, presentation);
    assert_eq!(db::presentations::list(&pool, board, space).await.unwrap().len(), 2);
    forbidden(actions::slides::duplicate(&viewer, board, presentation).await);

    forbidden(actions::slides::trash(&collaborator, board, presentation).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::slides::trash(&mcp, board, presentation).await.unwrap();
    assert!(db::presentations::find(&pool, board, presentation).await.unwrap().unwrap().trashed_at.is_some());
    not_found(actions::slides::rename(&mcp, board, presentation, "Gone").await);

    forbidden(actions::slides::restore(&collaborator, board, presentation).await);
    actions::slides::restore(&mcp, board, presentation).await.unwrap();
    assert!(db::presentations::find(&pool, board, presentation).await.unwrap().unwrap().trashed_at.is_none());
    not_found(actions::slides::restore(&owner, board, presentation).await);
}

#[sqlx::test]
async fn decks_are_changed_trashed_and_restored(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Study).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya.clone())),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );
    let deck = actions::study::create_deck(&owner, board, space, "Verbs", "", &[]).await.unwrap();
    let find = || async { db::study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap() };

    actions::study::update_deck(&collaborator, board, deck, " Irregular verbs ", " Spanish ").await.unwrap();
    let found = find().await;
    assert_eq!((found.title.as_str(), found.description.as_str()), ("Irregular verbs", "Spanish"));
    assert!(matches!(
        actions::study::update_deck(&collaborator, board, deck, "", "").await,
        Err(ActionError::BadRequest(_))
    ));
    forbidden(actions::study::update_deck(&viewer, board, deck, "Mine", "").await);

    forbidden(actions::study::trash_deck(&collaborator, board, deck).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::study::trash_deck(&mcp, board, deck).await.unwrap();
    assert!(find().await.trashed_at.is_some());
    not_found(actions::study::update_deck(&mcp, board, deck, "Gone", "").await);
    not_found(actions::study::trash_deck(&owner, board, deck).await);

    forbidden(actions::study::restore_deck(&collaborator, board, deck).await);
    actions::study::restore_deck(&mcp, board, deck).await.unwrap();
    assert!(find().await.trashed_at.is_none());
    not_found(actions::study::restore_deck(&owner, board, deck).await);
}

#[sqlx::test]
async fn mcp_needs_a_role_that_writes(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, _, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let owner = Actor::app(&state, &signed_in(maya));
    let diagram = actions::diagrams::create(&owner, board, space, "Flow", &DiagramDoc::default()).await.unwrap();

    // A viewer's token reads at most; renaming is a change.
    let token = bearer(vic.id, true);
    let result = actions::diagrams::rename(&Actor::mcp(&state, &token), board, diagram, "Mine").await;
    assert!(matches!(result, Err(ActionError::Forbidden(_))), "{result:?}");
    assert_eq!(db::diagrams::find(&pool, board, diagram).await.unwrap().unwrap().title, "Flow");
}
