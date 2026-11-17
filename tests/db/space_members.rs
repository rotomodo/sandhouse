//! Spaces only chosen members see (`Visibility::Members`): who finds them
//! and what's in them, what links from and to them show, who may choose,
//! and what leaving the board does (`db::spaces::set_visibility`,
//! `db::spaces::sight`, `actions::spaces::set_visibility`, `db::items`).

use backend::{
    actions::{self, ActionError, Actor},
    db::{
        boards, inbox, items, pages,
        spaces::{self, Holder, Sight},
        work_items,
    },
};
use models::{
    board::{Role, RoleRef},
    inbox::NoticeKind,
    item::{Audience, HiddenLinks, ItemKind, ItemRef},
    space::{SpaceKind, Visibility},
    work_item::{WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    trash::new_space,
    user,
};

async fn new_page(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> Uuid {
    pages::create(pool, board, space, None, by, title, "").await.unwrap().unwrap()
}

fn page(id: Uuid) -> ItemRef {
    ItemRef::new(ItemKind::Page, id)
}

fn members(list: &[Uuid]) -> Visibility {
    Visibility::Members(list.to_vec())
}

#[sqlx::test]
async fn many_documents_sights_at_once_are_each_ones_sight(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;
    let shared = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    let listed = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    assert!(spaces::set_visibility(&pool, board, listed, &members(&[maya.id, jonah.id]), maya.id).await.unwrap());
    let mine = new_space(&pool, board, SpaceKind::Pages, maya.id, true).await;
    let mut docs = Vec::new();
    for space in [shared, listed, mine] {
        docs.push(new_page(&pool, board, space, maya.id, "Notes").await);
    }
    let elsewhere = board_with(&pool, maya.id, &[]).await;
    let theirs = new_space(&pool, elsewhere, SpaceKind::Pages, maya.id, true).await;
    docs.push(new_page(&pool, elsewhere, theirs, maya.id, "Not this board's").await);
    docs.push(Uuid::new_v4());

    for who in [maya.id, jonah.id, priya.id] {
        let found = spaces::doc_sights(&pool, board, &docs, who).await.unwrap();
        assert_eq!(found.len(), 3, "only this board's documents");
        for doc in &docs {
            let one = spaces::sight(&pool, board, Holder::SpaceDoc(*doc), who).await.unwrap();
            let many = found.iter().find(|(id, _)| id == doc).map_or(Sight::Shared, |(_, sight)| *sight);
            assert_eq!(many, one, "{who} on {doc}");
        }
    }
}

#[sqlx::test]
async fn only_the_chosen_members_see_a_space_and_what_is_in_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let stranger = user(&pool, "stranger").await;
    let board = board_with(&pool, maya.id, &[jonah.id, priya.id]).await;
    let space = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let input = WorkItemInput::new("Lab report".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, space, maya.id, &input).await.unwrap().unwrap();
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    inbox::notify_members(&pool, board, NoticeKind::WorkItem, maya.id, Some(item.id)).await.unwrap();

    // Maya and Jonah; someone not on the board is left off.
    assert!(
        spaces::set_visibility(&pool, board, space, &members(&[maya.id, jonah.id, stranger.id]), maya.id)
            .await
            .unwrap()
    );
    let (found, _) = spaces::find(&pool, board, space).await.unwrap().unwrap();
    let mut listed = found.members.clone().unwrap();
    listed.sort();
    let mut expected = vec![maya.id, jonah.id];
    expected.sort();
    assert_eq!(listed, expected);
    assert!(!found.private && !found.is_public);

    for (who, sees) in [(maya.id, true), (jonah.id, true), (priya.id, false)] {
        let listed = spaces::list(&pool, board, who).await.unwrap().iter().any(|it| it.id == space);
        assert_eq!(listed, sees, "{who} in the list");
        let sight = spaces::sight(&pool, board, Holder::WorkItem(number), who).await.unwrap();
        assert_eq!(sight, if sees { Sight::Listed } else { Sight::Hidden });
    }
    // Priya's notice about its work item went; new ones go to the list only.
    assert!(inbox::notices(&pool, priya.id, 10).await.unwrap().iter().all(|notice| notice.work_item.is_none()));
    inbox::notify_members(&pool, board, NoticeKind::WorkItem, maya.id, Some(item.id)).await.unwrap();
    assert!(inbox::notices(&pool, jonah.id, 10).await.unwrap().iter().any(|notice| notice.work_item.is_some()));
    assert!(inbox::notices(&pool, priya.id, 10).await.unwrap().iter().all(|notice| notice.work_item.is_none()));

    // In the trash, it's theirs to see there too.
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert!(spaces::trashed(&pool, board, jonah.id).await.unwrap().iter().any(|it| it.id == space && it.members_only));
    assert!(spaces::trashed(&pool, board, priya.id).await.unwrap().is_empty());
    assert!(spaces::restore(&pool, board, space).await.unwrap());

    // Leaving the board takes Jonah off the list.
    assert!(boards::remove(&pool, board, jonah.id).await.unwrap());
    let (found, _) = spaces::find(&pool, board, space).await.unwrap().unwrap();
    assert_eq!(found.members, Some(vec![maya.id]));

    // Back to the whole board: the list goes.
    assert!(spaces::set_visibility(&pool, board, space, &Visibility::Board, maya.id).await.unwrap());
    let (found, _) = spaces::find(&pool, board, space).await.unwrap().unwrap();
    assert_eq!(found.visibility(), Visibility::Board);
    assert_eq!(spaces::sight(&pool, board, Holder::Space(space), priya.id).await.unwrap(), Sight::Shared);
}

#[sqlx::test]
async fn hidden_docs_are_those_sight_hides(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let shared = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    let chosen = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    let private = new_space(&pool, board, SpaceKind::Pages, maya.id, true).await;
    assert!(spaces::set_visibility(&pool, board, chosen, &members(&[maya.id]), maya.id).await.unwrap());
    let docs = [
        new_page(&pool, board, shared, maya.id, "Shared").await,
        new_page(&pool, board, chosen, maya.id, "Chosen").await,
        new_page(&pool, board, private, maya.id, "Private").await,
    ];

    for who in [maya.id, jonah.id] {
        let mut hidden = spaces::hidden_docs(&pool, board, &docs, who).await.unwrap();
        hidden.sort();
        let mut expected = Vec::new();
        for doc in docs {
            if spaces::sight(&pool, board, Holder::Page(doc), who).await.unwrap() == Sight::Hidden {
                expected.push(doc);
            }
        }
        expected.sort();
        assert_eq!(hidden, expected, "{who}");
    }
    let mut jonahs = spaces::hidden_docs(&pool, board, &docs, jonah.id).await.unwrap();
    jonahs.sort();
    let mut expected = vec![docs[1], docs[2]];
    expected.sort();
    assert_eq!(jonahs, expected);
}

#[sqlx::test]
async fn links_from_and_to_a_members_space_show_only_to_those_who_see_both(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let ray = user(&pool, "ray").await;
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, fred.id, &[ray.id, maya.id]).await;
    let team = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let duo = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let trio = new_space(&pool, board, SpaceKind::Pages, fred.id, false).await;
    let mine = new_space(&pool, board, SpaceKind::Pages, fred.id, true).await;
    assert!(spaces::set_visibility(&pool, board, duo, &members(&[fred.id, ray.id]), fred.id).await.unwrap());
    assert!(spaces::set_visibility(&pool, board, trio, &members(&[fred.id, ray.id, maya.id]), fred.id).await.unwrap());
    let plan = new_page(&pool, board, team, fred.id, "Team plan").await;
    let secret = new_page(&pool, board, duo, fred.id, "Duo notes").await;
    let shared = new_page(&pool, board, trio, fred.id, "Trio notes").await;
    let diary = new_page(&pool, board, mine, fred.id, "Diary").await;

    let shown = |source: Uuid| {
        let pool = pool.clone();
        async move {
            let source = items::find(&pool, page(source)).await.unwrap().unwrap();
            let targets = [page(plan), page(secret), page(shared), page(diary)];
            let linked = items::resolve(&pool, &source, &targets, &[]).await.unwrap();
            linked.into_iter().map(|linked| linked.target.is_some()).collect::<Vec<_>>()
        }
    };
    // From the duo's notes: the board's, its own list's and a wider list's;
    // not Fred's private diary (Ray can't see it).
    assert_eq!(shown(secret).await, [true, true, true, false]);
    // From the board's page: nothing members only, nothing private.
    assert_eq!(shown(plan).await, [true, false, false, false]);
    // From the trio's: not the duo's (Maya isn't on it).
    assert_eq!(shown(shared).await, [true, false, true, false]);
    // From Fred's diary: every list he's on.
    assert_eq!(shown(diary).await, [true, true, true, true]);

    // The picker, from the duo's notes, as Ray: what the rules allow and he
    // sees.
    let source = items::find(&pool, page(secret)).await.unwrap().unwrap();
    let mut found: Vec<String> = items::search(&pool, &source, ray.id, "notes", 12)
        .await
        .unwrap()
        .into_iter()
        .map(|target| target.title)
        .collect();
    found.sort();
    assert_eq!(found, ["Trio notes"]);

    // Taking Ray off the trio's list hides it from the duo's notes.
    let now = Audience::members(board, vec![fred.id, maya.id]);
    assert!(crate::save_page(&pool, board, secret, fred.id, "Duo notes", &page(shared).markdown()).await.unwrap());
    assert_eq!(items::hidden_by(&pool, board, trio, &now).await.unwrap(), HiddenLinks { here: 1, elsewhere: 0 });
    // Adding someone hides nothing.
    let wider = Audience::members(board, vec![fred.id, ray.id, maya.id]);
    assert_eq!(items::hidden_by(&pool, board, duo, &wider).await.unwrap(), HiddenLinks::default());
}

