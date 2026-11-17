//! `db::posts`: what the feed and profiles list, who can change a post, and
//! likes.

use backend::db::{self, posts::PostFilter};
use models::post::{PostInput, PostKind, PostStatus};
use sqlx::PgPool;

use crate::{post, post_input, user};

fn titles(posts: &[models::post::Post]) -> Vec<&str> {
    posts.iter().map(|post| post.title.as_str()).collect()
}

#[sqlx::test]
async fn the_feed_lists_open_posts_newest_first(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    post(&pool, maya.id, PostKind::Game, "Older").await;
    post(&pool, maya.id, PostKind::Art, "Newer").await;

    let posts = db::posts::list(&pool, None, &PostFilter::default(), 20).await.unwrap();
    assert_eq!(titles(&posts), ["Newer", "Older"]);
    assert_eq!(posts[0].author.username.as_deref(), Some("maya"));
}

#[sqlx::test]
async fn closed_posts_leave_the_feed_but_stay_on_the_profile(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let closed = post(&pool, maya.id, PostKind::Game, "Found someone").await;
    post(&pool, maya.id, PostKind::Art, "Still looking").await;
    assert!(db::posts::set_status(&pool, closed, maya.id, PostStatus::Closed).await.unwrap());

    let feed = db::posts::list(&pool, None, &PostFilter::default(), 20).await.unwrap();
    assert_eq!(titles(&feed), ["Still looking"]);

    let mine = PostFilter { author: Some(maya.id), ..Default::default() };
    let profile = db::posts::list(&pool, None, &mine, 20).await.unwrap();
    assert_eq!(titles(&profile), ["Still looking", "Found someone"]);
}

#[sqlx::test]
async fn filters_by_kind_and_search_text(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    post(&pool, maya.id, PostKind::Travel, "Cycle the Danube").await;
    post(&pool, maya.id, PostKind::Game, "Co-op puzzle game").await;

    let travel = PostFilter { kind: Some(PostKind::Travel), ..Default::default() };
    let posts = db::posts::list(&pool, None, &travel, 20).await.unwrap();
    assert_eq!(titles(&posts), ["Cycle the Danube"]);

    // English stemming: "puzzles" finds "puzzle". (It doesn't stretch to
    // "puzzler", which stems differently.)
    let search = PostFilter { text: Some("puzzles".into()), ..Default::default() };
    let posts = db::posts::list(&pool, None, &search, 20).await.unwrap();
    assert_eq!(titles(&posts), ["Co-op puzzle game"]);
}

#[sqlx::test]
async fn keyword_ranking_puts_the_best_match_first_and_skips_closed_posts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let passing = post(&pool, maya.id, PostKind::Music, "Album artwork").await;
    let focused = db::posts::create(
        &pool,
        maya.id,
        &PostInput {
            body: "A concept album about rivers, and an album tour after.".into(),
            ..post_input(PostKind::Music, "Album recording")
        },
        None,
    )
    .await
    .unwrap();
    let closed = post(&pool, maya.id, PostKind::Music, "Album launch").await;
    db::posts::set_status(&pool, closed, maya.id, PostStatus::Closed).await.unwrap();

    let ranked = db::posts::keyword_ranked(&pool, "album", None, 10).await.unwrap();
    assert_eq!(ranked, [focused, passing]);

    let art_only = db::posts::keyword_ranked(&pool, "album", Some(PostKind::Art), 10).await.unwrap();
    assert!(art_only.is_empty());
}

#[sqlx::test]
async fn find_many_keeps_the_ranking_order_and_drops_closed_posts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let first = post(&pool, maya.id, PostKind::Game, "First").await;
    let second = post(&pool, maya.id, PostKind::Game, "Second").await;
    let closed = post(&pool, maya.id, PostKind::Game, "Closed").await;
    db::posts::set_status(&pool, closed, maya.id, PostStatus::Closed).await.unwrap();

    let posts = db::posts::find_many(&pool, None, &[second, closed, first]).await.unwrap();
    assert_eq!(titles(&posts), ["Second", "First"]);
    assert!(db::posts::find_many(&pool, None, &[]).await.unwrap().is_empty());
}

