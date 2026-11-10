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
    diagram::{DIAGRAM, DiagramDoc},
    slides::{PRESENTATION, SlideDoc},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    diagrams::new_diagram,
    presentations::new_presentation,
    space_of,
    study::{app, deck_file},
    user,
};

/// Document `id`'s title, and whether it's in the trash.
async fn title(pool: &PgPool, board: Uuid, id: Uuid) -> (String, bool) {
    let read = db::space_docs::read(pool, board, id).await.unwrap().unwrap();
    (read.value["title"].as_str().unwrap().to_owned(), read.trashed_at.is_some())
}

/// How many documents of `kind` `space` has out of the trash.
async fn count(pool: &PgPool, board: Uuid, space: Uuid, kind: &dyn models::space_doc::Kind) -> usize {
    db::space_docs::of_kind(pool, board, space, kind).await.unwrap().len()
}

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
    let diagram = new_diagram(&pool, board, space, maya.id, "Flow", &DiagramDoc::default()).await;

    crate::retitle(&collaborator, board, diagram, "Login flow").await.unwrap();
    assert_eq!(title(&pool, board, diagram).await, ("Login flow".into(), false));
    forbidden(crate::retitle(&viewer, board, diagram, "Mine").await);

    let copy = actions::space_docs::duplicate(&collaborator, board, diagram, None).await.unwrap();
    assert_ne!(copy, diagram);
    assert_eq!(count(&pool, board, space, &DIAGRAM).await, 2);
    forbidden(actions::space_docs::duplicate(&viewer, board, diagram, None).await);

    // Trashing takes an editor or up; collaborators may not.
    forbidden(actions::space_docs::trash(&collaborator, board, diagram).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::space_docs::trash(&mcp, board, diagram).await.unwrap();
    assert!(title(&pool, board, diagram).await.1);
    not_found(actions::space_docs::trash(&owner, board, diagram).await);
    // A trashed one can't be renamed or copied.
    not_found(crate::retitle(&mcp, board, diagram, "Gone").await);
    not_found(actions::space_docs::duplicate(&mcp, board, diagram, None).await);

    forbidden(actions::space_docs::restore(&collaborator, board, diagram).await);
    actions::space_docs::restore(&mcp, board, diagram).await.unwrap();
    assert!(!title(&pool, board, diagram).await.1);
    not_found(actions::space_docs::restore(&owner, board, diagram).await);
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
    let presentation = new_presentation(&pool, board, space, maya.id, "Pitch", &SlideDoc::starter()).await;

    crate::retitle(&collaborator, board, presentation, "Investor pitch").await.unwrap();
    assert_eq!(title(&pool, board, presentation).await, ("Investor pitch".into(), false));
    forbidden(crate::retitle(&viewer, board, presentation, "Mine").await);

    let copy = actions::space_docs::duplicate(&collaborator, board, presentation, None).await.unwrap();
    assert_ne!(copy, presentation);
    assert_eq!(count(&pool, board, space, &PRESENTATION).await, 2);
    forbidden(actions::space_docs::duplicate(&viewer, board, presentation, None).await);

    forbidden(actions::space_docs::trash(&collaborator, board, presentation).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::space_docs::trash(&mcp, board, presentation).await.unwrap();
    assert!(title(&pool, board, presentation).await.1);
    not_found(crate::retitle(&mcp, board, presentation, "Gone").await);

    forbidden(actions::space_docs::restore(&collaborator, board, presentation).await);
    actions::space_docs::restore(&mcp, board, presentation).await.unwrap();
    assert!(!title(&pool, board, presentation).await.1);
    not_found(actions::space_docs::restore(&owner, board, presentation).await);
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
    let deck = app::create_deck(&owner, board, space, "Verbs", "", &[]).await.unwrap();

    app::update_deck(&collaborator, board, deck, "Irregular verbs", "Spanish").await.unwrap();
    let found = deck_file(&pool, board, deck).await;
    assert_eq!((found.title.as_str(), found.description.as_str()), ("Irregular verbs", "Spanish"));
    assert!(matches!(app::update_deck(&collaborator, board, deck, "", "").await, Err(ActionError::BadRequest(_))));
    forbidden(app::update_deck(&viewer, board, deck, "Mine", "").await);

    forbidden(actions::space_docs::trash(&collaborator, board, deck).await);
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::space_docs::trash(&mcp, board, deck).await.unwrap();
    assert!(title(&pool, board, deck).await.1);
    not_found(app::update_deck(&mcp, board, deck, "Gone", "").await);
    not_found(actions::space_docs::trash(&owner, board, deck).await);

    forbidden(actions::space_docs::restore(&collaborator, board, deck).await);
    actions::space_docs::restore(&mcp, board, deck).await.unwrap();
    assert!(!title(&pool, board, deck).await.1);
    not_found(actions::space_docs::restore(&owner, board, deck).await);
}

#[sqlx::test]
async fn mcp_needs_a_role_that_writes(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, _, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let diagram = new_diagram(&pool, board, space, maya.id, "Flow", &DiagramDoc::default()).await;

    // A viewer's token reads at most; renaming is a change.
    let token = bearer(vic.id, true);
    let result = crate::retitle(&Actor::mcp(&state, &token), board, diagram, "Mine").await;
    assert!(matches!(result, Err(ActionError::Forbidden(_))), "{result:?}");
    assert_eq!(title(&pool, board, diagram).await.0, "Flow");
}
