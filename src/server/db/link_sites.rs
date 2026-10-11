//! Sites people link to from their profiles, and their cached icons (see
//! `server::link_icons`).

use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool};

use crate::server::images::Encoded;

pub struct LinkSite {
    pub content_type: Option<String>,
    pub icon: Option<Vec<u8>>,
    /// `None` until the icon was first looked up.
    pub fetched_at: Option<DateTime<Utc>>,
}

/// Lists domains, leaving ones already there (and their icons) alone.
pub async fn add(db: impl PgExecutor<'_>, domains: &[String]) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO link_sites (domain) SELECT unnest($1::text[]) ON CONFLICT DO NOTHING",
        domains,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `None` when nobody has linked to the domain.
pub async fn find(db: &PgPool, domain: &str) -> sqlx::Result<Option<LinkSite>> {
    sqlx::query_as!(
        LinkSite,
        "SELECT content_type, icon, fetched_at FROM link_sites WHERE domain = $1",
        domain,
    )
    .fetch_optional(db)
    .await
}

/// Records a lookup: the icon found, or `None` for a site without one.
pub async fn set_icon(db: &PgPool, domain: &str, icon: Option<&Encoded>) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE link_sites SET content_type = $2, icon = $3, fetched_at = now() WHERE domain = $1",
        domain,
        icon.map(|icon| icon.content_type),
        icon.map(|icon| icon.data.as_slice()),
    )
    .execute(db)
    .await?;
    Ok(())
}
