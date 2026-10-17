//! `db::people`: who the People view shows, filtered, and where you stand
//! with them.

use ant::{
    models::{friend::Friendship, post::PostKind},
    server::db::{
        blocks, friends,
        people::{self, PeopleFilter},
    },
};
use sqlx::PgPool;

use crate::{post, user, without_username};

const MODEL: &str = "test-model";

#[sqlx::test]
async fn everyone_else_newest_first_with_where_you_stand(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines").await;
    let blocked = user(&pool, "blocked").await;
    without_username(&pool, "nameless@test.invalid").await;
    blocks::block(&pool, blocked.id, maya.id).await.unwrap();
    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::request(&pool, ines.id, maya.id).await.unwrap();

    let shown = people::discover(&pool, MODEL, Some(maya.id), None, &PeopleFilter::default(), 10).await.unwrap();
    let who: Vec<_> = shown.iter().map(|p| (p.user.username.as_deref().unwrap(), p.friendship)).collect();
    assert_eq!(who, [("ines", Friendship::Incoming), ("jonah", Friendship::Requested)]);

    friends::accept(&pool, jonah.id, maya.id).await.unwrap();
    let shown = people::discover(&pool, MODEL, Some(maya.id), None, &PeopleFilter::default(), 10).await.unwrap();
    assert_eq!(shown[1].friendship, Friendship::Friends);

    // Signed out: everyone with a name, no standing.
    let shown = people::discover(&pool, MODEL, None, None, &PeopleFilter::default(), 10).await.unwrap();
    assert_eq!(shown.len(), 4);
    assert!(shown.iter().all(|p| p.friendship == Friendship::None));
}

#[sqlx::test]
async fn filters_by_kind_and_words(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines_rides").await;
    post(&pool, jonah.id, PostKind::Research, "Soil microbes").await;
    sqlx::query!("UPDATE users SET bio = 'Night trains and 100% bike touring' WHERE id = $1", ines.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query!("INSERT INTO user_interests (user_id, kinds, tags) VALUES ($1, '{travel}', '{Cycling}')", ines.id)
        .execute(&pool)
        .await
        .unwrap();

    let names = |filter: PeopleFilter<'static>| {
        let pool = pool.clone();
        async move {
            people::discover(&pool, MODEL, Some(maya.id), None, &filter, 10)
                .await
                .unwrap()
                .into_iter()
                .map(|p| p.user.username.unwrap())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(names(PeopleFilter { kind: Some(PostKind::Research), ..Default::default() }).await, ["jonah"]);
    assert_eq!(names(PeopleFilter { kind: Some(PostKind::Travel), ..Default::default() }).await, ["ines_rides"]);
    assert_eq!(names(PeopleFilter { text: Some("night train"), ..Default::default() }).await, ["ines_rides"]);
    assert_eq!(names(PeopleFilter { text: Some("cycling"), ..Default::default() }).await, ["ines_rides"]);
    assert_eq!(names(PeopleFilter { text: Some("JON"), ..Default::default() }).await, ["jonah"]);
    // LIKE's wildcards are taken as they're typed.
    assert_eq!(names(PeopleFilter { text: Some("100%"), ..Default::default() }).await, ["ines_rides"]);
    assert!(names(PeopleFilter { text: Some("_"), ..Default::default() }).await == ["ines_rides"]);

    let shown = people::discover(&pool, MODEL, Some(maya.id), None, &PeopleFilter::default(), 10).await.unwrap();
    let jonah_card = shown.iter().find(|p| p.user.id == jonah.id).unwrap();
    assert_eq!(jonah_card.open_posts, 1);
    let ines_card = shown.iter().find(|p| p.user.id == ines.id).unwrap();
    assert_eq!((ines_card.kinds.clone(), ines_card.tags.clone()), (vec![PostKind::Travel], vec!["Cycling".to_owned()]));
}
