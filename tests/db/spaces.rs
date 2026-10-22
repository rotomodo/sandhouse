//! `db::spaces` (a board's project spaces: their order, what they hold, the
//! trash, public wikis) and roles in `db::boards` (who joins as what, and
//! who may change that).

use ant::{
    models::{
        board::{Role, RoleRef},
        space::SpaceKind,
        work_item::{WorkItemInput, WorkItemState},
    },
    server::db::{boards, pages, spaces, work_items},
};
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn a_new_board_has_no_spaces_until_one_is_added(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(spaces::list(&pool, board).await.unwrap().is_empty());

    let todo = spaces::create(&pool, board, SpaceKind::Todo, "Sprint", None, maya.id).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", Some("📝"), maya.id).await.unwrap();
    let wiki = spaces::create(&pool, board, SpaceKind::Wiki, "Guide", None, maya.id).await.unwrap();
    // Two of a kind is fine.
    let more = spaces::create(&pool, board, SpaceKind::Pages, "More notes", None, maya.id).await.unwrap();
    assert_eq!((notes.kind, notes.emoji.as_deref(), notes.is_public), (SpaceKind::Pages, Some("📝"), false));

    // Counts: open work items for a todo board, pages otherwise.
    let input = |title: &str, state| WorkItemInput::new(title.into(), state);
    work_items::create(&pool, board, todo.id, maya.id, &input("Open", WorkItemState::Todo)).await.unwrap().unwrap();
    work_items::create(&pool, board, todo.id, maya.id, &input("Done", WorkItemState::Done)).await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "One").await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "Two").await.unwrap().unwrap();
    pages::create(&pool, board, wiki.id, None, maya.id, "Home").await.unwrap().unwrap();

    let listed = spaces::list(&pool, board).await.unwrap();
    let shown = listed.iter().map(|space| (space.title.as_str(), space.count)).collect::<Vec<_>>();
    assert_eq!(shown, [("Sprint", 1), ("Notes", 2), ("Guide", 1), ("More notes", 0)], "in the order they were added");

    // Moved: before another, then last.
    assert!(spaces::place(&pool, board, more.id, Some(todo.id)).await.unwrap());
    assert!(spaces::place(&pool, board, notes.id, None).await.unwrap());
    let titles = |list: Vec<ant::models::space::Space>| list.into_iter().map(|space| space.title).collect::<Vec<_>>();
    assert_eq!(titles(spaces::list(&pool, board).await.unwrap()), ["More notes", "Sprint", "Guide", "Notes"]);

    // Renamed, and back to the kind's icon.
    assert!(spaces::update(&pool, board, notes.id, "Design notes", None).await.unwrap());
    let (found, trashed) = spaces::find(&pool, board, notes.id).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.emoji, trashed), ("Design notes", None, None));
}

#[sqlx::test]
async fn what_goes_in_a_space_stays_on_its_board_and_kind(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let todo = spaces::create(&pool, puzzle, SpaceKind::Todo, "Todo", None, maya.id).await.unwrap();
    let notes = spaces::create(&pool, puzzle, SpaceKind::Pages, "Notes", None, maya.id).await.unwrap();
    let other = spaces::create(&pool, puzzle, SpaceKind::Pages, "Other", None, maya.id).await.unwrap();
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);

    // Not another board's space, and pages don't go on a todo board nor
    // work items in pages.
    assert!(pages::create(&pool, zine, notes.id, None, maya.id, "Sneaky").await.unwrap().is_none());
    assert!(pages::create(&pool, puzzle, todo.id, None, maya.id, "Wrong kind").await.unwrap().is_none());
    assert!(work_items::create(&pool, zine, todo.id, maya.id, &input).await.unwrap().is_none());
    assert!(work_items::create(&pool, puzzle, notes.id, maya.id, &input).await.unwrap().is_none());
    assert!(spaces::find(&pool, zine, notes.id).await.unwrap().is_none());
    assert!(!spaces::update(&pool, zine, notes.id, "Mine now", None).await.unwrap());
    assert!(!spaces::trash(&pool, zine, notes.id, maya.id).await.unwrap());

    // A page goes under pages of its own space only.
    let design = pages::create(&pool, puzzle, notes.id, None, maya.id, "Design").await.unwrap().unwrap();
    assert!(pages::create(&pool, puzzle, other.id, Some(design), maya.id, "Across").await.unwrap().is_none());
    assert_eq!(pages::in_space(&pool, other.id).await.unwrap().len(), 0);
    assert_eq!(pages::in_space(&pool, notes.id).await.unwrap().len(), 1);

    // Each todo board has its own items; numbers are the board's.
    let second = spaces::create(&pool, puzzle, SpaceKind::Todo, "Later", None, maya.id).await.unwrap();
    assert_eq!(work_items::create(&pool, puzzle, todo.id, maya.id, &input).await.unwrap(), Some(1));
    assert_eq!(work_items::create(&pool, puzzle, second.id, maya.id, &input).await.unwrap(), Some(2));
    let numbers = |list: Vec<ant::models::work_item::WorkItem>| list.into_iter().map(|item| item.number).collect::<Vec<_>>();
    assert_eq!(numbers(work_items::list(&pool, puzzle, todo.id).await.unwrap()), [1]);
    assert_eq!(numbers(work_items::list(&pool, puzzle, second.id).await.unwrap()), [2]);
}

