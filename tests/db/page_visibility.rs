//! Who sees a page, when it's fewer than see its space (`models::page::
//! PageLimit`, `actions::pages::set_visibility`): the side panel, search,
//! opening it, pages under it, the public wiki and links all leave a page
//! out for those it's limited from; only levels below what's above it may
//! be picked, and only by those who may.

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards, items, pages, sitemap, spaces},
};
use models::{
    board::{Role, RoleRef},
    item::{Audience, ItemKind, ItemRef},
    space::{SpaceKind, Visibility},
    user::User,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    notes, space_of, user,
};

/// A board by maya, with priya a collaborator and vic a viewer.
async fn board(pool: &PgPool) -> (Uuid, User, User, User) {
    let maya = user(pool, "maya").await;
    let priya = user(pool, "priya").await;
    let vic = user(pool, "vic").await;
    let board = board_with(pool, maya.id, &[priya.id, vic.id]).await;
    assert!(boards::set_role(pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    (board, maya, priya, vic)
}

async fn seen(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<String> {
    pages::list(pool, board, viewer).await.unwrap().into_iter().map(|page| page.title).collect()
}

fn invalid<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(message)) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

fn not_found<T: std::fmt::Debug>(result: Result<T, ActionError>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "expected NotFound, got {result:?}");
}

#[sqlx::test]
async fn limited_pages_and_those_inside_them_are_hidden_from_everyone_else(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let space = notes(&pool, board).await;
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let plans = actions::pages::create(&as_maya, board, space, None, "Plans", "The big one.").await.unwrap();
    let inside = actions::pages::create(&as_maya, board, space, Some(plans), "Secret plans", "").await.unwrap();

    // Only maya.
    assert_eq!(
        actions::pages::set_visibility(&as_maya, board, plans, Some(Visibility::Private)).await.unwrap(),
        Some(Visibility::Private)
    );
    assert_eq!(seen(&pool, board, maya.id).await, ["Plans", "Secret plans"]);
    assert!(seen(&pool, board, priya.id).await.is_empty(), "nor the page inside it");
    let as_priya = Actor::app(&state, &signed_in(priya.clone()));
    not_found(actions::pages::visibility(&as_priya, board, plans).await);
    not_found(actions::pages::visibility(&as_priya, board, inside).await);
    not_found(actions::pages::create(&as_priya, board, space, Some(plans), "Sneaky", "").await);
    assert!(pages::search(&pool, board, priya.id, "plans", 10).await.unwrap().is_empty());
    assert_eq!(pages::search(&pool, board, maya.id, "plans", 10).await.unwrap().len(), 2);
    assert_eq!(spaces::sight(&pool, board, spaces::Holder::Page(inside), priya.id).await.unwrap(), spaces::Sight::Hidden);

    // Chosen people: maya (always) and priya, not vic.
    let to = Visibility::Members(vec![priya.id]);
    let saved = actions::pages::set_visibility(&as_maya, board, plans, Some(to)).await.unwrap();
    assert_eq!(saved, Some(Visibility::Members({
        let mut both = vec![maya.id, priya.id];
        both.sort();
        both
    })));
    assert_eq!(seen(&pool, board, priya.id).await, ["Plans", "Secret plans"]);
    assert!(seen(&pool, board, vic.id).await.is_empty());

    // Inside it, only fewer of them: vic can't be chosen there.
    let message = invalid(actions::pages::set_visibility(&as_maya, board, inside, Some(Visibility::Members(vec![vic.id]))).await);
    assert!(message.contains("can see what the page is in"), "{message}");
    let found = actions::pages::visibility(&as_maya, board, inside).await.unwrap();
    assert!(matches!(found.above, Visibility::Members(_)));
    assert_eq!(found.own, None);

    // Taken away: everyone again.
    actions::pages::set_visibility(&as_maya, board, plans, None).await.unwrap();
    assert_eq!(seen(&pool, board, vic.id).await, ["Plans", "Secret plans"]);
}

#[sqlx::test]
async fn only_levels_below_whats_above_and_only_by_those_who_may(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, vic) = board(&pool).await;
    let space = notes(&pool, board).await;
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let as_priya = Actor::app(&state, &signed_in(priya.clone()));
    let plans = actions::pages::create(&as_maya, board, space, None, "Plans", "").await.unwrap();
    let ideas = actions::pages::create(&as_priya, board, space, None, "Ideas", "").await.unwrap();

    // Not public, in a space that isn't: there's nothing to keep it off.
    let message = invalid(actions::pages::set_visibility(&as_maya, board, plans, Some(Visibility::Board)).await);
    assert!(message.contains("only to fewer"), "{message}");
    invalid(actions::pages::set_visibility(&as_maya, board, plans, Some(Visibility::Public)).await);

    // Nobody but its creator makes a page theirs alone; a viewer changes
    // nothing. A collaborator (who manages spaces) may choose people on
    // someone else's page, but its creator stays on the list.
    forbidden(actions::pages::set_visibility(&as_priya, board, plans, Some(Visibility::Private)).await);
    forbidden(actions::pages::set_visibility(&as_maya, board, ideas, Some(Visibility::Private)).await);
    let as_vic = Actor::app(&state, &signed_in(vic.clone()));
    forbidden(actions::pages::set_visibility(&as_vic, board, plans, Some(Visibility::Members(vec![]))).await);
    let saved = actions::pages::set_visibility(&as_priya, board, plans, Some(Visibility::Members(vec![]))).await.unwrap();
    assert!(matches!(saved, Some(Visibility::Members(list)) if list.contains(&maya.id) && list.contains(&priya.id)));
    actions::pages::set_visibility(&as_priya, board, ideas, Some(Visibility::Private)).await.unwrap();
    assert!(seen(&pool, board, maya.id).await.iter().all(|title| title != "Ideas"));
    actions::pages::set_visibility(&as_priya, board, ideas, None).await.unwrap();
    actions::pages::set_visibility(&as_maya, board, plans, None).await.unwrap();

    // Under a page only one person sees, nothing's below it.
    actions::pages::set_visibility(&as_maya, board, plans, Some(Visibility::Private)).await.unwrap();
    let inside = actions::pages::create(&as_maya, board, space, Some(plans), "Mine too", "").await.unwrap();
    let found = actions::pages::visibility(&as_maya, board, inside).await.unwrap();
    assert!(found.choices().is_empty());
    invalid(actions::pages::set_visibility(&as_maya, board, inside, Some(Visibility::Private)).await);

    // Nor in a private space.
    let mine = actions::spaces::create(&as_maya, board, SpaceKind::Pages, "Mine", None, true).await.unwrap();
    let page = actions::pages::create(&as_maya, board, mine.id, None, "Diary", "").await.unwrap();
    invalid(actions::pages::set_visibility(&as_maya, board, page, Some(Visibility::Private)).await);
}

