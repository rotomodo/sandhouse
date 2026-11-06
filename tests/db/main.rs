//! Database tests: the queries in `backend::db` run against a real Postgres.
//!
//! Every `#[sqlx::test]` gets a fresh database with all of `migrations/`
//! applied, made on the server `DATABASE_URL` points at and dropped after,
//! so tests can't see each other's rows or the dev data. Run them with:
//!
//! ```sh
//! DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db
//! ```
//!
//! See docs/guides/testing.md. One module per `backend::db` module; shared
//! setup lives here.

mod account;
mod actions;
mod actions_board;
mod actions_docs;
mod actions_images;
mod actions_meetings;
mod actions_pages;
mod api_tokens;
mod apps;
mod boards;
mod channel_files;
mod channels;
mod conversations;
mod diagrams;
mod docs;
mod email_verifications;
mod embed_jobs;
mod friends;
mod guests;
mod history;
mod identities;
mod gateway;
mod inbox;
mod interests;
mod items;
mod latex;
mod jobs;
mod link_sites;
mod match_profiles;
mod match_settings;
mod meetings;
mod oauth;
mod page_visibility;
mod pages;
mod password_resets;
mod posts;
mod presentations;
mod push;
mod private_channels;
mod rate_limits;
mod roles;
mod safety;
mod sitemap;
mod space_members;
mod space_order;
mod spaces;
mod stored_objects;
mod study;
mod subitems;
mod threads;
mod trash;
mod users;
mod wiki;
mod work_items;

use models::{
    post::{PostInput, PostKind},
    space::SpaceKind,
    user::User,
};
use backend::db;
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

/// A member who sees only a board's shared spaces (no private space is
/// ever theirs), for listing what everyone sees.
pub const ANYONE: Uuid = Uuid::nil();

/// The board's first space of `kind`, made (by the board's owner, titled
/// after the kind) if it has none yet.
pub async fn space_of(db: &PgPool, board: Uuid, kind: SpaceKind) -> Uuid {
    let spaces = db::spaces::list(db, board, ANYONE).await.unwrap();
    if let Some(space) = spaces.iter().find(|space| space.kind == kind) {
        return space.id;
    }
    let owner = db::boards::owner(db, board).await.unwrap().expect("board exists");
    db::spaces::create(db, board, kind, kind.label(), None, owner, false).await.unwrap().id
}

/// The board's pages space, for page tests.
pub async fn notes(db: &PgPool, board: Uuid) -> Uuid {
    space_of(db, board, SpaceKind::Pages).await
}

/// The board's todo board, for work item tests.
pub async fn todo(db: &PgPool, board: Uuid) -> Uuid {
    space_of(db, board, SpaceKind::Todo).await
}
