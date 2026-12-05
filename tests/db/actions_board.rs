//! `backend::actions` for board (see actions.rs for the shared setup), from both
//! ways in: the app's (`Actor::app`) and MCP's (`Actor::mcp`).
//! Here: moving and restoring work items, their comments and labels, changing, ordering and trashing
//! spaces, and what custom apps keep.

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards},
};
use models::{
    board::{Role, RoleRef},
    space::SpaceKind,
    work_item::{WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    space_of, todo, user,
};

async fn item(state: &backend::state::AppState, owner: &models::user::User, board: Uuid, title: &str) -> i32 {
    let space = todo(&state.db, board).await;
    let input = WorkItemInput::new(title.into(), WorkItemState::Todo);
    actions::work_items::create(&Actor::app(state, &signed_in(owner.clone())), board, space, input)
        .await
        .unwrap()
        .number
}

async fn column(pool: &PgPool, board: Uuid, state: WorkItemState) -> Vec<String> {
    let space = todo(pool, board).await;
    let items = db::work_items::list(pool, board, space).await.unwrap();
    items.into_iter().filter(|item| item.state == state).map(|item| item.title).collect()
}

#[sqlx::test]
async fn work_items_move_between_columns_and_within_one(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let menu = item(&state, &maya, board, "Menu").await;
    let music = item(&state, &maya, board, "Music").await;
    let art = item(&state, &maya, board, "Art").await;

    // A collaborator, in the app: Menu into In Progress, then Music before it.
    let collaborator = Actor::app(&state, &signed_in(priya.clone()));
    actions::work_items::place(&collaborator, board, menu, WorkItemState::InProgress, None).await.unwrap();
    actions::work_items::place(&collaborator, board, music, WorkItemState::InProgress, Some(menu)).await.unwrap();
    assert_eq!(column(&pool, board, WorkItemState::InProgress).await, ["Music", "Menu"]);

    // Through MCP, the same action: Art to the top of Done.
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(priya.id, true);
    actions::work_items::set_state(&Actor::mcp(&state, &token), board, art, WorkItemState::Done).await.unwrap();
    assert_eq!(column(&pool, board, WorkItemState::Done).await, ["Art"]);

    // Viewers don't move things.
    forbidden(
        actions::work_items::place(&Actor::app(&state, &signed_in(vic)), board, art, WorkItemState::Todo, None).await,
    );
    // Nor does anyone move what's in the trash.
    actions::work_items::trash(&Actor::app(&state, &signed_in(maya)), board, art).await.unwrap();
    let result = actions::work_items::place(&collaborator, board, art, WorkItemState::Todo, None).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

#[sqlx::test]
async fn editors_restore_work_items_from_the_trash(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let number = item(&state, &maya, board, "Menu").await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));

    // Not in the trash: nothing to restore.
    let result = actions::work_items::restore(&owner, board, number).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");

    actions::work_items::trash(&owner, board, number).await.unwrap();
    // Collaborators can't take things out of the trash (that's `Delete`).
    forbidden(actions::work_items::restore(&Actor::app(&state, &signed_in(priya)), board, number).await);

    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(maya.id, true);
    actions::work_items::restore(&Actor::mcp(&state, &token), board, number).await.unwrap();
    let found = db::work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert!(found.trashed_at.is_none());
}