#[sqlx::test]
async fn who_may_choose_the_members_and_change_the_rest(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[jonah.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let (maya_in, jonah_in, vic_in) = (signed_in(maya.clone()), signed_in(jonah.clone()), signed_in(vic.clone()));
    let as_maya = Actor::app(&state, &maya_in);
    let as_jonah = Actor::app(&state, &jonah_in);
    let as_vic = Actor::app(&state, &vic_in);
    // Vic (a viewer) adds a private space: theirs.
    let vics = actions::spaces::create(&as_vic, board, SpaceKind::Wiki, "Vic's", None, true).await.unwrap().id;
    let wiki = actions::spaces::create(&as_maya, board, SpaceKind::Wiki, "Handbook", None, false).await.unwrap().id;

    // Vic chooses who sees theirs, without managing spaces: they added it,
    // and they're always on the list.
    let set = actions::spaces::set_visibility(&as_vic, board, vics, members(&[jonah.id])).await.unwrap();
    let mut expected = vec![jonah.id, vic.id];
    expected.sort();
    assert_eq!(set, Visibility::Members(expected));
    // Sharing with the whole board, or publishing, they can't.
    assert!(
        forbidden(actions::spaces::set_visibility(&as_vic, board, vics, Visibility::Board).await).contains("spaces")
    );
    forbidden(actions::spaces::set_visibility(&as_vic, board, vics, Visibility::Public).await);
    // Maya isn't on the list: to her, it isn't there.
    assert!(matches!(
        actions::spaces::set_visibility(&as_maya, board, vics, Visibility::Board).await,
        Err(ActionError::NotFound(_))
    ));
    // Jonah is, and manages spaces: he may share it.
    actions::spaces::set_visibility(&as_jonah, board, vics, Visibility::Board).await.unwrap();

    // Only whoever added a space makes it private.
    forbidden(actions::spaces::set_visibility(&as_jonah, board, wiki, Visibility::Private).await);
    // Publishing takes Publish, which Jonah (a collaborator) hasn't.
    forbidden(actions::spaces::set_visibility(&as_jonah, board, wiki, Visibility::Public).await);
    actions::spaces::set_visibility(&as_maya, board, wiki, Visibility::Public).await.unwrap();
    // And so does leaving public, even for his own list.
    forbidden(actions::spaces::set_visibility(&as_jonah, board, wiki, members(&[maya.id])).await);
    // Maya can; a members-only space is never public.
    actions::spaces::set_visibility(&as_maya, board, wiki, members(&[jonah.id])).await.unwrap();
    let (found, _) = spaces::find(&pool, board, wiki).await.unwrap().unwrap();
    assert!(!found.is_public && found.members.is_some());
    // A todo board can't be public at all.
    let todo = actions::spaces::create(&as_maya, board, SpaceKind::Todo, "Todo", None, false).await.unwrap().id;
    assert!(matches!(
        actions::spaces::set_visibility(&as_maya, board, todo, Visibility::Public).await,
        Err(ActionError::BadRequest(_))
    ));
}
