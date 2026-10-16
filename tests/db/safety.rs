//! `db::blocks` and `db::reports`: blocking, reporting and suspending, and
//! what they hide.

use ant::{
    models::{
        friend::Friendship,
        post::PostKind,
        safety::{ReportReason, ReportStatus, ReportTarget},
    },
    server::db::{self, posts::PostFilter},
};
use sqlx::PgPool;

use crate::{post, user};

#[sqlx::test]
async fn blocking_works_both_ways_and_ends_the_friendship(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    db::friends::request(&pool, maya.id, jonah.id).await.unwrap();
    db::friends::accept(&pool, jonah.id, maya.id).await.unwrap();

    db::blocks::block(&pool, maya.id, jonah.id).await.unwrap();
    assert!(db::blocks::has_blocked(&pool, maya.id, jonah.id).await.unwrap());
    assert!(!db::blocks::has_blocked(&pool, jonah.id, maya.id).await.unwrap());
    assert!(db::blocks::between(&pool, jonah.id, maya.id).await.unwrap());
    assert_eq!(db::friends::status(&pool, maya.id, jonah.id).await.unwrap(), Friendship::None);

    // Only the blocker can lift it.
    db::blocks::unblock(&pool, jonah.id, maya.id).await.unwrap();
    assert!(db::blocks::between(&pool, maya.id, jonah.id).await.unwrap());
    db::blocks::unblock(&pool, maya.id, jonah.id).await.unwrap();
    assert!(!db::blocks::between(&pool, maya.id, jonah.id).await.unwrap());
}

#[sqlx::test]
async fn blocked_people_disappear_from_each_others_feed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let jonahs = post(&pool, jonah.id, PostKind::Game, "Co-op puzzler").await;
    let mayas = post(&pool, maya.id, PostKind::Art, "Zine").await;
    db::blocks::block(&pool, maya.id, jonah.id).await.unwrap();

    let ids = |posts: Vec<ant::models::post::Post>| posts.into_iter().map(|p| p.id).collect::<Vec<_>>();
    let for_maya = ids(db::posts::list(&pool, Some(maya.id), &PostFilter::default(), 50).await.unwrap());
    assert!(!for_maya.contains(&jonahs));
    let for_jonah = ids(db::posts::list(&pool, Some(jonah.id), &PostFilter::default(), 50).await.unwrap());
    assert!(!for_jonah.contains(&mayas));
    assert!(db::posts::find(&pool, Some(maya.id), jonahs).await.unwrap().is_none());

    // Everyone else still sees both.
    let for_priya = ids(db::posts::list(&pool, Some(priya.id), &PostFilter::default(), 50).await.unwrap());
    assert!(for_priya.contains(&jonahs) && for_priya.contains(&mayas));
}

#[sqlx::test]
async fn blocking_shows_in_the_conversation_check(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let conversation = db::conversations::open_direct(&pool, maya.id, jonah.id).await.unwrap();
    assert!(!db::blocks::in_conversation(&pool, conversation, maya.id).await.unwrap());

    db::blocks::block(&pool, jonah.id, maya.id).await.unwrap();
    assert!(db::blocks::in_conversation(&pool, conversation, maya.id).await.unwrap());
    assert!(db::blocks::in_conversation(&pool, conversation, jonah.id).await.unwrap());
}

#[sqlx::test]
async fn reports_keep_the_text_and_resolve_together(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let admin = user(&pool, "admin").await;
    let spam = post(&pool, jonah.id, PostKind::Other, "Buy followers").await;

    for reporter in [maya.id, priya.id] {
        let target = db::reports::target(&pool, reporter, ReportTarget::Post, spam).await.unwrap().unwrap();
        assert_eq!(target.subject, jonah.id);
        assert!(target.excerpt.starts_with("Buy followers"));
        db::reports::create(&pool, reporter, ReportTarget::Post, spam, &target, ReportReason::Spam, None)
            .await
            .unwrap();
    }
    let open = db::reports::open(&pool, 50).await.unwrap();
    assert_eq!(open.len(), 2);
    assert!(open.iter().all(|r| r.same_target_count == 2));
    assert_eq!(db::reports::filed_last_hour(&pool, maya.id).await.unwrap(), 1);

    // Reporting again replaces, doesn't duplicate.
    let target = db::reports::target(&pool, maya.id, ReportTarget::Post, spam).await.unwrap().unwrap();
    db::reports::create(&pool, maya.id, ReportTarget::Post, spam, &target, ReportReason::Other, Some("again"))
        .await
        .unwrap();
    assert_eq!(db::reports::open(&pool, 50).await.unwrap().len(), 2);

    // Removing the post closes both reports, and the report kept its text.
    let report = open[0].id;
    assert!(db::reports::remove_content(&pool, ReportTarget::Post, spam).await.unwrap());
    assert_eq!(db::reports::resolve(&pool, report, ReportStatus::Actioned, admin.id).await.unwrap(), 2);
    assert!(db::reports::open(&pool, 50).await.unwrap().is_empty());
    assert!(db::posts::find(&pool, None, spam).await.unwrap().is_none());
}

#[sqlx::test]
async fn only_conversation_members_can_report_a_message(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let conversation = db::conversations::open_direct(&pool, jonah.id, maya.id).await.unwrap();
    let message = db::conversations::send(&pool, conversation, jonah.id, "rude thing").await.unwrap();

    let target = db::reports::target(&pool, maya.id, ReportTarget::Message, message.id).await.unwrap();
    assert_eq!(target.map(|t| (t.subject, t.excerpt)), Some((jonah.id, "rude thing".to_owned())));
    assert!(db::reports::target(&pool, priya.id, ReportTarget::Message, message.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn suspending_hides_the_account_and_ends_its_sessions(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let jonahs = post(&pool, jonah.id, PostKind::Game, "Co-op puzzler").await;
    db::sessions::create(&pool, b"jonah-session", jonah.id, 30).await.unwrap();

    assert!(db::reports::suspend(&pool, jonah.id).await.unwrap());
    assert!(!db::reports::suspend(&pool, jonah.id).await.unwrap(), "already suspended");
    assert!(db::sessions::find_user(&pool, b"jonah-session").await.unwrap().is_none());
    assert!(db::users::find_profile(&pool, "jonah").await.unwrap().is_none());
    assert!(db::posts::find(&pool, Some(maya.id), jonahs).await.unwrap().is_none());
    assert_eq!(db::reports::suspended(&pool).await.unwrap().len(), 1);

    assert!(db::reports::unsuspend(&pool, jonah.id).await.unwrap());
    assert!(db::users::find_profile(&pool, "jonah").await.unwrap().is_some());
}

#[sqlx::test]
async fn admins_cant_be_suspended(pool: PgPool) {
    let admin = user(&pool, "boss").await;
    sqlx::query("UPDATE users SET is_superuser = true WHERE id = $1")
        .bind(admin.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!db::reports::suspend(&pool, admin.id).await.unwrap());
}