#[sqlx::test]
async fn spaces_are_renamed_and_reordered_by_those_who_may(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    let tasks = space_of(&pool, board, SpaceKind::Todo).await;

    let collaborator = Actor::app(&state, &signed_in(priya));
    actions::spaces::update(&collaborator, board, notes, "  Lore ", Some("📜".into())).await.unwrap();
    let (space, _) = db::spaces::find(&pool, board, notes).await.unwrap().unwrap();
    assert_eq!((space.title.as_str(), space.emoji.as_deref()), ("Lore", Some("📜")));
    // A blank emoji goes back to the kind's icon; a blank title is refused.
    actions::spaces::update(&collaborator, board, notes, "Lore", Some(" ".into())).await.unwrap();
    assert_eq!(db::spaces::find(&pool, board, notes).await.unwrap().unwrap().0.emoji, None);
    let result = actions::spaces::update(&collaborator, board, notes, "  ", None).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Todo before notes, through MCP.
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(maya.id, true);
    actions::spaces::place(&Actor::mcp(&state, &token), board, tasks, Some(notes)).await.unwrap();
    let order: Vec<Uuid> = db::spaces::list(&pool, board, maya.id).await.unwrap().iter().map(|s| s.id).collect();
    assert_eq!(order, [tasks, notes]);

    // A viewer changes only their own private space.
    let viewer = Actor::app(&state, &signed_in(vic));
    forbidden(actions::spaces::update(&viewer, board, notes, "Mine now", None).await);
    forbidden(actions::spaces::place(&viewer, board, notes, None).await);
    let own = actions::spaces::create(&viewer, board, SpaceKind::Pages, "Diary", None, true).await.unwrap();
    actions::spaces::update(&viewer, board, own.id, "Journal", None).await.unwrap();
}

#[sqlx::test]
async fn spaces_go_to_the_trash_and_come_back(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let notes = space_of(&pool, board, SpaceKind::Pages).await;

    // Collaborators can't trash a shared space.
    forbidden(actions::spaces::trash(&Actor::app(&state, &signed_in(priya)), board, notes).await);

    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);
    actions::spaces::trash(&mcp, board, notes).await.unwrap();
    assert!(db::spaces::find(&pool, board, notes).await.unwrap().unwrap().1.is_some());
    let again = actions::spaces::trash(&mcp, board, notes).await;
    assert!(matches!(again, Err(ActionError::NotFound(_))), "{again:?}");

    actions::spaces::restore(&mcp, board, notes).await.unwrap();
    assert!(db::spaces::find(&pool, board, notes).await.unwrap().unwrap().1.is_none());
    let again = actions::spaces::restore(&mcp, board, notes).await;
    assert!(matches!(again, Err(ActionError::NotFound(_))), "{again:?}");
}

#[sqlx::test]
async fn apps_keep_json_from_those_who_may_edit(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let app = space_of(&pool, board, SpaceKind::App).await;

    let collaborator = Actor::app(&state, &signed_in(priya.clone()));
    actions::apps::set_data(&collaborator, board, app, "scores", r#"{"maya": 3}"#).await.unwrap();
    let kept = db::apps::get_value(&pool, board, app, "scores").await.unwrap().unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&kept.value).unwrap(), serde_json::json!({ "maya": 3 }));

    let result = actions::apps::set_data(&collaborator, board, app, "scores", "not json").await;
    assert!(matches!(result, Err(ActionError::BadRequest(message)) if message.contains("isn't JSON")));
    forbidden(actions::apps::set_data(&Actor::app(&state, &signed_in(vic.clone())), board, app, "scores", "1").await);
    forbidden(actions::apps::delete_data(&Actor::app(&state, &signed_in(vic)), board, app, "scores").await);

    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(priya.id, true);
    actions::apps::delete_data(&Actor::mcp(&state, &token), board, app, "scores").await.unwrap();
    assert!(db::apps::get_value(&pool, board, app, "scores").await.unwrap().is_none());

    // Not an app space: nothing kept there.
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    let result = actions::apps::set_data(&collaborator, board, notes, "scores", "1").await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

