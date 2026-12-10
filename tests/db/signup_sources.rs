//! `db::signup_sources`: which link brought someone, noted at sign-up.

use backend::db;
use sqlx::PgPool;

#[sqlx::test]
async fn a_new_account_keeps_the_first_tag(pool: PgPool) {
    let user =
        db::users::find_or_create_from_identity(&pool, "google", "g-1", "new@test.invalid", None).await.unwrap().user;

    db::signup_sources::record(&pool, user.id, "tiktok").await.unwrap();
    db::signup_sources::record(&pool, user.id, "reddit").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, user.id).await.unwrap().as_deref(), Some("tiktok"));
}

#[sqlx::test]
async fn an_old_account_signing_in_gets_no_tag(pool: PgPool) {
    let user =
        db::users::find_or_create_from_identity(&pool, "google", "g-1", "old@test.invalid", None).await.unwrap().user;
    sqlx::query("UPDATE users SET created_at = now() - interval '1 day' WHERE id = $1")
        .bind(user.id)
        .execute(&pool)
        .await
        .unwrap();

    db::signup_sources::record(&pool, user.id, "tiktok").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, user.id).await.unwrap(), None);
}

#[sqlx::test]
async fn guests_get_no_tag(pool: PgPool) {
    let guest = db::guests::create(&pool).await.unwrap();

    db::signup_sources::record(&pool, guest.id, "tiktok").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, guest.id).await.unwrap(), None);
}

#[sqlx::test]
async fn the_database_refuses_a_tag_parse_would_drop(pool: PgPool) {
    let user =
        db::users::find_or_create_from_identity(&pool, "google", "g-1", "x@test.invalid", None).await.unwrap().user;

    assert!(db::signup_sources::record(&pool, user.id, "Two Words").await.is_err());
}

#[sqlx::test]
async fn the_report_counts_sign_ups_by_source(pool: PgPool) {
    let before = db::signup_sources::report(&pool, Some(30)).await.unwrap();
    let untagged_before = before.funnel.iter().find(|row| row.source.is_none()).map_or(0, |row| row.signups);
    for (n, tag) in [(1, Some("tt")), (2, Some("tt")), (3, None)] {
        let user = db::users::find_or_create_from_identity(
            &pool,
            "google",
            &format!("g-{n}"),
            &format!("u{n}@test.invalid"),
            None,
        )
        .await
        .unwrap()
        .user;
        if let Some(tag) = tag {
            db::signup_sources::record(&pool, user.id, tag).await.unwrap();
        }
    }

    let report = db::signup_sources::report(&pool, Some(30)).await.unwrap();
    let tt = report.funnel.iter().find(|row| row.source.as_deref() == Some("tt")).unwrap();
    assert_eq!((tt.signups, tt.verified), (2, 2), "Google sign-ins are verified");
    let untagged = report.funnel.iter().find(|row| row.source.is_none()).unwrap();
    assert_eq!(untagged.signups, untagged_before + 1);
    assert_eq!(db::signup_sources::tags(&pool).await.unwrap(), [("tt".to_owned(), 2)]);
}