#[sqlx::test]
async fn a_trashed_space_takes_what_is_in_it_along(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id).await.unwrap();
    let todo = spaces::create(&pool, board, SpaceKind::Todo, "Todo", None, maya.id).await.unwrap();
    let design = pages::create(&pool, board, notes.id, None, maya.id, "Design").await.unwrap().unwrap();
    let old = pages::create(&pool, board, notes.id, None, maya.id, "Old").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, old, maya.id).await.unwrap());
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, todo.id, maya.id, &input).await.unwrap().unwrap();

    // Only from the trash.
    assert!(!spaces::delete(&pool, board, notes.id).await.unwrap());
    assert!(!spaces::restore(&pool, board, notes.id).await.unwrap());

    assert!(spaces::trash(&pool, board, notes.id, maya.id).await.unwrap());
    assert!(!spaces::trash(&pool, board, notes.id, maya.id).await.unwrap(), "already there");
    assert!(spaces::trash(&pool, board, todo.id, maya.id).await.unwrap());
    assert!(spaces::list(&pool, board).await.unwrap().is_empty());
    let trash = spaces::trashed(&pool, board).await.unwrap();
    assert_eq!(trash.iter().map(|space| space.title.as_str()).collect::<Vec<_>>(), ["Todo", "Notes"], "newest first");
    assert_eq!(trash[0].trashed_by.as_ref().map(|user| user.id), Some(maya.id));

    // Its pages and items leave the side panel and the trash's own lists,
    // and can't be changed or added to.
    assert!(pages::list(&pool, board).await.unwrap().is_empty());
    assert!(pages::trashed(&pool, board).await.unwrap().is_empty());
    assert!(work_items::trashed(&pool, board).await.unwrap().is_empty());
    assert!(pages::create(&pool, board, notes.id, None, maya.id, "Late").await.unwrap().is_none());
    assert!(work_items::create(&pool, board, todo.id, maya.id, &input).await.unwrap().is_none());
    assert!(!work_items::set_state(&pool, board, number, WorkItemState::Done).await.unwrap());
    assert!(!spaces::update(&pool, board, notes.id, "Renamed", None).await.unwrap());
    assert!(!spaces::place(&pool, board, notes.id, None).await.unwrap());

    // Back with everything, the page trashed on its own still in the trash.
    assert!(spaces::restore(&pool, board, notes.id).await.unwrap());
    assert_eq!(pages::list(&pool, board).await.unwrap().iter().map(|page| page.id).collect::<Vec<_>>(), [design]);
    assert_eq!(pages::trashed(&pool, board).await.unwrap().iter().map(|page| page.id).collect::<Vec<_>>(), [old]);

    // Deleted for good, with its contents.
    assert!(spaces::delete(&pool, board, todo.id).await.unwrap());
    assert!(spaces::find(&pool, board, todo.id).await.unwrap().is_none());
    assert!(work_items::find(&pool, board, number).await.unwrap().is_none());
}

