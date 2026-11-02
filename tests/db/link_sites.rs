//! `db::link_sites`: the cache of linked sites' icons.

use backend::{db::link_sites, images::Encoded};
use sqlx::PgPool;

fn domains(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[sqlx::test]
async fn only_listed_sites_are_known(pool: PgPool) {
    link_sites::add(&pool, &domains(&["github.com"])).await.unwrap();

    assert!(link_sites::find(&pool, "github.com").await.unwrap().is_some());
    assert!(link_sites::find(&pool, "elsewhere.test").await.unwrap().is_none());
}

#[sqlx::test]
async fn listing_a_site_again_keeps_its_icon(pool: PgPool) {
    let icon = Encoded { content_type: "image/png", data: vec![1, 2, 3], width: 1, height: 1 };
    link_sites::add(&pool, &domains(&["github.com"])).await.unwrap();
    link_sites::set_icon(&pool, "github.com", Some(&icon)).await.unwrap();

    // Someone else saves a link to the same site.
    link_sites::add(&pool, &domains(&["github.com", "gitlab.com"])).await.unwrap();

    let site = link_sites::find(&pool, "github.com").await.unwrap().unwrap();
    assert_eq!(site.icon.as_deref(), Some(&[1, 2, 3][..]));
    assert_eq!(site.content_type.as_deref(), Some("image/png"));
    assert!(site.fetched_at.is_some());
}

#[sqlx::test]
async fn a_lookup_that_found_nothing_is_remembered(pool: PgPool) {
    link_sites::add(&pool, &domains(&["priya.example"])).await.unwrap();
    link_sites::set_icon(&pool, "priya.example", None).await.unwrap();

    let site = link_sites::find(&pool, "priya.example").await.unwrap().unwrap();
    assert!(site.icon.is_none());
    // So it isn't asked about again on every view.
    assert!(site.fetched_at.is_some());
}
