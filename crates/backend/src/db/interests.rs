//! What people said they're after (`user_interests`), and whether they've
//! been through onboarding: a row means they have. With it, how they said
//! they'd use SandHouse (`Intent`).

use sqlx::{PgPool, types::Uuid};

use models::{
    onboarding::{Intent, StartInput},
    post::PostKind,
    user::User,
};

/// Whether they've been through `/welcome` (or signed up before it).
pub async fn onboarded(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    let done =
        sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM user_interests WHERE user_id = $1) AS "done!""#, user,)
            .fetch_one(db)
            .await?;
    Ok(done)
}

/// The kinds of post they picked; empty if none, or no row.
pub async fn kinds(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<PostKind>> {
    let kinds =
        sqlx::query_scalar!(r#"SELECT kinds AS "kinds: Vec<PostKind>" FROM user_interests WHERE user_id = $1"#, user,)
            .fetch_optional(db)
            .await?;
    Ok(kinds.unwrap_or_default())
}

/// How they said they'd use SandHouse; `None` before they've answered, or
/// for accounts from before the question.
pub async fn intent(db: &PgPool, user: Uuid) -> sqlx::Result<Option<Intent>> {
    let intent = sqlx::query_scalar!("SELECT intent FROM user_interests WHERE user_id = $1", user)
        .fetch_optional(db)
        .await?
        .flatten();
    Ok(intent.as_deref().and_then(Intent::from_slug))
}

/// Changes how they said they'd use SandHouse (Settings), marking
/// onboarding done if it wasn't.
pub async fn set_intent(db: &PgPool, user: Uuid, intent: Intent) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_interests (user_id, intent) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET intent = EXCLUDED.intent",
        user,
        intent.slug(),
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The welcome page's first screen, all or nothing: the username if given,
/// and how they'll use SandHouse, which marks onboarding done. Returns the
/// updated user, or `None` if the username is taken. `input` must be
/// normalized and validated.
pub async fn start_onboarding(db: &PgPool, user: Uuid, input: &StartInput) -> sqlx::Result<Option<User>> {
    let mut tx = db.begin().await?;
    let updated = sqlx::query_as!(
        User,
        "UPDATE users SET username = COALESCE($2, username) WHERE id = $1 RETURNING *",
        user,
        input.username(),
    )
    .fetch_one(&mut *tx)
    .await;
    let updated = match updated {
        // Dropping the transaction rolls it back.
        Err(sqlx::Error::Database(err)) if err.constraint() == Some("users_username_key") => return Ok(None),
        other => other?,
    };
    sqlx::query!(
        "INSERT INTO user_interests (user_id, intent) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET intent = EXCLUDED.intent",
        user,
        input.intent.slug(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(updated))
}

/// The profile's last screen: their bio, when they wrote one. `bio` must
/// be trimmed and validated.
pub async fn set_bio(db: &PgPool, user: Uuid, bio: &str) -> sqlx::Result<()> {
    if bio.is_empty() {
        return Ok(());
    }
    sqlx::query!("UPDATE users SET bio = $2 WHERE id = $1", user, bio).execute(db).await?;
    Ok(())
}
