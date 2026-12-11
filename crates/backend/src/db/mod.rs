//! Database access. Every query goes through sqlx's checked macros
//! (`query!`, `query_as!`), which compare SQL, column types and nullability
//! against the live schema at compile time, so the structs here can't drift
//! from postgres without a build error.
//!
//! A function an action chains with others takes `impl PgExecutor<'_>`, or
//! `impl Acquire<'_, Database = Postgres>` if it opens a transaction of its
//! own, rather than `&PgPool`. The action can then pass `&mut *tx` to make
//! the whole change one transaction (in which a function's own `begin()` is
//! a savepoint). See `actions::spaces::create`.
pub mod account;
pub mod api_tokens;
pub mod blocks;
pub mod boards;
pub mod carets;
pub mod channel_files;
pub mod channels;
pub mod comments;
pub mod cycles;
pub mod diagrams;
pub mod direct;
pub mod email_verifications;
pub mod embed_jobs;
pub mod embeddings;
pub mod events;
pub mod friends;
pub mod guests;
pub mod history;
pub mod identities;
pub mod inbox;
pub mod inbox_emails;
pub mod interests;
pub mod item_comments;
pub mod items;
pub mod labels;
pub mod latex;
pub mod link_sites;
pub mod match_profiles;
pub mod meetings;
pub mod notify;
pub mod oauth;
pub mod pages;
pub mod password_resets;
pub mod passwords;
pub mod post_images;
pub mod posts;
pub mod push;
pub mod rate_limits;
pub mod reports;
pub mod sessions;
pub mod signup_sources;
pub mod sitemap;
pub mod space_docs;
pub mod space_order;
pub mod spaces;
pub mod stored_objects;
pub mod study;
pub mod subitems;
pub mod sync;
pub mod users;
pub mod webhooks;
pub mod work_items;

use sqlx::Postgres;
use sqlx::postgres::{PgArguments, PgExecutor};
use sqlx::query::Query;

/// What a stored value that doesn't read back as what it should be becomes
/// (a document that won't parse or doesn't fit its kind, JSON of the wrong
/// shape), or one that won't go in: sqlx's own error for a value it can't
/// decode, so callers treat it like any other failed query. That shouldn't
/// happen; a document that's simply not there is `None`, never this.
pub(crate) fn decode(err: impl Into<sqlx::error::BoxDynError>) -> sqlx::Error {
    sqlx::Error::Decode(err.into())
}

/// Whether `err` is a write that broke unique constraint (or index)
/// `constraint`: the name or address someone else has already.
pub(crate) fn taken(err: &sqlx::Error, constraint: &str) -> bool {
    err.as_database_error().and_then(|err| err.constraint()) == Some(constraint)
}

/// `result`, but `Ok(None)` if it failed for breaking unique constraint
/// `constraint` (`taken`).
pub(crate) fn unless_taken<T>(result: sqlx::Result<T>, constraint: &str) -> sqlx::Result<Option<T>> {
    match result {
        Err(err) if taken(&err, constraint) => Ok(None),
        other => other.map(Some),
    }
}

/// `text` with LIKE's wildcards taken literally.
pub(crate) fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// Runs a write and says whether it touched rows, for the many queries whose
/// answer is "did that exist / was it allowed": `query!(...).one(db).await?`
/// in place of `.execute(db).await?.rows_affected() == 1`. Works with a pool
/// or `&mut *tx`.
pub(crate) trait Affects {
    /// Whether exactly one row changed.
    async fn one<'c, E: PgExecutor<'c>>(self, db: E) -> sqlx::Result<bool>;
    /// Whether any row changed.
    async fn any<'c, E: PgExecutor<'c>>(self, db: E) -> sqlx::Result<bool>;
}

impl Affects for Query<'_, Postgres, PgArguments> {
    async fn one<'c, E: PgExecutor<'c>>(self, db: E) -> sqlx::Result<bool> {
        Ok(self.execute(db).await?.rows_affected() == 1)
    }

    async fn any<'c, E: PgExecutor<'c>>(self, db: E) -> sqlx::Result<bool> {
        Ok(self.execute(db).await?.rows_affected() > 0)
    }
}
