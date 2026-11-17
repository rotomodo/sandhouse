//! `db::items`: what links point at, who sees them from where, finding
//! things to link to, and `item_links` kept by its triggers.

use backend::{
    actions::Actor,
    db::{boards, items, pages, space_docs, spaces, study, work_items},
};
use models::{
    diagram::{DIAGRAM, DiagramDoc, Shape, ShapeKind},
    item::{Audience, HiddenLinks, ItemKind, ItemRef, Preview},
    page::PAGE,
    slides::{Slide, SlideDoc, SlideLayout},
    space::SpaceKind,
    study::CardInput,
    work_item::{Priority, WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{signed_in, state as actions_state},
    presentations::new_presentation,
    study::new_deck,
    statements,
    trash::new_space,
    user,
};

fn page(id: Uuid) -> ItemRef {
    ItemRef::new(ItemKind::Page, id)
}

async fn new_page(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> Uuid {
    pages::create(pool, board, space, None, by, title, "").await.unwrap().unwrap()
}

/// What `source` shows for each of `targets`: their titles, or `None`.
async fn shown(pool: &PgPool, source: ItemRef, targets: &[ItemRef]) -> Vec<Option<String>> {
    let source = items::find(pool, source).await.unwrap().expect("source exists");
    let linked = items::resolve(pool, &source, targets, &[]).await.unwrap();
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
    let doodle = crate::diagrams::new_diagram(
        &pool,
        board,
        new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await,
        fred.id,
        "Map",
        &DiagramDoc::default(),
    )
    .await;
    let map = ItemRef::new(ItemKind::Diagram, doodle);
    let all = [plan, note, secret, guide, zine, map];
    let titles = |names: [Option<&str>; 6]| names.map(|name| name.map(str::to_owned)).to_vec();

    // A team page: the board's and anything public.
    assert_eq!(shown(&pool, plan, &all).await, titles([Some("Plan"), None, None, Some("Guide"), None, Some("Map")]));
    // Fred's private note: his own private things too, never Ray's.
    assert_eq!(
        shown(&pool, note, &all).await,
        titles([Some("Plan"), Some("Fred's note"), None, Some("Guide"), None, Some("Map")])
    );
    // A public wiki page: only what's public.
    assert_eq!(shown(&pool, guide, &all).await, titles([None, None, None, Some("Guide"), None, None]));

    // Made private later, the team page stops showing from the team.
    sqlx::query("UPDATE spaces SET private_to = $2 WHERE id = $1")
        .bind(team)
        .bind(fred.id)
        .execute(&pool)
        .await
        .unwrap();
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
    assert!(space_docs::trash(&pool, board, old.id, &PAGE, fred.id).await.unwrap());
    assert_eq!(shown(&pool, plan, &[old]).await, [None]);
    assert!(space_docs::restore(&pool, board, old.id, &PAGE).await.unwrap());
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
    assert!(space_docs::trash(&pool, board, trashed, &PAGE, fred.id).await.unwrap());
    let note = page(new_page(&pool, board, freds, fred.id, "Scratch").await);

    let titles =
        |found: Vec<models::item::LinkTarget>| found.into_iter().map(|target| target.title).collect::<Vec<_>>();
    let from = |item| {
        let pool = pool.clone();
        async move { items::find(&pool, item).await.unwrap().unwrap() }
    };

    // From the team page: the team's, titles starting with it first, and
    // never itself.
    let found = items::search(&pool, &from(plan).await, fred.id, "plan", 12).await.unwrap();
    assert_eq!(titles(found), ["Plans, older"]);
    // From Fred's private note: his private ones too, but not Ray's.
    let mut found = titles(items::search(&pool, &from(note).await, fred.id, "plan", 12).await.unwrap());
    found.sort();
    assert_eq!(found, ["Launch plan", "Plan B", "Plans, older"]);
    // Nothing typed: the latest, as many as asked for.
    assert_eq!(items::search(&pool, &from(note).await, fred.id, "", 2).await.unwrap().len(), 2);
    // LIKE's wildcards are taken as they are.
    assert!(items::search(&pool, &from(plan).await, fred.id, "%", 12).await.unwrap().is_empty());
}

#[sqlx::test]
async fn item_links_follow_the_text_and_go_with_what_they_link(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let plan = new_page(&pool, board, team, fred.id, "Plan").await;
    let (a, b) = (
        page(new_page(&pool, board, team, fred.id, "A").await),
        page(new_page(&pool, board, team, fred.id, "B").await),
    );

    let mut body = format!("See {} and ![the map]({}) and {} again.", a.markdown(), b.href(), a.markdown());
    body.push_str("\n\n[bad](item:page/not-an-id) [web](https://example.com)");
    assert!(crate::save_page(&pool, board, plan, fred.id, "Plan", &body).await.unwrap());
    let mut links = items::links_from(&pool, plan).await.unwrap();
    links.sort_by_key(|(item, _)| item.id == b.id);
    assert_eq!(links, [(a, false), (b, true)]);

    // Rewritten: only what it says now.
    assert!(crate::save_page(&pool, board, plan, fred.id, "Plan", &b.markdown()).await.unwrap());
    assert_eq!(items::links_from(&pool, plan).await.unwrap(), [(b, false)]);

    // Deleted for good, a target takes its links along.
    assert!(space_docs::trash(&pool, board, b.id, &PAGE, fred.id).await.unwrap());
    assert!(space_docs::delete(&pool, board, b.id, &PAGE).await.unwrap());
    assert!(items::links_from(&pool, plan).await.unwrap().is_empty());
}

async fn new_diagram(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> ItemRef {
    let doc = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Rect, 0.0, 0.0, 120.0, 60.0)], ..DiagramDoc::default() };
    ItemRef::new(ItemKind::Diagram, crate::diagrams::new_diagram(pool, board, space, by, title, &doc).await)
}

