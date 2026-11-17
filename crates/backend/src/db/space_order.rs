//! What `space_order` reads and keeps (migrations/*_space_order.sql): how
//! much boards use each kind of space, boards' vectors and nearest
//! clusters, and the clusters themselves.

use std::collections::HashMap;

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::space::SpaceKind;

/// Each kind's use on `board`: its spaces of that kind (out of the trash),
/// plus the days in the last `days` that something in them changed, each
/// worth half as much every `half_life` days back.
pub async fn usage(db: &PgPool, board: Uuid, days: i32, half_life: f64) -> sqlx::Result<Vec<(SpaceKind, f32)>> {
    let rows = sqlx::query!(
        r#"SELECT s.kind AS "kind!: SpaceKind",
                  (count(DISTINCT s.id) + COALESCE(sum(power(0.5, (current_date - a.day) / $3::float8)), 0))::real AS "used!"
           FROM spaces s
           LEFT JOIN space_activity a ON a.space_id = s.id AND a.day > current_date - $2::int
           WHERE s.board_id = $1 AND s.trashed_at IS NULL
           GROUP BY s.kind"#,
        board,
        days,
        half_life,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.kind, row.used)).collect())
}

/// `usage` for every board that has any spaces.
pub async fn all_usage(db: &PgPool, days: i32, half_life: f64) -> sqlx::Result<HashMap<Uuid, Vec<(SpaceKind, f32)>>> {
    let rows = sqlx::query!(
        r#"SELECT s.board_id, s.kind AS "kind!: SpaceKind",
                  (count(DISTINCT s.id) + COALESCE(sum(power(0.5, (current_date - a.day) / $2::float8)), 0))::real AS "used!"
           FROM spaces s
           LEFT JOIN space_activity a ON a.space_id = s.id AND a.day > current_date - $1::int
           WHERE s.trashed_at IS NULL
           GROUP BY s.board_id, s.kind"#,
        days,
        half_life,
    )
    .fetch_all(db)
    .await?;
    let mut usage: HashMap<Uuid, Vec<(SpaceKind, f32)>> = HashMap::new();
    for row in rows {
        usage.entry(row.board_id).or_default().push((row.kind, row.used));
    }
    Ok(usage)
}

/// What boards like `board` use: its nearest clusters' shares, by how near
/// each is. Empty if it hasn't been placed in any.
pub async fn neighbour_shares(db: &PgPool, model: &str, board: Uuid) -> sqlx::Result<Vec<(SpaceKind, f32)>> {
    let rows = sqlx::query!(
        r#"SELECT k.kind AS "kind!: SpaceKind", sum(k.share * w.weight)::real AS "share!"
           FROM board_embeddings e
           CROSS JOIN LATERAL unnest(e.clusters, e.weights) AS w(number, weight)
           JOIN board_cluster_kinds k ON k.model = e.model AND k.number = w.number
           WHERE e.board_id = $1 AND e.model = $2
           GROUP BY k.kind"#,
        board,
        model,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.kind, row.share)).collect())
}

/// What every board uses, on average (cluster 0). Empty before the first
/// `space_order::rebuild`.
pub async fn everyones_shares(db: &PgPool, model: &str) -> sqlx::Result<Vec<(SpaceKind, f32)>> {
    let rows = sqlx::query!(
        r#"SELECT kind AS "kind: SpaceKind", share FROM board_cluster_kinds WHERE model = $1 AND number = 0"#,
        model,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.kind, row.share)).collect())
}

/// Every board's vector from `model`.
pub async fn board_vectors(db: &PgPool, model: &str) -> sqlx::Result<Vec<(Uuid, HalfVector)>> {
    let rows = sqlx::query!(
        r#"SELECT board_id, embedding AS "embedding: HalfVector" FROM board_embeddings WHERE model = $1 ORDER BY board_id"#,
        model,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.board_id, row.embedding)).collect())
}

/// The clusters' centres (not cluster 0, which has none), by number.
pub async fn centroids(db: &PgPool, model: &str) -> sqlx::Result<Vec<(i16, Vec<f32>)>> {
    let rows = sqlx::query!(
        "SELECT number, centroid FROM board_clusters WHERE model = $1 AND number > 0 ORDER BY number",
        model,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.number, row.centroid)).collect())
}

