use chrono::{DateTime, Utc};
use models::{
    admin::{AdminUser, UserCounts},
    matching::Member,
    onboarding::Intent,
    user::{Profile, PublicUser, User},
};
use sqlx::{Acquire, PgExecutor, PgPool, Postgres, types::Uuid};

use super::Affects;

// Every users column is safe to expose, so rows are read straight into the
// shared User. `SELECT *` keeps the check two-way: a column without a field,
// or a field without a column, fails to compile.

pub async fn find_by_id(db: impl PgExecutor<'_>, id: Uuid) -> sqlx::Result<Option<User>> {
    sqlx::query_as!(User, "SELECT * FROM users WHERE id = $1 AND NOT is_app", id).fetch_optional(db).await
}

/// Just the columns a `Profile` shows, so the email is never read into one.
struct ProfileRow {
    id: Uuid,
    username: Option<String>,
    avatar_url: Option<String>,
    bio: Option<String>,
    social_links: Vec<String>,
    created_at: DateTime<Utc>,
}

impl From<ProfileRow> for Profile {
    fn from(row: ProfileRow) -> Self {
        Profile {
            user: PublicUser::new(row.id, row.username, row.avatar_url),
            bio: row.bio,
            social_links: row.social_links,
            joined_at: row.created_at,
        }
    }
}

/// Someone's public profile by `handle` (see `PublicUser::handle`): their id
/// if it parses as one, otherwise their username in any case. Usernames are
/// too short to parse as an id, so the two can't be confused.
pub async fn find_profile(db: &PgPool, handle: &str) -> sqlx::Result<Option<Profile>> {
    let row = match handle.parse::<Uuid>() {
        Ok(id) => {
            sqlx::query_as!(
                ProfileRow,
                "SELECT id, username, avatar_url, bio, social_links, created_at FROM users
                 WHERE id = $1 AND suspended_at IS NULL AND NOT is_guest AND NOT is_app",
                id,
            )
            .fetch_optional(db)
            .await?
        }
        // Served by the users_username_key index on lower(username).
        Err(_) => {
            sqlx::query_as!(
                ProfileRow,
                "SELECT id, username, avatar_url, bio, social_links, created_at FROM users
                 WHERE lower(username) = lower($1) AND suspended_at IS NULL AND NOT is_app",
                handle,
            )
            .fetch_optional(db)
            .await?
        }
    };
    Ok(row.map(Profile::from))
}

/// Who a provider's sign-in turned out to be.
pub struct Identified {
    pub user: User,
    /// Whether this sign-in made the account (a sign-up), rather than
    /// finding it or linking an existing one.
    pub created: bool,
}

/// Resolves a sign-in from an external provider to a user, creating the user
/// or linking the identity to an existing account on first use. `picture` is
/// the provider's profile photo, used for users who don't have an avatar.
///
/// Linking goes by email, so callers must only pass an email the provider has
/// verified; otherwise anyone could claim an account by typing its address.
pub async fn find_or_create_from_identity(
    db: &PgPool,
    provider: &str,
    subject: &str,
    verified_email: &str,
    picture: Option<&str>,
) -> sqlx::Result<Identified> {
    let mut tx = db.begin().await?;

    let existing = sqlx::query_as!(
        User,
        "SELECT u.* FROM user_identities i JOIN users u ON u.id = i.user_id
         WHERE i.provider = $1 AND i.subject = $2",
        provider,
        subject,
    )
    .fetch_optional(&mut *tx)
    .await?;

    let (user, created) = match existing {
        Some(user) => (user, false),
        None => link_identity(&mut tx, provider, subject, verified_email).await?,
    };

    // Fill in the provider's photo for users without an avatar, including
    // ones who removed theirs (it comes back on their next sign-in).
    let user = match picture {
        Some(picture) if user.avatar_url.is_none() => {
            sqlx::query_as!(User, "UPDATE users SET avatar_url = $2 WHERE id = $1 RETURNING *", user.id, picture,)
                .fetch_one(&mut *tx)
                .await?
        }
        _ => user,
    };

    tx.commit().await?;
    Ok(Identified { user, created })
}

