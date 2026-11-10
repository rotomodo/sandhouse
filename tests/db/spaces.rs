//! `db::spaces` (a board's project spaces: their order, what they hold, the
//! trash (with the shared `trash` tests), public wikis) and roles in `db::boards` (who joins as what, and
//! who may change that).

use backend::db::{
    boards, inbox, pages, space_docs, spaces,
    spaces::{Holder, Sight},
    users, work_items,
};
use models::{
    board::{Role, RoleRef},
    page::PAGE,
    space::SpaceKind,
    work_item::{WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE,
    trash::{Kind, new_space, trash_contract},
    user,
};

struct Spaces;

impl Kind for Spaces {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Pages, by, private).await;
        (space, space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        spaces::trash(pool, board, id, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        spaces::restore(pool, board, id).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        spaces::delete(pool, board, id).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = spaces::trashed(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|s| (s.id, s.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, _: Uuid, viewer: Uuid) -> Vec<Uuid> {
        spaces::list(pool, board, viewer).await.unwrap().into_iter().map(|s| s.id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        spaces::find(pool, board, id).await.unwrap().map(|(_, trashed_at)| trashed_at.is_some())
    }
}

trash_contract!(Spaces);

#[sqlx::test]
async fn a_new_board_has_no_spaces_until_one_is_added(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(spaces::list(&pool, board, ANYONE).await.unwrap().is_empty());

    let todo = spaces::create(&pool, board, SpaceKind::Todo, "Sprint", None, maya.id, false).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", Some("📝"), maya.id, false).await.unwrap();
    let wiki = spaces::create(&pool, board, SpaceKind::Wiki, "Guide", None, maya.id, false).await.unwrap();
    // Two of a kind is fine.
    let more = spaces::create(&pool, board, SpaceKind::Pages, "More notes", None, maya.id, false).await.unwrap();
    assert_eq!((notes.kind, notes.emoji.as_deref(), notes.is_public), (SpaceKind::Pages, Some("📝"), false));

    // Counts: open work items for a todo board, pages otherwise.
    let input = |title: &str, state| WorkItemInput::new(title.into(), state);
    work_items::create(&pool, board, todo.id, maya.id, &input("Open", WorkItemState::Todo)).await.unwrap().unwrap();
    work_items::create(&pool, board, todo.id, maya.id, &input("Done", WorkItemState::Done)).await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "One", "").await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "Two", "").await.unwrap().unwrap();
    pages::create(&pool, board, wiki.id, None, maya.id, "Home", "").await.unwrap().unwrap();

    let listed = spaces::list(&pool, board, ANYONE).await.unwrap();
    let shown = listed.iter().map(|space| (space.title.as_str(), space.count)).collect::<Vec<_>>();
    assert_eq!(shown, [("Sprint", 1), ("Notes", 2), ("Guide", 1), ("More notes", 0)], "in the order they were added");

    // Moved: before another, then last.
    assert!(spaces::place(&pool, board, more.id, Some(todo.id)).await.unwrap());
    assert!(spaces::place(&pool, board, notes.id, None).await.unwrap());
    let titles = |list: Vec<models::space::Space>| list.into_iter().map(|space| space.title).collect::<Vec<_>>();
    assert_eq!(titles(spaces::list(&pool, board, ANYONE).await.unwrap()), ["More notes", "Sprint", "Guide", "Notes"]);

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
    let todo = spaces::create(&pool, puzzle, SpaceKind::Todo, "Todo", None, maya.id, false).await.unwrap();
    let notes = spaces::create(&pool, puzzle, SpaceKind::Pages, "Notes", None, maya.id, false).await.unwrap();
    let other = spaces::create(&pool, puzzle, SpaceKind::Pages, "Other", None, maya.id, false).await.unwrap();
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);

    // Not another board's space, and pages don't go on a todo board nor
    // work items in pages.
    assert!(pages::create(&pool, zine, notes.id, None, maya.id, "Sneaky", "").await.unwrap().is_none());
    assert!(pages::create(&pool, puzzle, todo.id, None, maya.id, "Wrong kind", "").await.unwrap().is_none());
    assert!(work_items::create(&pool, zine, todo.id, maya.id, &input).await.unwrap().is_none());
    assert!(work_items::create(&pool, puzzle, notes.id, maya.id, &input).await.unwrap().is_none());
    assert!(spaces::find(&pool, zine, notes.id).await.unwrap().is_none());
    assert!(!spaces::update(&pool, zine, notes.id, "Mine now", None).await.unwrap());

    // A page goes under pages of its own space only.
    let design = pages::create(&pool, puzzle, notes.id, None, maya.id, "Design", "").await.unwrap().unwrap();
    assert!(pages::create(&pool, puzzle, other.id, Some(design), maya.id, "Across", "").await.unwrap().is_none());
    assert_eq!(pages::in_space(&pool, other.id).await.unwrap().len(), 0);
    assert_eq!(pages::in_space(&pool, notes.id).await.unwrap().len(), 1);

    // Each todo board has its own items; numbers are the board's.
    let second = spaces::create(&pool, puzzle, SpaceKind::Todo, "Later", None, maya.id, false).await.unwrap();
    assert_eq!(work_items::create(&pool, puzzle, todo.id, maya.id, &input).await.unwrap(), Some(1));
    assert_eq!(work_items::create(&pool, puzzle, second.id, maya.id, &input).await.unwrap(), Some(2));
    let numbers = |list: Vec<models::work_item::WorkItem>| list.into_iter().map(|item| item.number).collect::<Vec<_>>();
    assert_eq!(numbers(work_items::list(&pool, puzzle, todo.id).await.unwrap()), [1]);
    assert_eq!(numbers(work_items::list(&pool, puzzle, second.id).await.unwrap()), [2]);
}

#[sqlx::test]
async fn a_trashed_space_takes_what_is_in_it_along(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id, false).await.unwrap();
    let todo = spaces::create(&pool, board, SpaceKind::Todo, "Todo", None, maya.id, false).await.unwrap();
    let design = pages::create(&pool, board, notes.id, None, maya.id, "Design", "").await.unwrap().unwrap();
    let old = pages::create(&pool, board, notes.id, None, maya.id, "Old", "").await.unwrap().unwrap();
    assert!(space_docs::trash(&pool, board, old, &PAGE, maya.id).await.unwrap());
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, todo.id, maya.id, &input).await.unwrap().unwrap();

    assert!(spaces::trash(&pool, board, notes.id, maya.id).await.unwrap());
    assert!(spaces::trash(&pool, board, todo.id, maya.id).await.unwrap());
    let trash = spaces::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trash.iter().map(|space| space.title.as_str()).collect::<Vec<_>>(), ["Todo", "Notes"], "newest first");

    // Its pages and items leave the side panel and the trash's own lists,
    // and can't be changed or added to.
    assert!(crate::page_list(&pool, board, ANYONE).await.unwrap().is_empty());
    assert!(crate::trashed(&pool, board, &PAGE, ANYONE).await.is_empty());
    assert!(work_items::trashed(&pool, board, ANYONE).await.unwrap().is_empty());
    assert!(pages::create(&pool, board, notes.id, None, maya.id, "Late", "").await.unwrap().is_none());
    assert!(work_items::create(&pool, board, todo.id, maya.id, &input).await.unwrap().is_none());
    assert!(!work_items::set_state(&pool, board, number, WorkItemState::Done).await.unwrap());
    assert!(!spaces::update(&pool, board, notes.id, "Renamed", None).await.unwrap());
    assert!(!spaces::place(&pool, board, notes.id, None).await.unwrap());

    // Back with everything, the page trashed on its own still in the trash.
    assert!(spaces::restore(&pool, board, notes.id).await.unwrap());
    assert_eq!(
        crate::page_list(&pool, board, ANYONE).await.unwrap().iter().map(|page| page.id).collect::<Vec<_>>(),
        [design]
    );
    assert_eq!(crate::trashed(&pool, board, &PAGE, ANYONE).await.iter().map(|page| page.id).collect::<Vec<_>>(), [old]);

    // Deleted for good, with its contents.
    assert!(spaces::delete(&pool, board, todo.id).await.unwrap());
    assert!(spaces::find(&pool, board, todo.id).await.unwrap().is_none());
    assert!(work_items::find(&pool, board, number).await.unwrap().is_none());
}

