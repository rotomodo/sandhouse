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
mod actions_files;
mod actions_images;
mod actions_meetings;
mod actions_pages;
mod api_tokens;
mod boards;
mod channel_files;
mod channels;
mod diagrams;
mod direct;
mod discover;
mod doc_stream;
mod email_verifications;
mod embed_jobs;
mod folders;
mod friends;
mod gateway;
mod guests;
mod history;
mod identities;
mod inbox;
mod inbox_emails;
mod interests;
mod invite_links;
mod items;
mod jobs;
mod labels;
mod latex;
mod link_sites;
mod match_profiles;
mod match_settings;
mod meetings;
mod oauth;
mod pages;
mod password_resets;
mod posts;
mod presentations;
mod private_channels;
mod push;
mod rate_limits;
mod roles;
mod safety;
mod seed;
mod signup_sources;
mod sitemap;
mod space_docs;
mod space_members;
mod space_order;
mod spaces;
mod stored_objects;
mod study;
mod subitems;
mod sync;
mod threads;
mod trash;
mod users;
mod webhooks;
mod wiki;
mod work_items;

use backend::{
    actions::{ActionResult, Actor},
    db::{
        self,
        latex::{Contents, Stored},
        space_docs::{Changed, Saved, WriteOpts},
        sync::Incoming,
    },
};
use models::{
    collab::Bytes,
    latex::{LATEX, LatexDoc, LatexProject},
    page::{PAGE, PageSummary, PageVersion},
    post::{PostInput, PostKind},
    space::{SpaceKind, Visibility},
    space_doc::{DocState, Kind, VersionView},
    sync::{Known, PushDoc, Pushed},
    user::User,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};
use tracing_subscriber::{Layer, layer::SubscriberExt, util::SubscriberInitExt};

/// Makes a space public, or the board's again (`set_visibility`, which
/// needs no one to make it private to for either).
pub async fn set_public(db: &PgPool, board: Uuid, space: Uuid, public: bool) -> bool {
    let to = if public { Visibility::Public } else { Visibility::Board };
    db::spaces::set_visibility(db, board, space, &to, Uuid::nil()).await.unwrap()
}

/// A signed-up user called `username`, with a matching email.
pub async fn user(db: &PgPool, username: &str) -> User {
    let user = without_username(db, &format!("{username}@test.invalid")).await;
    db::users::set_username(db, user.id, username).await.unwrap().expect("username is free")
}

/// A signed-up user who hasn't picked a username yet.
pub async fn without_username(db: &PgPool, email: &str) -> User {
    // Never checked here, so any string does.
    db::passwords::create_user(db, email, "not-a-real-hash").await.unwrap().expect("email is free")
}