/// First sign-in with this identity: a new user (`true`), or an existing one
/// with the same email.
async fn link_identity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    provider: &str,
    subject: &str,
    verified_email: &str,
) -> sqlx::Result<(User, bool)> {
    let created = sqlx::query_as!(
        User,
        "INSERT INTO users (email, email_verified) VALUES ($1, true)
         ON CONFLICT ((lower(email))) WHERE email <> '' DO NOTHING
         RETURNING *",
        verified_email,
    )
    .fetch_optional(&mut **tx)
    .await?;
    // Someone has the email already: they get linked, not duplicated. The
    // lock holds the row while their other sign-ins may be dropped below.
    let (user, created) = match created {
        Some(user) => (user, true),
        None => {
            let user = sqlx::query_as!(
                User,
                "SELECT * FROM users WHERE lower(email) = lower($1) AND NOT is_guest FOR UPDATE",
                verified_email,
            )
            .fetch_one(&mut **tx)
            .await?;
            (user, false)
        }
    };

    sqlx::query!(
        "INSERT INTO user_identities (user_id, provider, subject) VALUES ($1, $2, $3)",
        user.id,
        provider,
        subject,
    )
    .execute(&mut **tx)
    .await?;

    if user.email_verified {
        return Ok((user, created));
    }

    // An existing account whose email nobody verified: a password sign-up,
    // or an account that changed its email. Anyone could have typed this
    // address before its owner showed up with a verified one, so the owner
    // gets the account and every other way into it goes: the password, other
    // linked identities, and open sessions. A real owner who set that
    // password just signs in with the provider from now on.
    sqlx::query!("DELETE FROM user_passwords WHERE user_id = $1", user.id).execute(&mut **tx).await?;
    sqlx::query!(
        "DELETE FROM user_identities WHERE user_id = $1 AND (provider, subject) <> ($2, $3)",
        user.id,
        provider,
        subject,
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("DELETE FROM sessions WHERE user_id = $1", user.id).execute(&mut **tx).await?;
    tracing::warn!(user_id = %user.id, provider, "verified an unverified account's email; dropped its other sign-ins and sessions");

    let user = sqlx::query_as!(User, "UPDATE users SET email_verified = true WHERE id = $1 RETURNING *", user.id,)
        .fetch_one(&mut **tx)
        .await?;
    Ok((user, false))
}

/// Sets the user's username. `None` if someone else has it, in any case.
pub async fn set_username(db: impl PgExecutor<'_>, id: Uuid, username: &str) -> sqlx::Result<Option<User>> {
    let result = sqlx::query_as!(User, "UPDATE users SET username = $2 WHERE id = $1 RETURNING *", id, username,)
        .fetch_one(db)
        .await;
    super::unless_taken(result, "users_username_key")
}

/// Replaces the bio and links, and lists the links' sites in `link_sites`
/// so their icons can be fetched. `domains` are the links' `link_domain`s.
pub async fn set_profile(
    db: impl Acquire<'_, Database = Postgres>,
    id: Uuid,
    bio: Option<&str>,
    links: &[String],
    domains: &[String],
) -> sqlx::Result<User> {
    let mut tx = db.begin().await?;
    let user = sqlx::query_as!(
        User,
        "UPDATE users SET bio = $2, social_links = $3 WHERE id = $1 RETURNING *",
        id,
        bio,
        links,
    )
    .fetch_one(&mut *tx)
    .await?;
    super::link_sites::add(&mut *tx, domains).await?;
    tx.commit().await?;
    Ok(user)
}

/// A new bio and links, as `set_profile` takes them.
pub struct About<'a> {
    pub bio: Option<&'a str>,
    pub links: &'a [String],
    /// The links' `link_domain`s.
    pub domains: &'a [String],
}

/// `set_username` and `set_profile` in one transaction, either left out
/// (`None`): the user as saved, or `None` if the username is taken, and
/// then nothing's changed.
pub async fn save_profile(
    db: &PgPool,
    id: Uuid,
    username: Option<&str>,
    about: Option<About<'_>>,
) -> sqlx::Result<Option<User>> {
    let mut tx = db.begin().await?;
    let mut saved = None;
    if let Some(username) = username {
        let Some(user) = set_username(&mut *tx, id, username).await? else {
            return Ok(None);
        };
        saved = Some(user);
    }
    if let Some(about) = about {
        saved = Some(set_profile(&mut *tx, id, about.bio, about.links, about.domains).await?);
    }
    let saved = match saved {
        Some(user) => user,
        None => find_by_id(&mut *tx, id).await?.ok_or(sqlx::Error::RowNotFound)?,
    };
    tx.commit().await?;
    Ok(Some(saved))
}

/// Makes a verified account an admin, for `auth::admin_domain`.
pub async fn make_admin(db: &PgPool, id: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE users SET is_superuser = true WHERE id = $1 AND email_verified", id).execute(db).await?;
    Ok(())
}