#[sqlx::test]
async fn only_the_author_can_change_a_post(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    let edit = post_input(PostKind::Game, "Hijacked");
    assert!(!db::posts::update(&pool, id, jonah.id, &edit).await.unwrap());
    assert!(!db::posts::set_status(&pool, id, jonah.id, PostStatus::Closed).await.unwrap());
    assert!(!db::posts::delete(&pool, id, jonah.id).await.unwrap());

    let post = db::posts::find(&pool, None, id).await.unwrap().unwrap();
    assert_eq!(post.title, "Co-op puzzler");
    assert_eq!(post.status, PostStatus::Open);

    assert!(db::posts::update(&pool, id, maya.id, &edit).await.unwrap());
    assert!(db::posts::delete(&pool, id, maya.id).await.unwrap());
}

#[sqlx::test]
async fn writing_a_post_returns_it_as_its_author_sees_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;

    let made = db::posts::publish(&pool, maya.id, &post_input(PostKind::Game, "Co-op puzzler"), None).await.unwrap();
    assert!(made.mine && made.title == "Co-op puzzler");
    assert_eq!(Some(&made), db::posts::find(&pool, Some(maya.id), made.id).await.unwrap().as_ref());

    let edit = post_input(PostKind::Art, "Mural");
    assert!(db::posts::edit(&pool, made.id, jonah.id, &edit).await.unwrap().is_none(), "not his");
    let edited = db::posts::edit(&pool, made.id, maya.id, &edit).await.unwrap().unwrap();
    assert_eq!((edited.title.as_str(), edited.kind), ("Mural", PostKind::Art));
}

#[sqlx::test]
async fn a_response_comes_back_as_made_and_only_once(pool: PgPool) {
    use models::response::{ResponseInput, ResponseStatus};

    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;
    let input = ResponseInput { message: "I'd like to help".into(), attachment_url: None };

    let made = db::responses::create(&pool, id, jonah.id, &input).await.unwrap().unwrap();
    assert_eq!((made.post_id, made.responder.id, made.status), (id, jonah.id, ResponseStatus::Pending));
    assert_eq!(Some(&made), db::responses::find(&pool, made.id).await.unwrap().as_ref());
    assert!(db::responses::create(&pool, id, jonah.id, &input).await.unwrap().is_none(), "only once");
}

#[sqlx::test]
async fn posts_of_kinds_that_are_turned_off_still_load(pool: PgPool) {
    // A post kind dropped from PostKind::OFFERED keeps its variant, so old
    // posts of that kind still decode; a missing variant once failed the
    // whole feed.
    let priya = user(&pool, "priya").await;
    post(&pool, priya.id, PostKind::Contract, "Two-week contract").await;
    post(&pool, priya.id, PostKind::Startup, "Invoicing app").await;

    let posts = db::posts::list(&pool, None, &PostFilter::default(), 20).await.unwrap();
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().any(|post| post.kind == PostKind::Contract));
}

#[sqlx::test]
async fn likes_count_once_and_show_who_liked(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    db::posts::like(&pool, id, jonah.id).await.unwrap();
    db::posts::like(&pool, id, jonah.id).await.unwrap();

    let seen_by_jonah = db::posts::find(&pool, Some(jonah.id), id).await.unwrap().unwrap();
    assert_eq!(seen_by_jonah.like_count, 1);
    assert!(seen_by_jonah.liked);
    let seen_by_maya = db::posts::find(&pool, Some(maya.id), id).await.unwrap().unwrap();
    assert!(!seen_by_maya.liked);

    db::posts::unlike(&pool, id, jonah.id).await.unwrap();
    let after = db::posts::find(&pool, None, id).await.unwrap().unwrap();
    assert_eq!(after.like_count, 0);
}

#[sqlx::test]
async fn authors_come_with_their_photo(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::users::set_avatar_url(&pool, maya.id, Some("/api/users/x/avatar?v=1")).await.unwrap();
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    let post = db::posts::find(&pool, None, id).await.unwrap().unwrap();
    assert_eq!(post.author.avatar_url.as_deref(), Some("/api/users/x/avatar?v=1"));
}