fn card(front: &str, back: &str) -> CardInput {
    CardInput::text(front, back)
}

#[sqlx::test]
async fn embeds_come_with_what_they_show(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let freds = new_space(&pool, board, SpaceKind::Pages, fred.id, true).await;
    let plan = new_page(&pool, board, team, fred.id, "Plan").await;
    let intro = new_page(&pool, board, team, fred.id, "Intro").await;
    assert!(crate::save_page(&pool, board, intro, fred.id, "Intro", "# Hello\n\nThe **first** words.").await.unwrap());
    let map =
        new_diagram(&pool, board, new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await, fred.id, "Map")
            .await;
    let study_space = new_space(&pool, board, SpaceKind::Study, fred.id, false).await;
    let state = actions_state(&pool);
    let app = Actor::app(&state, &signed_in(fred.clone()));
    let deck = crate::study::app::create_deck(
        &app,
        board,
        study_space,
        "Words",
        "Spanish",
        &[card("hola", "hello"), card("adiós", "bye")],
    )
    .await
    .unwrap();
    let deck = ItemRef::new(ItemKind::Deck, deck);
    let talk_space = new_space(&pool, board, SpaceKind::Slides, fred.id, false).await;
    let doc = SlideDoc {
        slides: vec![Slide::new(SlideLayout::Title), Slide::new(SlideLayout::Content)],
        ..SlideDoc::default()
    };
    let talk = ItemRef::new(ItemKind::Slides, new_presentation(&pool, board, talk_space, fred.id, "Talk", &doc).await);
    let secret = page(new_page(&pool, board, freds, fred.id, "Secret").await);

    let source = items::find(&pool, page(plan)).await.unwrap().unwrap();
    let all = [page(intro), map, deck, talk, secret];
    let linked = items::resolve(&pool, &source, &all, &all).await.unwrap();
    let previews: Vec<Option<Preview>> = linked.into_iter().map(|linked| linked.preview).collect();
    assert_eq!(previews[0], Some(Preview::Page { excerpt: "Hello The first words.".into() }));
    assert!(matches!(&previews[1], Some(Preview::Diagram { doc }) if doc.shapes.len() == 1));
    assert_eq!(previews[2], Some(Preview::Deck { description: "Spanish".into(), cards: 2 }));
    assert!(matches!(&previews[3], Some(Preview::Slides { slides: 2, first: Some(_), .. })));
    // What isn't to be shown shows nothing of itself.
    assert_eq!(previews[4], None);
    // Only embeds get previews.
    let linked = items::resolve(&pool, &source, &all, &[]).await.unwrap();
    assert!(linked.iter().all(|linked| linked.preview.is_none()));
}

