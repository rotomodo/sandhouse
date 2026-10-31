//! `db::items`: what links point at, who sees them from where, finding
//! things to link to, and `item_links` kept by its triggers.

use backend::db::{boards, diagrams, items, pages};
use models::{
    diagram::DiagramDoc,
    item::{ItemKind, ItemRef},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{trash::new_space, user};

fn page(id: Uuid) -> ItemRef {
    ItemRef::new(ItemKind::Page, id)
}

async fn new_page(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> Uuid {
    pages::create(pool, board, space, None, by, title).await.unwrap().unwrap()
}

/// What `source` shows for each of `targets`: their titles, or `None`.
async fn shown(pool: &PgPool, source: ItemRef, targets: &[ItemRef]) -> Vec<Option<String>> {
    let source = items::find(pool, source).await.unwrap().expect("source exists");
    let linked = items::resolve(pool, &source, targets).await.unwrap();
    assert_eq!(linked.iter().map(|linked| linked.item).collect::<Vec<_>>(), targets);
    linked.into_iter().map(|linked| linked.target.map(|target| target.title)).collect()
}

async fn make_public(pool: &PgPool, space: Uuid) {
    sqlx::query("UPDATE spaces SET is_public = true WHERE id = $1").bind(space).execute(pool).await.unwrap();
}

#[sqlx::test]
async fn links_show_only_what_everyone_reading_can_see(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let ray = user(&pool, "ray").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let other = boards::create(&pool, fred.id, "Zine").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let freds = new_space(&pool, board, SpaceKind::Pages, fred.id, true).await;
    let rays = new_space(&pool, board, SpaceKind::Pages, ray.id, true).await;
    let wiki = new_space(&pool, board, SpaceKind::Wiki, fred.id, false).await;
    make_public(&pool, wiki).await;
    let elsewhere = new_space(&pool, other, SpaceKind::Pages, fred.id, false).await;

    let plan = page(new_page(&pool, board, team, fred.id, "Plan").await);
    let note = page(new_page(&pool, board, freds, fred.id, "Fred's note").await);
    let secret = page(new_page(&pool, board, rays, ray.id, "Ray's note").await);
    let guide = page(new_page(&pool, board, wiki, fred.id, "Guide").await);
    let zine = page(new_page(&pool, other, elsewhere, fred.id, "Zine plan").await);
    let doodle = diagrams::create(&pool, board, new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await, fred.id, "Map", &DiagramDoc::default())
        .await
        .unwrap()
        .unwrap();
    let map = ItemRef::new(ItemKind::Diagram, doodle);
    let all = [plan, note, secret, guide, zine, map];
    let titles = |names: [Option<&str>; 6]| names.map(|name| name.map(str::to_owned)).to_vec();

    // A team page: the board's and anything public.
    assert_eq!(shown(&pool, plan, &all).await, titles([Some("Plan"), None, None, Some("Guide"), None, Some("Map")]));
    // Fred's private note: his own private things too, never Ray's.
    assert_eq!(shown(&pool, note, &all).await, titles([Some("Plan"), Some("Fred's note"), None, Some("Guide"), None, Some("Map")]));
    // A public wiki page: only what's public.
    assert_eq!(shown(&pool, guide, &all).await, titles([None, None, None, Some("Guide"), None, None]));

    // Made private later, the team page stops showing from the team.
    sqlx::query("UPDATE spaces SET private_to = $2 WHERE id = $1").bind(team).bind(fred.id).execute(&pool).await.unwrap();
    assert_eq!(shown(&pool, map, &[plan]).await, [None]);
    // A wrong kind finds nothing, nor does something that isn't there.
    assert_eq!(shown(&pool, note, &[ItemRef::new(ItemKind::Deck, plan.id), page(Uuid::new_v4())]).await, [None, None]);
}

#[sqlx::test]
async fn whats_in_the_trash_shows_as_gone(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let plan = page(new_page(&pool, board, team, fred.id, "Plan").await);
    let old = page(new_page(&pool, board, team, fred.id, "Old plan").await);

    assert_eq!(shown(&pool, plan, &[old]).await, [Some("Old plan".to_owned())]);
    assert!(pages::trash(&pool, board, old.id, fred.id).await.unwrap());
    assert_eq!(shown(&pool, plan, &[old]).await, [None]);
    assert!(pages::restore(&pool, board, old.id).await.unwrap());
    assert_eq!(shown(&pool, plan, &[old]).await, [Some("Old plan".to_owned())]);
}

#[sqlx::test]
async fn the_picker_finds_only_what_the_source_may_link_to(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let ray = user(&pool, "ray").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let freds = new_space(&pool, board, SpaceKind::Pages, fred.id, true).await;
    let rays = new_space(&pool, board, SpaceKind::Pages, ray.id, true).await;
    let plan = page(new_page(&pool, board, team, fred.id, "Launch plan").await);
    new_page(&pool, board, team, fred.id, "Plans, older").await;
    new_page(&pool, board, freds, fred.id, "Plan B").await;
    new_page(&pool, board, rays, ray.id, "Plan C").await;
    let trashed = new_page(&pool, board, team, fred.id, "Plan D").await;
    assert!(pages::trash(&pool, board, trashed, fred.id).await.unwrap());
    let note = page(new_page(&pool, board, freds, fred.id, "Scratch").await);

    let titles = |found: Vec<models::item::LinkTarget>| found.into_iter().map(|target| target.title).collect::<Vec<_>>();
    let from = |item| {
        let pool = pool.clone();
        async move { items::find(&pool, item).await.unwrap().unwrap() }
    };

    // From the team page: the team's, titles starting with it first, and
    // never itself.
    let found = items::search(&pool, &from(plan).await, "plan", 12).await.unwrap();
    assert_eq!(titles(found), ["Plans, older"]);
    // From Fred's private note: his private ones too, but not Ray's.
    let mut found = titles(items::search(&pool, &from(note).await, "plan", 12).await.unwrap());
    found.sort();
    assert_eq!(found, ["Launch plan", "Plan B", "Plans, older"]);
    // Nothing typed: the latest, as many as asked for.
    assert_eq!(items::search(&pool, &from(note).await, "", 2).await.unwrap().len(), 2);
    // LIKE's wildcards are taken as they are.
    assert!(items::search(&pool, &from(plan).await, "%", 12).await.unwrap().is_empty());
}

#[sqlx::test]
async fn item_links_follow_the_text_and_go_with_what_they_link(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let plan = new_page(&pool, board, team, fred.id, "Plan").await;
    let (a, b) = (page(new_page(&pool, board, team, fred.id, "A").await), page(new_page(&pool, board, team, fred.id, "B").await));

    let mut body = format!("See {} and ![the map]({}) and {} again.", a.markdown(), b.href(), a.markdown());
    body.push_str("\n\n[bad](item:page/not-an-id) [web](https://example.com)");
    assert!(pages::save(&pool, board, plan, fred.id, "Plan", &body).await.unwrap());
    let mut links = items::links_from(&pool, plan).await.unwrap();
    links.sort_by_key(|(item, _)| item.id == b.id);
    assert_eq!(links, [(a, false), (b, true)]);

    // Rewritten: only what it says now.
    assert!(pages::save(&pool, board, plan, fred.id, "Plan", &b.markdown()).await.unwrap());
    assert_eq!(items::links_from(&pool, plan).await.unwrap(), [(b, false)]);

    // Deleted for good, a target takes its links along.
    assert!(pages::trash(&pool, board, b.id, fred.id).await.unwrap());
    assert!(pages::delete(&pool, board, b.id).await.unwrap());
    assert!(items::links_from(&pool, plan).await.unwrap().is_empty());
}