#[sqlx::test]
async fn pages_kept_off_a_public_wiki_are_only_the_boards(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, _) = board(&pool).await;
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let guide = actions::pages::create(&as_maya, board, wiki, None, "Guide", "Read me.").await.unwrap();
    let draft = actions::pages::create(&as_maya, board, wiki, None, "Draft", "Not yet.").await.unwrap();
    let under = actions::pages::create(&as_maya, board, wiki, Some(draft), "Draft notes", "").await.unwrap();

    actions::pages::set_visibility(&as_maya, board, draft, Some(Visibility::Board)).await.unwrap();
    let public = spaces::public_wiki(&pool, wiki).await.unwrap().unwrap();
    let titles: Vec<&str> = public.pages.iter().map(|page| page.title.as_str()).collect();
    assert!(titles.contains(&"Guide"));
    assert!(!titles.contains(&"Draft") && !titles.contains(&"Draft notes"), "{titles:?}");
    assert!(pages::in_space(&pool, wiki, None).await.unwrap().iter().all(|page| page.id != draft && page.id != under));
    let listed: Vec<Uuid> = sitemap::public(&pool).await.unwrap().wiki_pages.into_iter().map(|(_, page, _)| page).collect();
    assert!(listed.contains(&guide) && !listed.contains(&draft) && !listed.contains(&under));
    // The board still sees it.
    assert_eq!(pages::in_space(&pool, wiki, Some(priya.id)).await.unwrap().len(), pages::in_space(&pool, wiki, Some(maya.id)).await.unwrap().len());

    // Links to it are the board's: never public.
    let found = items::find(&pool, ItemRef::new(ItemKind::Page, under)).await.unwrap().unwrap();
    assert_eq!(found.audience, Audience::Board(board));
    assert!(!found.target.public);
    let found = items::find(&pool, ItemRef::new(ItemKind::Page, guide)).await.unwrap().unwrap();
    assert_eq!(found.audience, Audience::Public);
}