async fn new_work_item(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, input: &WorkItemInput) -> ItemRef {
    let number = work_items::create(pool, board, space, by, input).await.unwrap().unwrap();
    ItemRef::new(ItemKind::WorkItem, work_items::find(pool, board, number).await.unwrap().unwrap().id)
}

#[sqlx::test]
async fn work_items_embed_with_their_state_and_whos_on_them(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let plan =
        new_page(&pool, board, new_space(&pool, board, SpaceKind::Pages, fred.id, false).await, fred.id, "Plan").await;
    let todo = new_space(&pool, board, SpaceKind::Todo, fred.id, false).await;
    let taken = WorkItemInput {
        priority: Priority::High,
        assignee_id: Some(fred.id),
        ..WorkItemInput::new("Title screen".into(), WorkItemState::InProgress)
    };
    let taken = new_work_item(&pool, board, todo, fred.id, &taken).await;
    let open =
        new_work_item(&pool, board, todo, fred.id, &WorkItemInput::new("Level 1".into(), WorkItemState::Todo)).await;

    let source = items::find(&pool, page(plan)).await.unwrap().unwrap();
    let all = [taken, open];
    let linked = items::resolve(&pool, &source, &all, &all).await.unwrap();
    let previews: Vec<Option<Preview>> = linked.into_iter().map(|linked| linked.preview).collect();
    assert_eq!(
        previews,
        [
            Some(Preview::WorkItem {
                state: WorkItemState::InProgress,
                priority: Priority::High,
                assignee: Some("fred".into())
            }),
            Some(Preview::WorkItem { state: WorkItemState::Todo, priority: Priority::None, assignee: None }),
        ]
    );
}

#[sqlx::test]
async fn public_things_on_your_other_boards_can_be_found(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let ray = user(&pool, "ray").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let other = boards::create(&pool, fred.id, "Zine").await.unwrap();
    let rays = boards::create(&pool, ray.id, "Ray's").await.unwrap();
    let wiki = new_space(&pool, board, SpaceKind::Wiki, fred.id, false).await;
    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    let guide = page(new_page(&pool, board, wiki, fred.id, "Guide").await);
    let public_maps = new_space(&pool, other, SpaceKind::Diagram, fred.id, false).await;
    assert!(spaces::set_public(&pool, other, public_maps, true).await.unwrap());
    new_diagram(&pool, other, public_maps, fred.id, "Map of the zine").await;
    new_diagram(
        &pool,
        other,
        new_space(&pool, other, SpaceKind::Diagram, fred.id, false).await,
        fred.id,
        "Map, members only",
    )
    .await;
    let ray_maps = new_space(&pool, rays, SpaceKind::Diagram, ray.id, false).await;
    assert!(spaces::set_public(&pool, rays, ray_maps, true).await.unwrap());
    new_diagram(&pool, rays, ray_maps, ray.id, "Map Ray made").await;

    // From a public wiki page: the public map on Fred's other board, with
    // its board's name; not the members-only one, nor Ray's board's.
    let source = items::find(&pool, guide).await.unwrap().unwrap();
    let found = items::search(&pool, &source, fred.id, "map", 12).await.unwrap();
    let found: Vec<_> = found.into_iter().map(|target| (target.title, target.board_name)).collect();
    assert_eq!(found, [("Map of the zine".to_owned(), Some("Zine".to_owned()))]);
}

