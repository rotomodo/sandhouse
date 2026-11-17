//! 20261222000001: what each page links to (`space_docs.wiki_links`), for
//! the pages there before it was kept. Worked out from the text the row
//! already keeps (`plain_text`: the title, a blank line, the body), as
//! "Linked from" worked it out before, so only where it's read changes.

use models::{page::PAGE, space_doc::Kind, wiki::link_targets};
use sqlx::{PgConnection, Postgres, Transaction, types::Uuid};

use crate::db::pages::body_in;

/// Whether any page has yet to have its links worked out.
pub async fn needed(db: &mut PgConnection) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM space_docs WHERE kind = $1 AND wiki_links IS NULL) AS "needed!""#,
        PAGE.name(),
    )
    .fetch_one(db)
    .await
}

pub async fn run(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    let rows = sqlx::query!(
        "SELECT id, title, plain_text FROM space_docs WHERE kind = $1 AND wiki_links IS NULL FOR UPDATE",
        PAGE.name(),
    )
    .fetch_all(&mut **tx)
    .await?;
    // Each page's list as JSON: one statement takes them all, which a
    // `text[][]` can't (its rows would all need the same length).
    let mut ids: Vec<Uuid> = Vec::with_capacity(rows.len());
    let mut links: Vec<String> = Vec::with_capacity(rows.len());
    for row in &rows {
        ids.push(row.id);
        links.push(serde_json::to_string(&link_targets(body_in(&row.title, &row.plain_text)))?);
    }
    let updated = sqlx::query!(
        "UPDATE space_docs d SET wiki_links = ARRAY(SELECT jsonb_array_elements_text(m.links::jsonb))
         FROM unnest($1::uuid[], $2::text[]) AS m(id, links)
         WHERE d.id = m.id",
        &ids,
        &links,
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    anyhow::ensure!(!needed(tx).await?, "pages are still without their links after the move");
    Ok(format!("worked out what {updated} pages link to"))
}