#[sqlx::test]
async fn only_public_wikis_can_be_read_by_anyone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = spaces::create(&pool, board, SpaceKind::Wiki, "Player guide", Some("🧩"), maya.id).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id).await.unwrap();
    let home = pages::create(&pool, board, wiki.id, None, maya.id, "How to play").await.unwrap().unwrap();
    let gone = pages::create(&pool, board, wiki.id, None, maya.id, "Scrapped").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, gone, maya.id).await.unwrap());

    // Private till made public; only wikis can be.
    assert!(spaces::public_wiki(&pool, wiki.id).await.unwrap().is_none());
    assert!(!spaces::set_public(&pool, board, notes.id, true).await.unwrap());
    assert!(spaces::public_wiki(&pool, notes.id).await.unwrap().is_none());
    assert!(spaces::set_public(&pool, board, wiki.id, true).await.unwrap());

    let public = spaces::public_wiki(&pool, wiki.id).await.unwrap().unwrap();
    assert_eq!((public.space.title.as_str(), public.board_name.as_str()), ("Player guide", "Co-op puzzle game"));
    assert!(public.space.is_public);
    assert_eq!(public.pages.iter().map(|page| page.id).collect::<Vec<_>>(), [home], "not what's in the trash");

    // Not while it's in the trash, nor once private again.
    assert!(spaces::trash(&pool, board, wiki.id, maya.id).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki.id).await.unwrap().is_none());
    assert!(spaces::restore(&pool, board, wiki.id).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki.id).await.unwrap().is_some());
    assert!(spaces::set_public(&pool, board, wiki.id, false).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn people_join_in_the_boards_default_role(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let jonah = user(&pool, "jonah").await;
    let sam = user(&pool, "sam").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert_eq!(boards::role(&pool, board, maya.id).await.unwrap(), Some(Role::Owner));
    assert_eq!(boards::find(&pool, Some(maya.id), board).await.unwrap().unwrap().access.map(|a| a.role), Some(Role::Owner));

    // Collaborator, unless the board says otherwise.
    assert!(boards::request(&pool, board, priya.id).await.unwrap());
    assert_eq!(boards::role(&pool, board, priya.id).await.unwrap(), None, "asking isn't joining");
    assert!(boards::accept(&pool, board, maya.id, priya.id).await.unwrap());
    assert_eq!(boards::role(&pool, board, priya.id).await.unwrap(), Some(Role::Collaborator));

    assert!(boards::set_default_role(&pool, board, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    assert!(!boards::set_default_role(&pool, board, RoleRef::Builtin(Role::Admin)).await.unwrap(), "not a default");
    boards::invite(&pool, board, maya.id, jonah.id).await.unwrap().unwrap();
    assert!(boards::accept_invite(&pool, board, jonah.id).await.unwrap().is_some());
    assert_eq!(boards::role(&pool, board, jonah.id).await.unwrap(), Some(Role::Viewer));

    // Only admins and the owner let people in or invite them.
    assert!(boards::request(&pool, board, sam.id).await.unwrap());
    assert!(!boards::accept(&pool, board, priya.id, sam.id).await.unwrap());
    assert!(boards::invite(&pool, board, priya.id, sam.id).await.unwrap().is_none());
    assert!(boards::set_role(&pool, board, priya.id, RoleRef::Builtin(Role::Admin)).await.unwrap());
    assert!(boards::accept(&pool, board, priya.id, sam.id).await.unwrap());
    assert_eq!(boards::role(&pool, board, sam.id).await.unwrap(), Some(Role::Viewer));

    // The owner first, then by when they joined.
    let settings = boards::settings(&pool, board).await.unwrap().unwrap();
    assert_eq!(settings.default_role, RoleRef::Builtin(Role::Viewer));
    let shown = settings.members.iter().map(|member| (member.user.id, member.access.role)).collect::<Vec<_>>();
    assert_eq!(
        shown,
        [(maya.id, Role::Owner), (priya.id, Role::Admin), (jonah.id, Role::Viewer), (sam.id, Role::Viewer)]
    );
}

#[sqlx::test]
async fn the_owner_keeps_their_role_and_their_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, priya.id, "Zine").await.unwrap();
    assert!(boards::request(&pool, board, priya.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, priya.id).await.unwrap());

    // Nobody becomes owner, and the owner's row doesn't change or go.
    assert!(!boards::set_role(&pool, board, priya.id, RoleRef::Builtin(Role::Owner)).await.unwrap());
    assert!(!boards::set_role(&pool, board, maya.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    assert!(!boards::remove(&pool, board, maya.id).await.unwrap());
    assert_eq!(boards::role(&pool, board, maya.id).await.unwrap(), Some(Role::Owner));

    // Not someone on another board.
    assert!(!boards::set_role(&pool, zine, maya.id, RoleRef::Builtin(Role::Editor)).await.unwrap());

    // Removed, they're off it, and can ask again.
    assert!(boards::set_role(&pool, board, priya.id, RoleRef::Builtin(Role::Editor)).await.unwrap());
    assert!(boards::remove(&pool, board, priya.id).await.unwrap());
    assert!(!boards::remove(&pool, board, priya.id).await.unwrap());
    assert_eq!(boards::role(&pool, board, priya.id).await.unwrap(), None);
    assert!(boards::access(&pool, board, priya.id).await.unwrap().is_none_or(|(_, role)| role.is_none()));
    assert!(boards::request(&pool, board, priya.id).await.unwrap());
}