#[sqlx::test]
async fn changing_who_sees_a_space_says_what_it_hides(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let other = boards::create(&pool, fred.id, "Zine").await.unwrap();
    let maps = new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await;
    assert!(spaces::set_public(&pool, board, maps, true).await.unwrap());
    let map = new_diagram(&pool, board, maps, fred.id, "Map").await;
    let wiki = new_space(&pool, board, SpaceKind::Wiki, fred.id, false).await;
    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let zine_wiki = new_space(&pool, other, SpaceKind::Wiki, fred.id, false).await;
    assert!(spaces::set_public(&pool, other, zine_wiki, true).await.unwrap());
    for (board, space, title) in [(board, wiki, "Guide"), (board, team, "Plan"), (other, zine_wiki, "Zine guide")] {
        let id = new_page(&pool, board, space, fred.id, title).await;
        assert!(crate::save_page(&pool, board, id, fred.id, title, &map.embed_markdown()).await.unwrap());
    }

    // Unpublished: the public pages lose it, here and elsewhere; the team's
    // page doesn't.
    assert_eq!(
        items::hidden_by(&pool, board, maps, &Audience::Board(board)).await.unwrap(),
        HiddenLinks { here: 1, elsewhere: 1 }
    );
    // Made private: the team's page too.
    let private = Audience::Private { board, owner: fred.id };
    assert_eq!(items::hidden_by(&pool, board, maps, &private).await.unwrap(), HiddenLinks { here: 2, elsewhere: 1 });
    // Already members only, unpublishing again hides nothing more.
    assert!(spaces::set_public(&pool, board, maps, false).await.unwrap());
    assert_eq!(items::hidden_by(&pool, board, maps, &Audience::Board(board)).await.unwrap(), HiddenLinks::default());
}

#[sqlx::test]
async fn diagrams_slides_and_study_spaces_can_be_public(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let maps = new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await;
    let map = new_diagram(&pool, board, maps, fred.id, "Map").await;
    let talks = new_space(&pool, board, SpaceKind::Slides, fred.id, false).await;
    let talk = new_presentation(&pool, board, talks, fred.id, "Talk", &SlideDoc::starter()).await;
    let words = new_space(&pool, board, SpaceKind::Study, fred.id, false).await;
    let deck = new_deck(&pool, board, words, fred.id, "Words", &[card("hola", "hello")]).await;
    let note = new_page(&pool, board, words, fred.id, "Grammar").await;

    // Members only: nothing for anyone.
    assert!(items::public_diagram(&pool, map.id).await.unwrap().is_none());
    assert!(items::public_presentation(&pool, talk).await.unwrap().is_none());
    assert!(items::public_deck(&pool, deck).await.unwrap().is_none());
    assert!(spaces::public_wiki(&pool, maps).await.unwrap().is_none());

    for space in [maps, talks, words] {
        assert!(spaces::set_public(&pool, board, space, true).await.unwrap());
    }
    let found = items::public_diagram(&pool, map.id).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.place.board_name.as_str()), ("Map", "SandHouse"));
    assert_eq!(items::public_presentation(&pool, talk).await.unwrap().unwrap().content.slides.len(), 1);
    let found = items::public_deck(&pool, deck).await.unwrap().unwrap();
    assert_eq!(found.content.cards.len(), 1);
    assert!(found.content.cards[0].progress.is_none());
    // Each space's own page lists what's in it, and a study space its notes.
    let listed = spaces::public_wiki(&pool, maps).await.unwrap().unwrap();
    assert_eq!(listed.items.iter().map(|item| item.item).collect::<Vec<_>>(), [map]);
    let listed = spaces::public_wiki(&pool, words).await.unwrap().unwrap();
    assert_eq!((listed.items.len(), listed.pages.iter().map(|page| page.id).collect::<Vec<_>>()), (1, vec![note]));

    // Trashed, it's gone for everyone.
    assert!(space_docs::trash(&pool, board, map.id, &DIAGRAM, fred.id).await.unwrap());
    assert!(items::public_diagram(&pool, map.id).await.unwrap().is_none());
    // Plain pages and todo boards never are public.
    let notes = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let todo = new_space(&pool, board, SpaceKind::Todo, fred.id, false).await;
    assert!(!spaces::set_public(&pool, board, notes, true).await.unwrap());
    assert!(!spaces::set_public(&pool, board, todo, true).await.unwrap());
}

