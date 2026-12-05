//! `db::posts`: what the feed and profiles list, and who can change a post.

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
async fn hot_puts_liked_and_answered_posts_first_and_sinks_old_ones(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let fans = [user(&pool, "ana").await, user(&pool, "ben").await, user(&pool, "cy").await];
    let quiet = post(&pool, maya.id, PostKind::Game, "Quiet").await;
    let liked = post(&pool, maya.id, PostKind::Game, "Liked").await;
    let answered = post(&pool, maya.id, PostKind::Art, "Answered").await;
    let old = post(&pool, maya.id, PostKind::Game, "Old and liked").await;
    let closed = post(&pool, maya.id, PostKind::Game, "Closed").await;
    db::posts::set_status(&pool, closed, maya.id, PostStatus::Closed).await.unwrap();
    // All but `quiet` an hour old, `old` a month: what's left to tell them
    // apart is who responded.
    sqlx::query("UPDATE posts SET created_at = now() - interval '1 hour' WHERE id <> $1")
        .bind(quiet)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE posts SET created_at = now() - interval '30 days' WHERE id = $1")
        .bind(old)
        .execute(&pool)
        .await
        .unwrap();
    for (post, fans) in [(liked, &fans[..2]), (old, &fans[..]), (closed, &fans[..])] {
        for fan in fans {
            sqlx::query("INSERT INTO post_likes (post_id, user_id) VALUES ($1, $2)")
                .bind(post)
                .bind(fan.id)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    db::comments::create(&pool, answered, fans[0].id, "Count me in").await.unwrap();

    let hot = db::posts::hot_ranked(&pool, None, 10, 0).await.unwrap();
    assert_eq!(hot, [liked, answered, quiet, old]);
    // Paged, and narrowed to a kind.
    assert_eq!(db::posts::hot_ranked(&pool, None, 2, 2).await.unwrap(), [quiet, old]);
    assert_eq!(db::posts::hot_ranked(&pool, Some(PostKind::Art), 10, 0).await.unwrap(), [answered]);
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

    assert!(!db::posts::set_status(&pool, id, jonah.id, PostStatus::Closed).await.unwrap());

    let post = db::posts::find(&pool, None, id).await.unwrap().unwrap();
    assert_eq!(post.status, PostStatus::Open);
}

#[sqlx::test]
async fn writing_a_post_returns_it_as_its_author_sees_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;

    let made = db::posts::publish(&pool, maya.id, &post_input(PostKind::Game, "Co-op puzzler"), None).await.unwrap();
    assert!(made.mine && made.title == "Co-op puzzler");
    assert_eq!(Some(&made), db::posts::find(&pool, Some(maya.id), made.id).await.unwrap().as_ref());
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
async fn authors_come_with_their_photo(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::users::set_avatar_url(&pool, maya.id, Some("/api/users/x/avatar?v=1")).await.unwrap();
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    let post = db::posts::find(&pool, None, id).await.unwrap().unwrap();
    assert_eq!(post.author.avatar_url.as_deref(), Some("/api/users/x/avatar?v=1"));
}