#[sqlx::test]
async fn only_public_wikis_can_be_read_by_anyone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = spaces::create(&pool, board, SpaceKind::Wiki, "Player guide", Some("🧩"), maya.id, false).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id, false).await.unwrap();
    let home = pages::create(&pool, board, wiki.id, None, maya.id, "How to play", "").await.unwrap().unwrap();
    let gone = pages::create(&pool, board, wiki.id, None, maya.id, "Scrapped", "").await.unwrap().unwrap();
    assert!(space_docs::trash(&pool, board, gone, &PAGE, maya.id).await.unwrap());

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
    assert_eq!(
        boards::find(&pool, Some(maya.id), board).await.unwrap().unwrap().access.map(|a| a.role),
        Some(Role::Owner)
    );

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

#[sqlx::test]
async fn a_private_space_is_its_creators_alone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Biology study group").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());

    let shared = spaces::create(&pool, board, SpaceKind::Todo, "Group todo", None, maya.id, false).await.unwrap();
    let mine = spaces::create(&pool, board, SpaceKind::Pages, "My notes", None, jonah.id, true).await.unwrap();
    let my_todo = spaces::create(&pool, board, SpaceKind::Todo, "My todo", None, jonah.id, true).await.unwrap();
    assert!(mine.private && !shared.private);
    assert_eq!(mine.created_by, Some(jonah.id));

    let page = pages::create(&pool, board, mine.id, None, jonah.id, "Krebs cycle", "").await.unwrap().unwrap();
    let input = WorkItemInput::new("Revise mitosis".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, my_todo.id, jonah.id, &input).await.unwrap().unwrap();
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();

    // Listed for jonah only; to everyone else it isn't there.
    let titles = |list: Vec<models::space::Space>| list.into_iter().map(|space| space.title).collect::<Vec<_>>();
    assert_eq!(titles(spaces::list(&pool, board, jonah.id).await.unwrap()), ["Group todo", "My notes", "My todo"]);
    assert_eq!(titles(spaces::list(&pool, board, maya.id).await.unwrap()), ["Group todo"]);
    assert_eq!(crate::page_list(&pool, board, jonah.id).await.unwrap().len(), 1);
    assert!(crate::page_list(&pool, board, maya.id).await.unwrap().is_empty());
    assert_eq!(pages::search(&pool, board, jonah.id, "krebs", 10).await.unwrap().len(), 1);
    assert!(pages::search(&pool, board, maya.id, "krebs", 10).await.unwrap().is_empty());
    assert!(work_items::search(&pool, board, maya.id, "mitosis", 10).await.unwrap().is_empty());

    // What the API checks before reaching into a space: how they see it.
    for holder in [Holder::Space(mine.id), Holder::Page(page), Holder::WorkItem(number)] {
        assert_eq!(spaces::sight(&pool, board, holder, jonah.id).await.unwrap(), Sight::Own);
        assert_eq!(spaces::sight(&pool, board, holder, maya.id).await.unwrap(), Sight::Hidden);
    }
    assert_eq!(spaces::sight(&pool, board, Holder::Space(shared.id), maya.id).await.unwrap(), Sight::Shared);

    // Nobody hears about work on a private todo board.
    inbox::notify_members(&pool, board, models::inbox::NoticeKind::WorkItem, jonah.id, Some(item.id)).await.unwrap();
    assert!(inbox::notices(&pool, maya.id, 10).await.unwrap().iter().all(|notice| notice.work_item.is_none()));
    // (Its trash is theirs too: see each kind's `trash` tests.)

    // Deleting the account deletes their private spaces, nothing else.
    assert!(users::delete(&pool, jonah.id).await.unwrap());
    assert!(spaces::find(&pool, board, mine.id).await.unwrap().is_none());
    assert!(spaces::find(&pool, board, shared.id).await.unwrap().is_some());
}

