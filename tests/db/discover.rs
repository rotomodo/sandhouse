//! `db::boards::discover`: Discover's Boards view, which public boards it
//! shows whom and what search finds; and both of Discover's lists over the
//! dev seed (`build/dev/seed/`), which is there to search.

use std::path::Path;

use backend::{
    db::{
        blocks,
        boards::{self, BoardSearch},
        match_profiles::{self, FindFilter},
    },
    seed,
};
use models::{
    board::{JoinPolicy, Membership, Visibility},
    discovery::ListedBoard,
};
use sqlx::{PgPool, types::Uuid};

use crate::user;

const MODEL: &str = "test-model";

async fn found(pool: &PgPool, viewer: Option<Uuid>, text: Option<&str>) -> Vec<ListedBoard> {
    let search = BoardSearch { text, text_vector: None };
    boards::discover(pool, MODEL, viewer, None, &search, 50).await.unwrap()
}

fn names(boards: &[ListedBoard]) -> Vec<&str> {
    boards.iter().map(|listed| listed.board.name.as_str()).collect()
}

async fn board(pool: &PgPool, owner: Uuid, name: &str, description: &str) -> Uuid {
    let id = boards::create(pool, owner, name).await.unwrap();
    boards::set_profile(pool, id, name, description).await.unwrap();
    id
}

#[sqlx::test]
async fn public_boards_youre_not_on_newest_first(pool: PgPool) {
    let me = user(&pool, "me").await;
    let maya = user(&pool, "maya").await;
    let blocker = user(&pool, "blocker").await;
    let banned = user(&pool, "banned").await;

    let game = board(&pool, maya.id, "Puzzle game", "A co-op puzzler").await;
    let open = board(&pool, maya.id, "Open notes", "").await;
    boards::set_access(&pool, open, Visibility::Public, JoinPolicy::Open).await.unwrap();
    let private = board(&pool, maya.id, "Secret", "").await;
    boards::set_access(&pool, private, Visibility::Private, JoinPolicy::Request).await.unwrap();
    board(&pool, me.id, "Mine", "").await;
    let joined = board(&pool, maya.id, "Joined", "").await;
    boards::set_access(&pool, joined, Visibility::Public, JoinPolicy::Open).await.unwrap();
    boards::join_open(&pool, joined, me.id).await.unwrap();
    let asked = board(&pool, maya.id, "Asked", "").await;
    boards::request(&pool, asked, me.id).await.unwrap();
    board(&pool, blocker.id, "Blocker's", "").await;
    blocks::block(&pool, blocker.id, me.id).await.unwrap();
    board(&pool, banned.id, "Banned's", "").await;
    sqlx::query("UPDATE users SET suspended_at = now() WHERE id = $1").bind(banned.id).execute(&pool).await.unwrap();

    let shown = found(&pool, Some(me.id), None).await;
    assert_eq!(
        names(&shown),
        ["Asked", "Open notes", "Puzzle game"],
        "not private, mine, joined, blocked or suspended"
    );
    let asked = &shown[0];
    assert_eq!(asked.board.membership, Membership::Requested, "asking to join doesn't count as being on it");
    assert_eq!(shown[1].board.join_policy, JoinPolicy::Open);
    let game_card = &shown[2];
    assert_eq!((game_card.board.id, game_card.description.as_str()), (game, "A co-op puzzler"));
    assert_eq!((game_card.owner.id, game_card.board.member_count), (maya.id, 1));

    // Signed out: every public board of accounts in good standing.
    let shown = found(&pool, None, None).await;
    assert_eq!(names(&shown), ["Blocker's", "Asked", "Joined", "Mine", "Open notes", "Puzzle game"]);
    assert!(shown.iter().all(|listed| listed.board.membership == Membership::None));
    assert_eq!(shown.iter().find(|l| l.board.name == "Joined").unwrap().board.member_count, 2);
}

