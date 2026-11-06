//! Pictures attached to posts, stored already re-encoded; their bytes are
//! the object `object_key` (see `crate::files`).

use sqlx::{PgPool, types::Uuid};

pub struct PostImage {
    pub content_type: String,
    pub object_key: String,
}

/// Records picture `id`, its bytes already kept as `image.object_key`.
pub async fn create(db: &PgPool, id: Uuid, uploader: Uuid, image: &PostImage) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO post_images (id, uploader_id, content_type, object_key) VALUES ($1, $2, $3, $4)",
        id,
        uploader,
        image.content_type,
        image.object_key,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// How many pictures someone has uploaded in the past hour.
pub async fn uploaded_last_hour(db: &PgPool, uploader: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM post_images
           WHERE uploader_id = $1 AND created_at > now() - interval '1 hour'"#,
        uploader,
    )
    .fetch_one(db)
    .await
}

pub async fn find(db: &PgPool, id: Uuid) -> sqlx::Result<Option<PostImage>> {
    sqlx::query_as!(
        PostImage,
        "SELECT content_type, object_key FROM post_images WHERE id = $1",
        id,
    )
    .fetch_optional(db)
    .await
}
