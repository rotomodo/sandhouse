//! `db::apps`: an app space's app and the values it keeps.

use ant::{
    models::{
        app::{MAX_KEYS, SetOutcome},
        space::SpaceKind,
    },
    server::db::{apps, boards, spaces},
};
use serde_json::json;
use sqlx::PgPool;

use crate::{space_of, user, ANYONE};

#[sqlx::test]
async fn an_app_is_written_and_rewritten_a_version_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::App).await;
    assert_eq!(apps::get(&pool, board, space).await.unwrap(), None, "nobody has written it yet");
    assert_eq!(spaces::list(&pool, board, ANYONE).await.unwrap()[0].count, 0);

    assert_eq!(apps::save(&pool, board, space, maya.id, "<p>one</p>").await.unwrap(), Some(1));
    assert_eq!(apps::save(&pool, board, space, maya.id, "<p>two</p>").await.unwrap(), Some(2));
    let app = apps::get(&pool, board, space).await.unwrap().unwrap();
    assert_eq!((app.source.as_str(), app.version), ("<p>two</p>", 2));
    assert_eq!(app.updated_by.map(|by| by.id), Some(maya.id));
    assert_eq!(spaces::list(&pool, board, ANYONE).await.unwrap()[0].count, 1, "counts as written");

    // Empty takes it back to unwritten.
    assert_eq!(apps::save(&pool, board, space, maya.id, "").await.unwrap(), Some(0));
    assert_eq!(apps::get(&pool, board, space).await.unwrap(), None);
}

#[sqlx::test]
async fn values_are_kept_listed_and_forgotten(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::App).await;
    let empty = apps::stamp(&pool, board, space).await.unwrap();
    assert_eq!((empty.keys, empty.changed_at), (0, None));

    let set = |key: &'static str, value| {
        let pool = pool.clone();
        async move { apps::set(&pool, board, space, maya.id, key, &value).await.unwrap() }
    };
    assert_eq!(set("player:b", json!({ "name": "Bo", "score": 1 })).await, SetOutcome::Saved);
    assert_eq!(set("player:a", json!({ "name": "Ada", "score": 3 })).await, SetOutcome::Saved);
    assert_eq!(set("title", json!("Finals")).await, SetOutcome::Saved);
    // Setting again replaces.
    assert_eq!(set("player:b", json!({ "name": "Bo", "score": 2 })).await, SetOutcome::Saved);

    let players = apps::list(&pool, board, space, "player:").await.unwrap();
    let keys = players.iter().map(|entry| entry.key.as_str()).collect::<Vec<_>>();
    assert_eq!(keys, ["player:a", "player:b"], "by key, only the prefix");
    let bo: serde_json::Value = serde_json::from_str(&players[1].value).unwrap();
    assert_eq!(bo, json!({ "name": "Bo", "score": 2 }));
    assert_eq!(players[1].updated_by.as_ref().map(|by| by.id), Some(maya.id));
    assert_eq!(apps::list(&pool, board, space, "").await.unwrap().len(), 3);
    // A prefix with LIKE's wildcards in it means just those characters.
    assert!(apps::list(&pool, board, space, "player%").await.unwrap().is_empty());

    let title = apps::get_value(&pool, board, space, "title").await.unwrap().unwrap();
    assert_eq!(title.value, "\"Finals\"");
    assert_eq!(apps::get_value(&pool, board, space, "nope").await.unwrap(), None);

    let stamp = apps::stamp(&pool, board, space).await.unwrap();
    assert_eq!(stamp.keys, 3);
    assert!(stamp.changed_at.is_some());

    assert!(apps::delete(&pool, board, space, "title").await.unwrap());
    assert!(apps::delete(&pool, board, space, "title").await.unwrap(), "deleting what isn't there is fine");
    assert_eq!(apps::stamp(&pool, board, space).await.unwrap().keys, 2);
}

#[sqlx::test]
async fn an_app_only_holds_so_many_values(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::App).await;
    sqlx::query("INSERT INTO space_app_data (space_id, key, value) SELECT $1, 'k' || n, '1' FROM generate_series(1, $2) n")
        .bind(space)
        .bind(MAX_KEYS)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(apps::set(&pool, board, space, maya.id, "one-more", &json!(1)).await.unwrap(), SetOutcome::Full);
    // Changing one that's there is still fine.
    assert_eq!(apps::set(&pool, board, space, maya.id, "k1", &json!(2)).await.unwrap(), SetOutcome::Saved);

    // And only so much in all: 70 values of 60 KB is past 4 MB.
    let big = json!("x".repeat(60 * 1024));
    sqlx::query("DELETE FROM space_app_data WHERE space_id = $1").bind(space).execute(&pool).await.unwrap();
    let mut outcomes = Vec::new();
    for n in 0..70 {
        outcomes.push(apps::set(&pool, board, space, maya.id, &format!("big{n}"), &big).await.unwrap());
    }
    assert_eq!(outcomes.iter().filter(|outcome| **outcome == SetOutcome::Saved).count(), 68);
    assert_eq!(outcomes.last(), Some(&SetOutcome::Full));
}

#[sqlx::test]
async fn only_live_app_spaces_on_the_board_take_any_of_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let other = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::App).await;
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    apps::save(&pool, board, space, maya.id, "<p>hi</p>").await.unwrap().unwrap();
    apps::set(&pool, board, space, maya.id, "k", &json!(1)).await.unwrap();

    // Another board can't reach it.
    assert!(!apps::is_live(&pool, other, space).await.unwrap());
    assert_eq!(apps::get(&pool, other, space).await.unwrap(), None);
    assert_eq!(apps::save(&pool, other, space, maya.id, "<p>mine</p>").await.unwrap(), None);
    assert_eq!(apps::set(&pool, other, space, maya.id, "k", &json!(2)).await.unwrap(), SetOutcome::NoSpace);
    assert!(apps::list(&pool, other, space, "").await.unwrap().is_empty());
    assert_eq!(apps::get_value(&pool, other, space, "k").await.unwrap(), None);
    assert!(!apps::delete(&pool, other, space, "k").await.unwrap());

    // Nor is a pages space an app.
    assert!(!apps::is_live(&pool, board, notes).await.unwrap());
    assert_eq!(apps::save(&pool, board, notes, maya.id, "<p>no</p>").await.unwrap(), None);
    assert_eq!(apps::set(&pool, board, notes, maya.id, "k", &json!(1)).await.unwrap(), SetOutcome::NoSpace);

    // In the trash, it's out of reach, and comes back as it was.
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert_eq!(apps::get(&pool, board, space).await.unwrap(), None);
    assert_eq!(apps::save(&pool, board, space, maya.id, "<p>no</p>").await.unwrap(), None);
    assert_eq!(apps::set(&pool, board, space, maya.id, "k", &json!(3)).await.unwrap(), SetOutcome::NoSpace);
    assert!(apps::list(&pool, board, space, "").await.unwrap().is_empty());
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert_eq!(apps::get(&pool, board, space).await.unwrap().map(|app| app.source), Some("<p>hi</p>".into()));
    assert_eq!(apps::get_value(&pool, board, space, "k").await.unwrap().map(|entry| entry.value), Some("1".into()));

    // Deleted for good, it takes everything with it.
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert!(spaces::delete(&pool, board, space).await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM space_apps) + (SELECT count(*) FROM space_app_data)")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