#[sqlx::test]
async fn search_finds_names_descriptions_and_owners(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let ravi = user(&pool, "ravi_data").await;
    board(&pool, maya.id, "Night trains", "Every sleeper route in Europe").await;
    board(&pool, ravi.id, "Climate tools", "Cleaning 100% public weather data").await;

    let find = |text: &'static str| {
        let pool = pool.clone();
        async move { names(&found(&pool, None, Some(text)).await).into_iter().map(str::to_owned).collect::<Vec<_>>() }
    };
    assert_eq!(find("TRAIN").await, ["Night trains"], "the name, any case");
    assert_eq!(find("sleeper").await, ["Night trains"], "the description");
    assert_eq!(find("ravi").await, ["Climate tools"], "the owner");
    assert_eq!(find("100%").await, ["Climate tools"], "LIKE's wildcards as typed");
    assert_eq!(find("_").await, ["Climate tools"]);
    assert!(find("knitting").await.is_empty());
    assert_eq!(find("  ").await.len(), 2, "blank is no search");
}

#[sqlx::test]
async fn a_boards_open_posts_are_counted(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let id = board(&pool, maya.id, "Puzzle game", "").await;
    let input = crate::post_input(models::post::PostKind::Game, "Join the puzzle game");
    let post = backend::db::posts::create(&pool, maya.id, &input, Some(id)).await.unwrap();
    backend::db::posts::create(&pool, maya.id, &input, Some(id)).await.unwrap();
    backend::db::posts::set_status(&pool, post, maya.id, models::post::PostStatus::Closed).await.unwrap();
    assert_eq!(found(&pool, None, None).await[0].open_posts, 1, "closed ones don't count");
}

/// The dev seed is there to search: its people and boards come up for
/// words they're described with (by meaning needs the model, which tests
/// don't have; see `docs/guides/matching.md` for checking that by hand).
#[sqlx::test]
async fn the_seed_fills_discover(pool: PgPool) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("build/dev/seed");
    seed::run(&pool, &dir).await.unwrap();

    let people = |text: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            let filter = FindFilter { text, ..Default::default() };
            let found = match_profiles::find_people(&pool, MODEL, None, None, &filter, 50).await.unwrap();
            let mut names: Vec<String> = found.iter().map(|l| l.person.user.display_name().to_owned()).collect();
            names.sort();
            names
        }
    };
    // Partial profiles too (sam, ines, aiko); not kwame (hidden), nora (no
    // profile) or the account with no username.
    assert_eq!(people(None).await, ["aiko", "ines", "jonah", "leo", "maya", "priya", "ravi", "sam", "tomas"]);
    assert_eq!(people(Some("chemistry")).await, ["tomas"]);
    assert_eq!(people(Some("night train")).await, ["ines"]);
    assert_eq!(people(Some("illustration")).await, ["aiko"]);
    assert_eq!(people(Some("interviewing")).await, ["sam"]);
    assert!(people(Some("compilers")).await.is_empty(), "kwame is hidden");

    let boards = |text: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            let mut names: Vec<String> =
                names(&found(&pool, None, text).await).into_iter().map(str::to_owned).collect();
            names.sort();
            names
        }
    };
    let all = boards(None).await;
    assert!(all.contains(&"ChemTutor".to_owned()) && all.contains(&"Night trains of Europe".to_owned()), "{all:?}");
    assert!(!all.contains(&"Compiler scratchpad".to_owned()), "the private one");
    assert_eq!(boards(Some("chemistry")).await, ["ChemTutor"]);
    assert_eq!(boards(Some("webcomic")).await, ["The Lighthouse Keeper"]);
    assert_eq!(boards(Some("ravi")).await, ["Open Climate Data Tools"], "by its owner");
    assert_eq!(boards(Some("GTFS")).await, ["Senior capstone: transit delay model"]);
    assert_eq!(boards(Some("transit")).await, ["Senior capstone: transit delay model", "Transit data reading group"]);
    assert!(boards(Some("compiler")).await.is_empty(), "the private one stays out of search too");

    let chem = found(&pool, None, Some("ChemTutor")).await;
    assert_eq!((chem[0].open_posts, chem[0].board.member_count), (1, 1), "sam is only asking");
}