#[sqlx::test]
async fn only_the_creator_makes_a_space_private_and_shares_it_again(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Biology study group").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());
    let wiki = spaces::create(&pool, board, SpaceKind::Wiki, "Handbook", None, maya.id, false).await.unwrap();
    let todo = spaces::create(&pool, board, SpaceKind::Todo, "Todo", None, maya.id, false).await.unwrap();
    let input = WorkItemInput::new("Lab report".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, todo.id, maya.id, &input).await.unwrap().unwrap();
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    inbox::notify_members(&pool, board, models::inbox::NoticeKind::WorkItem, maya.id, Some(item.id)).await.unwrap();
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap().iter().any(|notice| notice.work_item.is_some()));

    // Not jonah's to hide.
    assert!(!spaces::set_private(&pool, board, todo.id, jonah.id, true).await.unwrap());
    // Maya's: private, and jonah's notice about it goes.
    assert!(spaces::set_private(&pool, board, todo.id, maya.id, true).await.unwrap());
    assert!(!spaces::set_private(&pool, board, todo.id, maya.id, true).await.unwrap(), "already");
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap().iter().all(|notice| notice.work_item.is_none()));
    // Only she can share it again.
    assert!(!spaces::set_private(&pool, board, todo.id, jonah.id, false).await.unwrap());
    assert!(spaces::set_private(&pool, board, todo.id, maya.id, false).await.unwrap());
    assert_eq!(spaces::list(&pool, board, jonah.id).await.unwrap().len(), 2);

    // A public wiki stops being public when it goes private, and a private
    // one can't be published.
    assert!(spaces::set_public(&pool, board, wiki.id, true).await.unwrap());
    assert!(spaces::set_private(&pool, board, wiki.id, maya.id, true).await.unwrap());
    let (found, _) = spaces::find(&pool, board, wiki.id).await.unwrap().unwrap();
    assert!(found.private && !found.is_public);
    assert!(!spaces::set_public(&pool, board, wiki.id, true).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki.id).await.unwrap().is_none());
}