/// Changes the email. The new one is unverified unless only its case changed.
/// `None` if another account has it.
pub async fn set_email(db: &PgPool, id: Uuid, email: &str) -> sqlx::Result<Option<User>> {
    let result = sqlx::query_as!(
        User,
        "UPDATE users SET email = $2, email_verified = email_verified AND lower(email) = lower($2)
         WHERE id = $1 RETURNING *",
        id,
        email,
    )
    .fetch_one(db)
    .await;
    super::unless_taken(result, "users_email_key")
}

pub async fn set_avatar_url(db: &PgPool, id: Uuid, url: Option<&str>) -> sqlx::Result<User> {
    sqlx::query_as!(User, "UPDATE users SET avatar_url = $2 WHERE id = $1 RETURNING *", id, url).fetch_one(db).await
}

/// Deletes the user and everything that's theirs: the foreign keys cascade
/// to sessions, identities, password, settings, avatar, posts (with their
/// comments, likes and responses), comments, likes, responses, uploaded
/// images and messages. Direct chats go too (`direct::delete_all_of`), so
/// the other person isn't left with a chat missing half its messages.
/// False if there was no such user.
pub async fn delete(db: &PgPool, id: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    super::direct::delete_all_of(&mut tx, id).await?;
    let deleted = sqlx::query!("DELETE FROM users WHERE id = $1", id).any(&mut *tx).await?;
    tx.commit().await?;
    Ok(deleted)
}

/// Signed-up accounts for the admin page, newest first: those that joined
/// before `before` (the last one of the page before), whose email or
/// username contains `search`. Guests aren't listed.
pub async fn for_admin(
    db: &PgPool,
    search: Option<&str>,
    before: Option<DateTime<Utc>>,
    limit: i64,
) -> sqlx::Result<Vec<AdminUser>> {
    let pattern = search.map(|text| format!("%{}%", super::like_escape(text)));
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, u.email, u.email_verified, u.is_superuser,
                  u.suspended_at IS NOT NULL AS "suspended!", u.created_at,
                  EXISTS (SELECT 1 FROM user_passwords p WHERE p.user_id = u.id) AS "has_password!",
                  ARRAY(SELECT i.provider FROM user_identities i WHERE i.user_id = u.id ORDER BY i.provider)
                      AS "providers!",
                  ui.intent AS "intent?: Intent",
                  m.member AS "member?: Member",
                  m.school AS "school?",
                  (SELECT count(*) FROM board_members b WHERE b.user_id = u.id AND b.joined_at IS NOT NULL)
                      AS "boards!",
                  (SELECT max(s.created_at) FROM sessions s WHERE s.user_id = u.id) AS last_sign_in
           FROM users u
           LEFT JOIN user_interests ui ON ui.user_id = u.id
           LEFT JOIN user_match_profiles m ON m.user_id = u.id
           WHERE NOT u.is_guest AND NOT u.is_app
             AND ($1::timestamptz IS NULL OR u.created_at < $1)
             AND ($2::text IS NULL OR u.email ILIKE $2 OR u.username ILIKE $2)
           ORDER BY u.created_at DESC
           LIMIT $3"#,
        before,
        pattern,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let password = r.has_password.then(|| "password".to_owned());
            AdminUser {
                user: PublicUser::new(r.id, r.username, r.avatar_url),
                email: r.email,
                email_verified: r.email_verified,
                is_superuser: r.is_superuser,
                suspended: r.suspended,
                created_at: r.created_at,
                sign_in: password.into_iter().chain(r.providers).collect(),
                intent: r.intent,
                member: r.member,
                school: r.school.filter(|school| !school.is_empty()),
                boards: r.boards,
                last_sign_in: r.last_sign_in,
            }
        })
        .collect())
}

/// Totals for the top of the admin page's Users tab.
pub async fn counts(db: &PgPool) -> sqlx::Result<UserCounts> {
    sqlx::query_as!(
        UserCounts,
        r#"SELECT count(*) FILTER (WHERE NOT is_guest AND NOT is_app) AS "accounts!",
                  count(*) FILTER (WHERE NOT is_guest AND NOT is_app AND email_verified) AS "verified!",
                  count(*) FILTER (WHERE NOT is_guest AND NOT is_app AND created_at > now() - interval '7 days') AS "new_this_week!",
                  count(*) FILTER (WHERE NOT is_guest AND NOT is_app AND created_at > now() - interval '30 days') AS "new_this_month!",
                  count(*) FILTER (WHERE is_guest) AS "guests!"
           FROM users"#,
    )
    .fetch_one(db)
    .await
}