#[sqlx::test]
async fn subitems_need_what_changing_their_work_item_does(pool: PgPool) {
    use models::work_item::SubItemChange;

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let menu = item(&state, &maya, board, "Menu").await;
    let music = item(&state, &maya, board, "Music").await;

    // A collaborator's assistant adds, ticks and moves them, as the app does.
    let token = bearer(priya.id, true);
    let assistant = Actor::mcp(&state, &token);
    let sketch = actions::work_items::add_subitem(&assistant, board, menu, None, "  Sketch it ".into()).await.unwrap();
    assert_eq!(sketch.title, "Sketch it");
    actions::work_items::change_subitem(&assistant, board, menu, sketch.id, SubItemChange::Done(true)).await.unwrap();
    actions::work_items::move_subitem(&assistant, board, menu, sketch.id, music).await.unwrap();
    let there = db::subitems::list(&pool, board, music).await.unwrap();
    assert_eq!((there[0].title.as_str(), there[0].done), ("Sketch it", true));

    // Not onto a work item on a todo board they can't see.
    let private = crate::trash::new_space(&pool, board, SpaceKind::Todo, maya.id, true).await;
    let input = WorkItemInput::new("Secret".into(), WorkItemState::Todo);
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let secret = actions::work_items::create(&owner, board, private, input).await.unwrap().number;
    let result = actions::work_items::move_subitem(&assistant, board, music, sketch.id, secret).await;
    assert!(result.is_err(), "{result:?}");
    assert!(db::subitems::list(&pool, board, secret).await.unwrap().is_empty());

    // Made a work item of its own, in the assistant's user's name.
    let made = actions::work_items::promote_subitem(&assistant, board, music, sketch.id).await.unwrap();
    assert_eq!((made.title.as_str(), made.state), ("Sketch it", WorkItemState::Done));
    assert_eq!(made.created_by.map(|by| by.id), Some(priya.id));

    // Viewers don't change them; bad titles don't go in.
    let viewer = Actor::app(&state, &signed_in(vic));
    forbidden(actions::work_items::add_subitem(&viewer, board, menu, None, "Nope".into()).await);
    let result = actions::work_items::add_subitem(&assistant, board, menu, None, "   ".into()).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
}