/// Where a board sits: its nearest clusters, nearest first, with weights.
pub struct Place {
    pub board: Uuid,
    pub clusters: Vec<i16>,
    pub weights: Vec<f32>,
}

/// A cluster as `rebuild` made it.
pub struct NewCluster {
    pub number: i16,
    /// Empty for cluster 0.
    pub centroid: Vec<f32>,
    pub boards: i32,
    pub shares: Vec<(SpaceKind, f32)>,
}

/// Puts boards in their clusters.
pub async fn set_places<'c, E: sqlx::PgExecutor<'c>>(db: E, model: &str, places: &[Place]) -> sqlx::Result<()> {
    // As text lists, since a uuid's clusters are a list of their own and
    // Postgres arrays of arrays must all be the same length.
    let list = |values: Vec<String>| values.join(",");
    let boards: Vec<Uuid> = places.iter().map(|place| place.board).collect();
    let clusters: Vec<String> =
        places.iter().map(|place| list(place.clusters.iter().map(i16::to_string).collect())).collect();
    let weights: Vec<String> =
        places.iter().map(|place| list(place.weights.iter().map(f32::to_string).collect())).collect();
    sqlx::query!(
        "UPDATE board_embeddings e
         SET clusters = string_to_array(p.clusters, ',')::smallint[], weights = string_to_array(p.weights, ',')::real[]
         FROM unnest($2::uuid[], $3::text[], $4::text[]) AS p(board_id, clusters, weights)
         WHERE e.board_id = p.board_id AND e.model = $1",
        model,
        &boards,
        &clusters,
        &weights,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Replaces `model`'s clusters with `clusters`, and the places of the
/// boards in `places`, all at once.
pub async fn replace_clusters(db: &PgPool, model: &str, clusters: &[NewCluster], places: &[Place]) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query!("DELETE FROM board_clusters WHERE model = $1", model).execute(&mut *tx).await?;
    // Every cluster in one statement and every share in another. Centroids
    // as text lists, as in `set_places`: cluster 0's is empty, and Postgres
    // arrays of arrays must all be the same length.
    let numbers: Vec<i16> = clusters.iter().map(|cluster| cluster.number).collect();
    let centroids: Vec<String> = clusters
        .iter()
        .map(|cluster| cluster.centroid.iter().map(f32::to_string).collect::<Vec<_>>().join(","))
        .collect();
    let sizes: Vec<i32> = clusters.iter().map(|cluster| cluster.boards).collect();
    sqlx::query!(
        "INSERT INTO board_clusters (model, number, centroid, boards)
         SELECT $1, c.number, string_to_array(c.centroid, ',')::real[], c.boards
         FROM unnest($2::smallint[], $3::text[], $4::int[]) AS c(number, centroid, boards)",
        model,
        &numbers,
        &centroids,
        &sizes,
    )
    .execute(&mut *tx)
    .await?;
    let each = clusters.iter().flat_map(|cluster| cluster.shares.iter().map(move |share| (cluster.number, share)));
    let (of, (kinds, shares)): (Vec<i16>, (Vec<String>, Vec<f32>)) =
        each.map(|(number, (kind, share))| (number, (kind.slug().to_owned(), *share))).unzip();
    sqlx::query!(
        "INSERT INTO board_cluster_kinds (model, number, kind, share)
         SELECT $1, t.number, t.kind::space_kind, t.share
         FROM unnest($2::smallint[], $3::text[], $4::real[]) AS t(number, kind, share)",
        model,
        &of,
        &kinds,
        &shares,
    )
    .execute(&mut *tx)
    .await?;
    // A board embedded since `places` was worked out keeps the place the
    // worker gave it, by the old numbering, until the next rebuild: close
    // enough for a day.
    set_places(&mut *tx, model, places).await?;
    tx.commit().await?;
    Ok(())
}

/// Forgets activity older than `days`; how many rows.
pub async fn prune_activity(db: &PgPool, days: i32) -> sqlx::Result<u64> {
    Ok(sqlx::query!("DELETE FROM space_activity WHERE day <= current_date - $1::int", days)
        .execute(db)
        .await?
        .rows_affected())
}