/// What a post needs, with the rest left plain.
pub fn post_input(kind: PostKind, title: &str) -> PostInput {
    PostInput { kind, title: title.into(), body: format!("All about {title}."), image_url: None }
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
/// The documents of `kind` in the board's trash, as `viewer` sees it
/// (`db::space_docs::trashed`).
pub async fn trashed(
    db: &PgPool,
    board: Uuid,
    kind: &dyn models::space_doc::Kind,
    viewer: Uuid,
) -> Vec<db::space_docs::Trashed> {
    let trashed = db::space_docs::trashed(db, board, viewer).await.unwrap();
    trashed.into_iter().filter(|doc| doc.kind.name() == kind.name()).collect()
}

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

/// A new page in `space` (under `parent`), made as an app or MCP makes
/// one: a document (`actions::space_docs::create`).
pub async fn new_page(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    title: &str,
    body: &str,
) -> ActionResult<Uuid> {
    backend::actions::space_docs::create(actor, board, space, parent, &PAGE, json!({ "title": title, "body": body }))
        .await
}

/// What `edit_page` does to a page's body.
#[derive(Clone, Copy, Debug)]
pub enum Body<'a> {
    Keep,
    Replace(&'a str),
    /// Added after what's there, a blank line between.
    Append(&'a str),
}

/// Changes page `id`'s title (if given) and body by `by`, written whole
/// from the version read (as MCP's `write_file` does).
pub async fn edit_page(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    title: Option<&str>,
    body: Body<'_>,
) -> sqlx::Result<Changed<()>> {
    change_page(db, board, id, by, |page| {
        if let Some(title) = title {
            page["title"] = Value::String(title.to_owned());
        }
        let now = page["body"].as_str().unwrap_or_default();
        let body = match body {
            Body::Keep => return,
            Body::Replace(body) => body.to_owned(),
            Body::Append(more) if now.trim().is_empty() => more.to_owned(),
            Body::Append(more) => format!("{}\n\n{more}", now.trim_end()),
        };
        page["body"] = Value::String(body);
    })
    .await
}

/// Sets page `id`'s title and body; false if it's gone or in the trash.
pub async fn save_page(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str, body: &str) -> sqlx::Result<bool> {
    Ok(edit_page(db, board, id, by, Some(title), Body::Replace(body)).await? == Changed::Done(()))
}

/// Changes one field of page `id` (its `emoji`, `template`), or with
/// `None` takes it away.
pub async fn set_page_field(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    field: &str,
    value: Option<Value>,
) -> sqlx::Result<Changed<()>> {
    change_page(db, board, id, by, |page| match value {
        Some(value) => page[field] = value,
        None => {
            if let Value::Object(page) = page {
                page.remove(field);
            }
        }
    })
    .await
}

/// Reads page `id`, lets `edit` change it, and writes it back whole.
async fn change_page(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    edit: impl FnOnce(&mut Value),
) -> sqlx::Result<Changed<()>> {
    let Some(read) =
        db::space_docs::read(db, board, id).await?.filter(|read| read.live && read.kind.name() == PAGE.name())
    else {
        return Ok(Changed::Gone);
    };
    let mut page = read.value;
    edit(&mut page);
    Ok(match db::space_docs::write(db, board, id, page, by, WriteOpts::at(Some(&read.version))).await? {
        Saved::Kept { .. } => Changed::Done(()),
        Saved::Gone => Changed::Gone,
        Saved::Refused(why) => Changed::Refused(why),
        Saved::Removes => Changed::Refused("takes things out".into()),
    })
}

/// The board's pages and folders `viewer` sees, out of the trash, as an
/// app's side panel lists them from its documents.
pub async fn page_list(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let spaces: Vec<Uuid> = db::spaces::list(db, board, viewer).await?.into_iter().map(|space| space.id).collect();
    Ok(models::page::summaries(db::sync::metas(db, board, &spaces, None).await?))
}

/// A new LaTeX document called `title` in `space`, as the app makes one
/// (`LatexProject::starter`).
pub async fn latex_doc(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str) -> ActionResult<LatexDoc> {
    let value = serde_json::to_value(LatexProject::starter(title)).unwrap();
    let id = backend::actions::space_docs::create(actor, board, space, None, &LATEX, value).await?;
    backend::actions::latex::get(actor, board, id).await
}

/// What's in file `path` of a LaTeX document: its text, or an upload's
/// bytes.
pub async fn latex_file(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str) -> ActionResult<Contents> {
    Ok(match backend::actions::latex::read_stored(actor, board, doc, path).await? {
        Stored::Text(text) => Contents::Text(text),
        Stored::Object { key, .. } => Contents::Bytes(actor.state.files.get(&key).await?.expect("its object is kept")),
    })
}

/// Gives document `id` a new title as MCP's file tools would: read, then
/// written whole from the version read.
pub async fn retitle(actor: &Actor<'_>, board: Uuid, id: Uuid, title: &str) -> ActionResult<String> {
    let mut read = backend::actions::space_docs::read(actor, board, id).await?;
    read.value["title"] = Value::String(title.to_owned());
    backend::actions::space_docs::write(actor, board, id, Some(&read.version), read.value).await
}

/// Takes `edit` (raw Loro) into document `id` by `by`, as an app's push
/// does (`db::sync::push`).
pub async fn push_edit(db: &PgPool, board: Uuid, id: Uuid, edit: &[u8], by: Uuid) -> sqlx::Result<Pushed> {
    let incoming = Incoming { id, new: None, edit, may_remove: true, place: None, trash: None };
    Ok(db::sync::push(db, board, &[incoming], by).await?.remove(0))
}

/// Pushes `edit` to document `id` as `actor`'s app does
/// (`actions::sync::push`).
pub async fn push_doc(actor: &Actor<'_>, board: Uuid, id: Uuid, edit: &[u8]) -> ActionResult<Pushed> {
    let push = PushDoc { id, new: None, edit: Bytes(edit.to_vec()), place: None, trash: None };
    Ok(backend::actions::sync::push(actor, board, &[push]).await?.remove(0))
}

/// Version `version` of page `page`'s history as the history page shows
/// it; `None` if it isn't one of that page's (on `board`).
pub async fn page_version(db: &PgPool, board: Uuid, page: Uuid, version: Uuid) -> Option<PageVersion> {
    let (version, value, before) = db::space_docs::at_version(db, board, page, version).await.unwrap()?;
    Some(PageVersion::of(&VersionView { version, value, before }))
}

/// Puts document `doc` back to `version` of its history, by `by`, as
/// `actions::space_docs::restore_version` does: whether it was.
pub async fn restore_version(db: &PgPool, board: Uuid, doc: Uuid, version: Uuid, by: Uuid) -> bool {
    let Some((_, value, _)) = db::space_docs::at_version(db, board, doc, version).await.unwrap() else {
        return false;
    };
    let opts = WriteOpts { base: None, may_remove: true, apart: true };
    let saved = db::space_docs::write(db, board, doc, value, by, opts).await.unwrap();
    matches!(saved, db::space_docs::Saved::Kept { .. })
}

/// What an app with document `id` up to edit `since` (or without it)
/// pulls of it (`actions::sync::pull`).
pub async fn pull_doc(actor: &Actor<'_>, board: Uuid, id: Uuid, since: Option<i64>) -> ActionResult<DocState> {
    let known: Vec<Known> = since.map(|head| Known { id, head }).into_iter().collect();
    let pulled = backend::actions::sync::pull(actor, board, &known, &[id], true).await?;
    let state = pulled.states.into_iter().find(|(doc, _)| *doc == id).map(|(_, state)| state);
    Ok(state.expect("pulled"))
}

/// What `run` gives, and how many SQL statements it sent: each is a round
/// trip to the database, and a page waits on every one. sqlx logs each
/// statement (`sqlx::query`); `#[sqlx::test]` runs on one thread, so a
/// subscriber of this thread's alone counts this test's and no other's.
pub async fn statements<T>(run: impl Future<Output = T>) -> (T, usize) {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _counting = tracing_subscriber::registry().with(Statements(count.clone())).set_default();
    let out = run.await;
    (out, count.load(std::sync::atomic::Ordering::Relaxed))
}

struct Statements(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl<S: tracing::Subscriber> Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" {
            return;
        }
        // sqlx looks a type up the first time a connection meets it: once
        // a connection, not a request, and which connection a test gets
        // depends on what else is running. Not counted.
        struct Text(String);
        impl tracing::field::Visit for Text {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "db.statement" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        let mut text = Text(String::new());
        event.record(&mut text);
        if !text.0.contains("pg_catalog.") && !text.0.contains("::regtype") {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
