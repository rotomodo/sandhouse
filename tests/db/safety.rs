//! `db::blocks` and `db::reports`: blocking, reporting and suspending, and
//! what they hide.

use backend::db::{self, posts::PostFilter};
use models::{
    friend::Friendship,
    post::PostKind,
    safety::{ReportReason, ReportStatus, ReportTarget},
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

    let ids = |posts: Vec<models::post::Post>| posts.into_iter().map(|p| p.id).collect::<Vec<_>>();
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
async fn blocking_shows_in_the_direct_chat(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let chat = db::direct::open(&pool, maya.id, jonah.id).await.unwrap();
    let blocked = |who| db::direct::standing(&pool, chat, who);
    assert!(!blocked(maya.id).await.unwrap().unwrap().blocked);

    db::blocks::block(&pool, jonah.id, maya.id).await.unwrap();
    assert!(blocked(maya.id).await.unwrap().unwrap().blocked);
    assert!(blocked(jonah.id).await.unwrap().unwrap().blocked);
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
async fn only_those_in_the_chat_can_report_a_message(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let priya = user(&pool, "priya").await;
    let conversation = db::direct::open(&pool, jonah.id, maya.id).await.unwrap();
    let message = db::channels::send(&pool, conversation, jonah.id, "rude thing", &[]).await.unwrap().unwrap();

    let target = db::reports::target(&pool, maya.id, ReportTarget::Message, message.id).await.unwrap();
    assert_eq!(target.map(|t| (t.subject, t.excerpt)), Some((jonah.id, "rude thing".to_owned())));
    assert!(db::reports::target(&pool, priya.id, ReportTarget::Message, message.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn removing_a_reported_message_keeps_its_thread(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let chat = db::direct::open(&pool, jonah.id, maya.id).await.unwrap();
    let rude = db::channels::send(&pool, chat, jonah.id, "rude thing", &[]).await.unwrap().unwrap();
    db::channels::send_in(&pool, chat, Some(rude.id), maya.id, "please don't", &[]).await.unwrap().unwrap();

    assert!(db::reports::remove_content(&pool, ReportTarget::Message, rude.id).await.unwrap());
    let (root, replies) = db::channels::thread(&pool, chat, rude.id).await.unwrap().unwrap();
    assert!(root.deleted && root.body.is_empty());
    assert_eq!(replies.len(), 1);
    // Gone already: nothing more to remove.
    assert!(!db::reports::remove_content(&pool, ReportTarget::Message, rude.id).await.unwrap());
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
    sqlx::query("UPDATE users SET is_superuser = true WHERE id = $1").bind(admin.id).execute(&pool).await.unwrap();
    assert!(!db::reports::suspend(&pool, admin.id).await.unwrap());
}

/// Maya reports `id`; the report's id.
async fn reported(pool: &PgPool, reporter: uuid::Uuid, kind: ReportTarget, id: uuid::Uuid) -> uuid::Uuid {
    let target = db::reports::target(pool, reporter, kind, id).await.unwrap().unwrap();
    db::reports::create(pool, reporter, kind, id, &target, ReportReason::Spam, None).await.unwrap();
    let open = db::reports::open(pool, 50).await.unwrap();
    open.into_iter().find(|report| report.target_id == id).unwrap().id
}

#[sqlx::test]
async fn acting_on_a_report_removes_or_suspends_and_closes_it_at_once(pool: PgPool) {
    use db::reports::Suspension;

    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let admin = user(&pool, "admin").await;
    let spam = post(&pool, jonah.id, PostKind::Other, "Buy followers").await;

    let on_post = reported(&pool, maya.id, ReportTarget::Post, spam).await;
    assert_eq!(db::reports::remove_reported(&pool, on_post, admin.id).await.unwrap(), Some(ReportTarget::Post));
    assert!(db::posts::find(&pool, None, spam).await.unwrap().is_none());
    assert!(db::reports::open(&pool, 50).await.unwrap().is_empty());
    assert_eq!(db::reports::remove_reported(&pool, uuid::Uuid::new_v4(), admin.id).await.unwrap(), None);

    let on_jonah = reported(&pool, maya.id, ReportTarget::User, jonah.id).await;
    let suspended = db::reports::suspend_reported(&pool, on_jonah, admin.id).await.unwrap();
    assert_eq!(suspended, Suspension::Suspended(jonah.id));
    assert!(db::reports::open(&pool, 50).await.unwrap().is_empty());
    let again = db::reports::suspend_reported(&pool, on_jonah, admin.id).await.unwrap();
    assert_eq!(again, Suspension::Unchanged, "already suspended");
    let missing = db::reports::suspend_reported(&pool, uuid::Uuid::new_v4(), admin.id).await.unwrap();
    assert_eq!(missing, Suspension::NoReport);
}
