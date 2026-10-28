//! What people said they're after (`user_interests`), and whether they've
//! been through onboarding: a row means they have.

use sqlx::{PgPool, types::Uuid};

use crate::models::{onboarding::OnboardingInput, post::PostKind, user::User};

/// Whether they've been through `/welcome` (or signed up before it).
pub async fn onboarded(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM user_interests WHERE user_id = $1) AS "done!""#,
        user,
    )
    .fetch_one(db)
    .await?;
    Ok(done)
}

/// The kinds of post they picked; empty if none, or no row.
pub async fn kinds(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<PostKind>> {
    let kinds = sqlx::query_scalar!(
        r#"SELECT kinds AS "kinds: Vec<PostKind>" FROM user_interests WHERE user_id = $1"#,
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(kinds.unwrap_or_default())
}

/// Their kinds and tags; empty if none, or no row.
pub async fn get(db: &PgPool, user: Uuid) -> sqlx::Result<(Vec<PostKind>, Vec<String>)> {
    let row = sqlx::query!(
        r#"SELECT kinds AS "kinds: Vec<PostKind>", tags FROM user_interests WHERE user_id = $1"#,
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.kinds, row.tags)).unwrap_or_default())
}

/// Marks onboarding done without touching what they've picked, for "Skip
/// for now" (which may come after some screens were saved).
pub async fn skip_onboarding(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO user_interests (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING", user)
        .execute(db)
        .await?;
    Ok(())
}

/// Saves the welcome form, all or nothing: the username and bio if given,
/// and the interests, replacing any from before. Returns the updated user,
/// or `None` if the username is taken. `input` must be normalized and
/// validated.
pub async fn finish_onboarding(db: &PgPool, user: Uuid, input: &OnboardingInput) -> sqlx::Result<Option<User>> {
    let mut tx = db.begin().await?;
    let updated = sqlx::query_as!(
        User,
        "UPDATE users SET username = COALESCE($2, username), bio = COALESCE($3, bio)
         WHERE id = $1 RETURNING *",
        user,
        input.username(),
        input.bio(),
    )
    .fetch_one(&mut *tx)
    .await;
    let updated = match updated {
        // Dropping the transaction rolls it back.
        Err(sqlx::Error::Database(err)) if err.constraint() == Some("users_username_key") => return Ok(None),
        other => other?,
    };
    sqlx::query!(
        "INSERT INTO user_interests (user_id, kinds, tags) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET kinds = EXCLUDED.kinds, tags = EXCLUDED.tags",
        user,
        &input.kinds as &[PostKind],
        &input.tags,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(updated))
}
