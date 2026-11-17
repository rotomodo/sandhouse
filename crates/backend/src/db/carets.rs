//! Where people's carets are (`backend::carets`): said to every server on
//! `bus::CARETS_CHANNEL` and never stored, as they're only worth anything
//! for the moment.

use sqlx::PgPool;

use crate::bus::CARETS_CHANNEL;

/// Says `notice` (`carets::CaretNotice` as JSON) to every server.
pub async fn announce(db: &PgPool, notice: &str) -> sqlx::Result<()> {
    sqlx::query!("SELECT pg_notify($1, $2)", CARETS_CHANNEL, notice).execute(db).await?;
    Ok(())
}