#[sqlx::test]
async fn cards_and_slides_link_as_their_deck_and_presentation(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let (a, b) = (
        page(new_page(&pool, board, team, fred.id, "A").await),
        page(new_page(&pool, board, team, fred.id, "B").await),
    );
    let words = new_space(&pool, board, SpaceKind::Study, fred.id, false).await;
    let state = actions_state(&pool);
    let app = Actor::app(&state, &signed_in(fred.clone()));
    let deck = new_deck(
        &pool,
        board,
        words,
        fred.id,
        "Words",
        &[card(&a.markdown(), "back"), card("front", &b.embed_markdown())],
    )
    .await;
    let cards = crate::study::deck_file(&pool, board, deck).await.cards;
    let mut links = items::links_from(&pool, deck).await.unwrap();
    links.sort_by_key(|(item, _)| item.id == b.id);
    assert_eq!(links, [(a, false), (b, true)]);
    // A card changed or gone: the deck's links follow.
    crate::study::app::update_card(&app, board, deck, &cards[0].id, CardInput::text("plain", "back")).await.unwrap();
    crate::study::app::delete_card(&app, board, deck, &cards[1].id).await.unwrap();
    assert!(items::links_from(&pool, deck).await.unwrap().is_empty());

    let talks = new_space(&pool, board, SpaceKind::Slides, fred.id, false).await;
    let mut slide = Slide::new(SlideLayout::Content);
    slide.body = format!("See {}", a.markdown());
    let doc = SlideDoc { slides: vec![slide], ..SlideDoc::default() };
    let talk = new_presentation(&pool, board, talks, fred.id, "Talk", &doc).await;
    assert_eq!(items::links_from(&pool, talk).await.unwrap(), [(a, false)]);
}

#[sqlx::test]
async fn pictures_in_public_things_show_to_anyone(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let ray = user(&pool, "ray").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let words = new_space(&pool, board, SpaceKind::Study, fred.id, false).await;
    let (shown, unused) = (Uuid::new_v4(), Uuid::new_v4());
    for id in [shown, unused] {
        let key = backend::files::keys::picture(board, id);
        study::save_card_image(&pool, id, board, fred.id, "image/png", &key).await.unwrap();
    }
    let markdown = format!("![a cat]({})", models::study::card_image_url(shown));
    new_deck(&pool, board, words, fred.id, "Words", &[card(&markdown, "cat")]).await;

    // Members only: for members.
    assert!(study::card_image(&pool, shown, Some(fred.id)).await.unwrap().is_some());
    assert!(study::card_image(&pool, shown, Some(ray.id)).await.unwrap().is_none());
    assert!(study::card_image(&pool, shown, None).await.unwrap().is_none());
    // All at once, the same.
    let both = [shown, unused, Uuid::new_v4()];
    let ids = |found: Vec<(Uuid, String)>| {
        let mut ids: Vec<Uuid> = found.into_iter().map(|(id, _)| id).collect();
        ids.sort();
        ids
    };
    let mut members = vec![shown, unused];
    members.sort();
    assert_eq!(ids(study::card_image_objects(&pool, &both, Some(fred.id)).await.unwrap()), members);
    assert!(study::card_image_objects(&pool, &both, Some(ray.id)).await.unwrap().is_empty());
    // Public: the picture on a card shows to anyone; one on nothing doesn't.
    assert!(spaces::set_public(&pool, board, words, true).await.unwrap());
    assert!(study::card_image(&pool, shown, None).await.unwrap().is_some());
    assert!(study::card_image(&pool, shown, Some(ray.id)).await.unwrap().is_some());
    assert!(study::card_image(&pool, unused, None).await.unwrap().is_none());
    assert_eq!(ids(study::card_image_objects(&pool, &both, None).await.unwrap()), [shown]);
}

#[sqlx::test]
async fn embeds_are_a_few_queries_however_many(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let drawings = new_space(&pool, board, SpaceKind::Diagram, fred.id, false).await;
    let plan = new_page(&pool, board, team, fred.id, "Plan").await;
    let mut maps = Vec::new();
    for n in 0..20 {
        maps.push(new_diagram(&pool, board, drawings, fred.id, &format!("Map {n}")).await);
    }
    let source = items::find(&pool, page(plan)).await.unwrap().unwrap();
    // The first look at a type looks it up; not a page's round trip.
    items::resolve(&pool, &source, &maps[..2], &maps[..2]).await.unwrap();

    let (two, few) = statements(items::resolve(&pool, &source, &maps[..2], &maps[..2])).await;
    let (twenty, many) = statements(items::resolve(&pool, &source, &maps, &maps)).await;
    assert!(two.unwrap().iter().all(|linked| matches!(linked.preview, Some(Preview::Diagram { .. }))));
    assert!(twenty.unwrap().iter().all(|linked| matches!(linked.preview, Some(Preview::Diagram { .. }))));
    assert!(few > 0, "counted");
    assert_eq!(many, few, "previews' queries don't grow with the embeds");
}
