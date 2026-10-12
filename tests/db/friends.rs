//! `db::friends`: asking, accepting, and taking it back.

use ant::{models::friend::Friendship, server::db::friends};
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn a_request_waits_until_the_other_accepts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;

    assert_eq!(friends::request(&pool, maya.id, jonah.id).await.unwrap(), Friendship::Requested);
    assert_eq!(friends::status(&pool, jonah.id, maya.id).await.unwrap(), Friendship::Incoming);
    assert_eq!(friends::incoming_count(&pool, jonah.id).await.unwrap(), 1);
    assert_eq!(friends::incoming_count(&pool, maya.id).await.unwrap(), 0);

    // Only the one asked can accept.
    assert!(!friends::accept(&pool, maya.id, jonah.id).await.unwrap());
    assert!(friends::accept(&pool, jonah.id, maya.id).await.unwrap());
    assert_eq!(friends::status(&pool, maya.id, jonah.id).await.unwrap(), Friendship::Friends);
    assert_eq!(friends::incoming_count(&pool, jonah.id).await.unwrap(), 0);
}

#[sqlx::test]
async fn asking_someone_who_asked_you_makes_you_friends(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;

    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    assert_eq!(friends::request(&pool, jonah.id, maya.id).await.unwrap(), Friendship::Friends);
    // Asking again changes nothing.
    assert_eq!(friends::request(&pool, maya.id, jonah.id).await.unwrap(), Friendship::Friends);
}

#[sqlx::test]
async fn removing_cancels_declines_or_unfriends(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;

    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::remove(&pool, jonah.id, maya.id).await.unwrap();
    assert_eq!(friends::status(&pool, maya.id, jonah.id).await.unwrap(), Friendship::None);

    friends::request(&pool, maya.id, jonah.id).await.unwrap();
    friends::accept(&pool, jonah.id, maya.id).await.unwrap();
    friends::remove(&pool, maya.id, jonah.id).await.unwrap();
    assert_eq!(friends::status(&pool, jonah.id, maya.id).await.unwrap(), Friendship::None);
}

#[sqlx::test]
async fn the_friends_page_splits_friends_from_requests(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let zoe = user(&pool, "zoe").await;
    let ben = user(&pool, "Ben").await;
    let jonah = user(&pool, "jonah").await;
    let leo = user(&pool, "leo").await;
    for friend in [zoe.id, ben.id] {
        friends::request(&pool, maya.id, friend).await.unwrap();
        friends::accept(&pool, friend, maya.id).await.unwrap();
    }
    friends::request(&pool, jonah.id, maya.id).await.unwrap();
    friends::request(&pool, maya.id, leo.id).await.unwrap();

    let lists = friends::list(&pool, maya.id).await.unwrap();
    let names = |list: &[ant::models::friend::Friend]| -> Vec<String> {
        list.iter().map(|friend| friend.user.display_name().to_owned()).collect()
    };
    // By name, ignoring case.
    assert_eq!(names(&lists.friends), ["Ben", "zoe"]);
    assert_eq!(names(&lists.incoming), ["jonah"]);
    assert_eq!(names(&lists.outgoing), ["leo"]);
}
