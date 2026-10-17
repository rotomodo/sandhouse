//! Database tests: the queries in `server::db` run against a real Postgres.
//!
//! Every `#[sqlx::test]` gets a fresh database with all of `migrations/`
//! applied, made on the server `DATABASE_URL` points at and dropped after,
//! so tests can't see each other's rows or the dev data. Run them with:
//!
//! ```sh
//! DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests
//! ```
//!
//! See docs/guides/testing.md. One module per `server::db` module; shared
//! setup lives here.

mod account;
mod boards;
mod channels;
mod conversations;
mod email_verifications;
mod friends;
mod inbox;
mod interests;
mod link_sites;
mod pages;
mod people;
mod password_resets;
mod posts;
mod safety;
mod users;
mod work_items;

use ant::{
    models::{
        post::{PostInput, PostKind},
        user::User,
    },
    server::db,
};
use sqlx::{PgPool, types::Uuid};

/// A signed-up user called `username`, with a matching email.
pub async fn user(db: &PgPool, username: &str) -> User {
    let user = without_username(db, &format!("{username}@test.invalid")).await;
    db::users::set_username(db, user.id, username)
        .await
        .unwrap()
        .expect("username is free")
}

/// A signed-up user who hasn't picked a username yet.
pub async fn without_username(db: &PgPool, email: &str) -> User {
    // Never checked here, so any string does.
    db::passwords::create_user(db, email, "not-a-real-hash")
        .await
        .unwrap()
        .expect("email is free")
}

/// What a post needs, with the rest left plain.
pub fn post_input(kind: PostKind, title: &str) -> PostInput {
    PostInput {
        kind,
        title: title.into(),
        body: format!("All about {title}."),
        looking_for: vec![],
        image_url: None,
    }
}

/// An open post by `author`.
pub async fn post(db: &PgPool, author: Uuid, kind: PostKind, title: &str) -> Uuid {
    db::posts::create(db, author, &post_input(kind, title), None).await.unwrap()
}