#[sqlx::test]
async fn comments_are_their_authors_to_change_and_editors_to_delete(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let menu = item(&state, &maya, board, "Menu").await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let collaborator = Actor::app(&state, &signed_in(priya.clone()));

    let first = actions::work_items::add_comment(&collaborator, board, menu, "  Looks good ".into()).await.unwrap();
    assert_eq!(first.body, "Looks good");
    assert_eq!(first.author.as_ref().map(|user| user.id), Some(priya.id));
    let second = actions::work_items::add_comment(&owner, board, menu, "Thanks".into()).await.unwrap();
    let listed = db::item_comments::list(&pool, board, menu).await.unwrap();
    assert_eq!(listed.iter().map(|comment| comment.id).collect::<Vec<_>>(), [first.id, second.id]);
    assert_eq!(db::work_items::find(&pool, board, menu).await.unwrap().unwrap().comments, 2);

    // Only its author changes it.
    let edited = actions::work_items::edit_comment(&collaborator, board, menu, first.id, "Looks great".into()).await;
    assert!(edited.unwrap().edited_at.is_some());
    forbidden(actions::work_items::edit_comment(&owner, board, menu, first.id, "Mine now".into()).await);
    let result = actions::work_items::edit_comment(&collaborator, board, menu, first.id, "  ".into()).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Viewers don't comment. A collaborator can't delete another's; an
    // editor (the owner) can.
    let viewer = Actor::app(&state, &signed_in(vic));
    forbidden(actions::work_items::add_comment(&viewer, board, menu, "Hi".into()).await);
    forbidden(actions::work_items::delete_comment(&collaborator, board, menu, second.id).await);
    actions::work_items::delete_comment(&owner, board, menu, first.id).await.unwrap();
    actions::work_items::delete_comment(&owner, board, menu, second.id).await.unwrap();
    assert!(db::item_comments::list(&pool, board, menu).await.unwrap().is_empty());

    // Nothing on an item in the trash.
    actions::work_items::trash(&owner, board, menu).await.unwrap();
    let result = actions::work_items::add_comment(&owner, board, menu, "Hello?".into()).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

#[sqlx::test]
async fn a_comment_tells_who_it_mentions_and_the_assignee(pool: PgPool) {
    use models::{inbox::NoticeKind, work_item::WorkItemChange};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let fred = user(&pool, "fred").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, fred.id, vic.id]).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let menu = item(&state, &maya, board, "Menu").await;
    actions::work_items::change(&owner, board, menu, WorkItemChange::Assignee(Some(fred.id))).await.unwrap();

    let collaborator = Actor::app(&state, &signed_in(priya.clone()));
    actions::work_items::add_comment(&collaborator, board, menu, "@maya can you check? cc @priya".into())
        .await
        .unwrap();

    let told = db::inbox::comment_notices(&pool, maya.id, 10).await.unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].kind, NoticeKind::WorkItemComment);
    assert_eq!(told[0].work_item, Some((menu, "Menu".into())));
    assert_eq!(told[0].comment.as_deref(), Some("@maya can you check? cc @priya"));
    assert_eq!(told[0].actor.as_ref().map(|user| user.id), Some(priya.id));
    // The assignee hears too; the author (mentioning themselves) and
    // whoever else doesn't.
    assert_eq!(db::inbox::comment_notices(&pool, fred.id, 10).await.unwrap().len(), 1);
    assert!(db::inbox::comment_notices(&pool, priya.id, 10).await.unwrap().is_empty());
    assert!(db::inbox::comment_notices(&pool, vic.id, 10).await.unwrap().is_empty());
    // Kept out of the notices older apps read.
    let notices = db::inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert!(notices.iter().all(|notice| notice.kind != NoticeKind::WorkItemComment));
    assert_eq!(db::inbox::feed(&pool, maya.id, 10).await.unwrap().comments.len(), 1);

    // On a private todo board, nobody else is told.
    let private = crate::trash::new_space(&pool, board, SpaceKind::Todo, maya.id, true).await;
    let input = WorkItemInput::new("Secret".into(), WorkItemState::Todo);
    let secret = actions::work_items::create(&owner, board, private, input).await.unwrap().number;
    actions::work_items::add_comment(&owner, board, secret, "@vic look".into()).await.unwrap();
    assert!(db::inbox::comment_notices(&pool, vic.id, 10).await.unwrap().is_empty());
}

#[sqlx::test]
async fn labels_are_made_and_put_on_by_those_who_edit(pool: PgPool) {
    use models::work_item::{LabelColor, LabelInput, WorkItemChange};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let space = todo(&pool, board).await;
    let menu = item(&state, &maya, board, "Menu").await;

    let collaborator = Actor::app(&state, &signed_in(priya));
    let input = |name: &str| LabelInput { name: name.into(), color: LabelColor::Green };
    let labels = actions::work_items::create_label(&collaborator, board, space, input(" Bug ")).await.unwrap();
    assert_eq!(labels[0].name, "Bug");
    let result = actions::work_items::create_label(&collaborator, board, space, input("bug")).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    let bug = labels[0].id;

    let item = actions::work_items::change(&collaborator, board, menu, WorkItemChange::Labels(vec![bug])).await;
    assert_eq!(item.unwrap().labels, [bug]);
    // Not one from another todo board.
    let other = crate::trash::new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = actions::work_items::create_label(&collaborator, board, other, input("Theirs")).await.unwrap()[0].id;
    let result = actions::work_items::change(&collaborator, board, menu, WorkItemChange::Labels(vec![theirs])).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    let viewer = Actor::app(&state, &signed_in(vic));
    forbidden(actions::work_items::create_label(&viewer, board, space, input("Nope")).await);
    forbidden(actions::work_items::delete_label(&viewer, board, bug).await);
    assert!(actions::work_items::delete_label(&collaborator, board, bug).await.unwrap().is_empty());
}
