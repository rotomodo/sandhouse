//! Account settings, avatars and the facts the account page needs.

use sqlx::{PgPool, types::Uuid};

use models::{
    account::WorkItemsLayout,
    theme::{Appearance, ColorScheme, TextSize, Theme},
};

pub async fn has_password(db: &PgPool, user_id: Uuid) -> sqlx::Result<bool> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM user_passwords WHERE user_id = $1) AS "exists!""#,
        user_id,
    )
    .fetch_one(db)
    .await?;
    Ok(row.exists)
}

pub async fn has_identity(db: &PgPool, user_id: Uuid, provider: &str) -> sqlx::Result<bool> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM user_identities WHERE user_id = $1 AND provider = $2) AS "exists!""#,
        user_id,
        provider,
    )
    .fetch_one(db)
    .await?;
    Ok(row.exists)
}

/// How the site looks for the user; the defaults for users who never
/// changed it.
pub async fn appearance(db: &PgPool, user_id: Uuid) -> sqlx::Result<Appearance> {
    let row = sqlx::query!(
        r#"SELECT theme AS "scheme: ColorScheme", color_theme, text_size FROM user_settings WHERE user_id = $1"#,
        user_id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map_or_else(Appearance::default, |row| Appearance {
        scheme: row.scheme,
        theme: Theme::from_slug(&row.color_theme),
        text_size: TextSize::from_slug(&row.text_size),
    }))
}

pub async fn set_appearance(db: &PgPool, user_id: Uuid, appearance: Appearance) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_settings (user_id, theme, color_theme, text_size) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id) DO UPDATE
         SET theme = EXCLUDED.theme, color_theme = EXCLUDED.color_theme, text_size = EXCLUDED.text_size",
        user_id,
        appearance.scheme as ColorScheme,
        appearance.theme.slug(),
        appearance.text_size.slug(),
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Light or dark alone, for apps from before `Appearance`.
pub async fn set_color_scheme(db: &PgPool, user_id: Uuid, scheme: ColorScheme) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_settings (user_id, theme) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET theme = EXCLUDED.theme",
        user_id,
        scheme as ColorScheme,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// How the user last laid out work items; the default for users who never
/// switched.
pub async fn work_items_layout(db: &PgPool, user_id: Uuid) -> sqlx::Result<WorkItemsLayout> {
    let layout = sqlx::query_scalar!(
        r#"SELECT work_items_layout AS "layout: WorkItemsLayout" FROM user_settings WHERE user_id = $1"#,
        user_id,
    )
    .fetch_optional(db)
    .await?;
    Ok(layout.unwrap_or_default())
}

pub async fn set_work_items_layout(db: &PgPool, user_id: Uuid, layout: WorkItemsLayout) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_settings (user_id, work_items_layout) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET work_items_layout = EXCLUDED.work_items_layout",
        user_id,
        layout as WorkItemsLayout,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// An uploaded avatar: its type, and the object its bytes are (see
/// `crate::files`).
pub struct Avatar {
    pub content_type: String,
    pub object_key: String,
}

/// Points the user at a newly uploaded avatar (the last one's object goes).
/// The URL carries the upload time so browsers can cache each version
/// forever.
pub async fn save_avatar(db: &PgPool, user_id: Uuid, avatar: &Avatar) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    let updated_at = sqlx::query_scalar!(
        "INSERT INTO user_avatars (user_id, content_type, object_key) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE
         SET content_type = EXCLUDED.content_type, object_key = EXCLUDED.object_key, updated_at = now()
         RETURNING updated_at",
        user_id,
        avatar.content_type,
        avatar.object_key,
    )
    .fetch_one(&mut *tx)
    .await?;

    let url = format!("/api/users/{user_id}/avatar?v={}", updated_at.timestamp_millis());
    sqlx::query!("UPDATE users SET avatar_url = $2 WHERE id = $1", user_id, url)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// Back to the default: drops the upload, if any, and the avatar URL,
/// whether it pointed at the upload or at a Google photo.
pub async fn remove_avatar(db: &PgPool, user_id: Uuid) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query!("DELETE FROM user_avatars WHERE user_id = $1", user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("UPDATE users SET avatar_url = NULL WHERE id = $1", user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

pub async fn avatar(db: &PgPool, user_id: Uuid) -> sqlx::Result<Option<Avatar>> {
    sqlx::query_as!(
        Avatar,
        "SELECT content_type, object_key FROM user_avatars WHERE user_id = $1",
        user_id,
    )
    .fetch_optional(db)
    .await
}
