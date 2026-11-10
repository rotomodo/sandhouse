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
pub mod apps;
pub mod blocks;
pub mod boards;
pub mod channel_files;
pub mod channels;
pub mod comments;
pub mod cycles;
pub mod diagrams;
pub mod direct;
pub mod docs;
pub mod email_verifications;
pub mod embed_jobs;
pub mod embeddings;
pub mod events;
pub mod friends;
pub mod guests;
pub mod history;
pub mod identities;
pub mod inbox;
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
pub mod presentations;
pub mod push;
pub mod rate_limits;
pub mod reports;
pub mod responses;
pub mod sessions;
pub mod sitemap;
pub mod space_order;
pub mod space_docs;
pub mod spaces;
pub mod stored_objects;
pub mod study;
pub mod subitems;
pub(crate) mod trash;
pub mod users;
pub mod work_items;

use sqlx::Postgres;
use sqlx::postgres::{PgArguments, PgExecutor};
use sqlx::query::Query;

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