#[sqlx::test]
async fn links_and_copies_leave_out_what_you_cant_see(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, _) = board(&pool).await;
    let space = notes(&pool, board).await;
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let as_priya = Actor::app(&state, &signed_in(priya.clone()));
    let levels = actions::pages::create(&as_maya, board, space, None, "Levels", "").await.unwrap();
    let secret = actions::pages::create(&as_maya, board, space, Some(levels), "Secret level", "").await.unwrap();
    actions::pages::set_visibility(&as_maya, board, secret, Some(Visibility::Private)).await.unwrap();

    // A link to it from a page everyone sees shows nothing.
    let source = items::find(&pool, ItemRef::new(ItemKind::Page, levels)).await.unwrap().unwrap();
    let linked = items::resolve(&pool, &source, &[ItemRef::new(ItemKind::Page, secret)], &[]).await.unwrap();
    assert!(linked[0].target.is_none());
    let found = items::find(&pool, ItemRef::new(ItemKind::Page, secret)).await.unwrap().unwrap();
    assert_eq!(found.audience, Audience::Private { board, owner: maya.id });

    // Copies: priya's leaves it out; maya's keeps it, still hers alone.
    let theirs = actions::pages::duplicate(&as_priya, board, levels).await.unwrap();
    let mine = actions::pages::duplicate(&as_maya, board, levels).await.unwrap();
    let all = pages::list(&pool, board, maya.id).await.unwrap();
    assert_eq!(all.iter().filter(|page| page.parent_id == Some(theirs)).count(), 0);
    let copied = all.iter().find(|page| page.parent_id == Some(mine)).expect("maya's copy has it");
    assert_eq!(copied.limit, Some(models::page::PageLimit::Private));
    assert!(pages::list(&pool, board, priya.id).await.unwrap().iter().all(|page| page.parent_id != Some(mine)));

    // Trash lists only what you see.
    actions::pages::trash(&as_maya, board, secret).await.unwrap();
    assert!(db::pages::trashed(&pool, board, priya.id).await.unwrap().iter().all(|page| page.id != secret));
    assert!(db::pages::trashed(&pool, board, maya.id).await.unwrap().iter().any(|page| page.id == secret));
}

#[sqlx::test]
async fn templates_keep_the_limits_inside_them_but_not_their_own(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, priya, _) = board(&pool).await;
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let as_priya = Actor::app(&state, &signed_in(priya.clone()));
    // A template kept off the public wiki, with a page inside only maya sees.
    let template = actions::pages::create(&as_maya, board, wiki, None, "Release notes", "").await.unwrap();
    let notes = actions::pages::create(&as_maya, board, wiki, Some(template), "Internal notes", "").await.unwrap();
    actions::pages::set_visibility(&as_maya, board, template, Some(Visibility::Board)).await.unwrap();
    actions::pages::set_visibility(&as_maya, board, notes, Some(Visibility::Private)).await.unwrap();

    let made = actions::pages::create_from_template(&as_maya, board, template, wiki, None, None).await.unwrap();
    let all = pages::list(&pool, board, maya.id).await.unwrap();
    assert_eq!(all.iter().find(|page| page.id == made).unwrap().limit, None, "the new page is public, as the wiki is");
    let inside = all.iter().find(|page| page.parent_id == Some(made)).expect("maya's copy has her page");
    assert_eq!(inside.limit, Some(models::page::PageLimit::Private));

    // priya's copy leaves out what she can't see, and nothing goes under a
    // page she can't see.
    let hers = actions::pages::create_from_template(&as_priya, board, template, wiki, None, None).await.unwrap();
    assert!(pages::list(&pool, board, maya.id).await.unwrap().iter().all(|page| page.parent_id != Some(hers)));
    not_found(actions::pages::create_from_template(&as_priya, board, template, wiki, Some(inside.id), None).await);
}
