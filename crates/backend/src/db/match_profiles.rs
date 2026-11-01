//! Match cards (`user_match_profiles`, `models::matching`): saving them,
//! and the pool the Matches view ranks.

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::{
    friend::Friendship,
    matching::{
        Ambition, Hours, MatchProfile, Member, Skill, Stage,
        filters::MatchFilters,
        from_slugs,
        fit::Fit,
        ranking::{self, Candidate, Matches},
        strength::{Extras, Strength},
        to_slugs,
    },
    person::Person,
    post::PostKind,
    user::PublicUser,
};

/// How many of the nearest people `pool` hands to the ranking. Plenty
/// while the site is small; ranking is in memory (see `ranking::rank`).
pub const POOL: i64 = 400;

struct Card {
    member: Option<String>,
    school: String,
    major: String,
    grad_year: Option<i16>,
    goals: Vec<String>,
    brings: Vec<String>,
    brings_other: String,
    seeks: Vec<String>,
    seeks_other: String,
    hours: Option<String>,
    stage: Option<String>,
    ambition: Option<String>,
    utc_offset: Option<i16>,
    open_to_partner: bool,
}

impl From<Card> for MatchProfile {
    fn from(row: Card) -> Self {
        MatchProfile {
            member: row.member.as_deref().and_then(Member::from_slug),
            school: row.school,
            major: row.major,
            grad_year: row.grad_year,
            goals: from_slugs(&row.goals),
            brings: from_slugs(&row.brings),
            brings_other: row.brings_other,
            seeks: from_slugs(&row.seeks),
            seeks_other: row.seeks_other,
            hours: row.hours.as_deref().and_then(Hours::from_slug),
            stage: row.stage.as_deref().and_then(Stage::from_slug),
            ambition: row.ambition.as_deref().and_then(Ambition::from_slug),
            utc_offset: row.utc_offset,
            open_to_partner: row.open_to_partner,
        }
    }
}

/// Their card; an empty one if they've never saved it.
pub async fn get(db: &PgPool, user: Uuid) -> sqlx::Result<MatchProfile> {
    let card = sqlx::query_as!(
        Card,
        "SELECT member, school, major, grad_year, goals, brings, brings_other, seeks, seeks_other,
                hours, stage, ambition, utc_offset, open_to_partner
         FROM user_match_profiles WHERE user_id = $1",
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(card.map(MatchProfile::from).unwrap_or_default())
}

/// Replaces their card. `card` must be normalized and validated.
pub async fn save(db: &PgPool, user: Uuid, card: &MatchProfile) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_match_profiles
             (user_id, member, school, major, grad_year, goals, brings, seeks, hours, stage, ambition,
              utc_offset, open_to_partner, brings_other, seeks_other)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
         ON CONFLICT (user_id) DO UPDATE SET
             member = EXCLUDED.member, school = EXCLUDED.school, major = EXCLUDED.major,
             grad_year = EXCLUDED.grad_year, goals = EXCLUDED.goals, brings = EXCLUDED.brings,
             seeks = EXCLUDED.seeks, hours = EXCLUDED.hours, stage = EXCLUDED.stage,
             ambition = EXCLUDED.ambition, utc_offset = EXCLUDED.utc_offset,
             open_to_partner = EXCLUDED.open_to_partner, brings_other = EXCLUDED.brings_other,
             seeks_other = EXCLUDED.seeks_other",
        user,
        card.member.map(|m| m.slug()),
        card.school,
        card.major,
        card.grad_year,
        &to_slugs(&card.goals),
        &to_slugs(&card.brings),
        &to_slugs(&card.seeks),
        card.hours.map(|h| h.slug()),
        card.stage.map(|s| s.slug()),
        card.ambition.map(|a| a.slug()),
        card.utc_offset,
        card.open_to_partner,
        card.brings_other,
        card.seeks_other,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Their filters (Settings → Matching); none if they've never set any.
pub async fn filters(db: &PgPool, user: Uuid) -> sqlx::Result<MatchFilters> {
    let row = sqlx::query!(
        "SELECT verified_only, same_school_only, max_gap_hours, min_hours
         FROM user_match_profiles WHERE user_id = $1",
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row
        .map(|row| MatchFilters {
            verified_only: row.verified_only,
            same_school_only: row.same_school_only,
            max_gap_hours: row.max_gap_hours,
            min_hours: row.min_hours.as_deref().and_then(Hours::from_slug),
        })
        .unwrap_or_default())
}

/// Replaces their filters and the Open to partner switch (Settings →
/// Matching) in one go, leaving the rest of the card as it is (an empty one
/// if there's none yet). `filters` must be validated.
pub async fn save_filters(db: &PgPool, user: Uuid, filters: &MatchFilters, open_to_partner: bool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_match_profiles
             (user_id, verified_only, same_school_only, max_gap_hours, min_hours, open_to_partner)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (user_id) DO UPDATE SET
             verified_only = EXCLUDED.verified_only, same_school_only = EXCLUDED.same_school_only,
             max_gap_hours = EXCLUDED.max_gap_hours, min_hours = EXCLUDED.min_hours,
             open_to_partner = EXCLUDED.open_to_partner",
        user,
        filters.verified_only,
        filters.same_school_only,
        filters.max_gap_hours,
        filters.min_hours.map(|h| h.slug()),
        open_to_partner,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// A student with a confirmed .edu email: the Verified student badge.
pub async fn verified_student(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT (u.email_verified AND m.member = 'student'
                   AND lower(split_part(u.email, '@', 2)) LIKE '%.edu') AS "verified!"
           FROM users u JOIN user_match_profiles m ON m.user_id = u.id
           WHERE u.id = $1"#,
        user,
    )
    .fetch_optional(db)
    .await
    .map(|verified| verified.unwrap_or(false))
}

/// What their strength goes by besides the card: interests or a bio, and
/// links.
pub async fn extras(db: &PgPool, user: Uuid) -> sqlx::Result<Extras> {
    let row = sqlx::query!(
        r#"SELECT (u.bio IS NOT NULL OR COALESCE(cardinality(i.kinds) > 0 OR cardinality(i.tags) > 0, false)) AS "has_interests!",
                  cardinality(u.social_links) > 0 AS "has_links!"
           FROM users u LEFT JOIN user_interests i ON i.user_id = u.id
           WHERE u.id = $1"#,
        user,
    )
    .fetch_one(db)
    .await?;
    Ok(Extras { has_interests: row.has_interests, has_links: row.has_links })
}

/// Their strength, from their card and the rest of their profile.
pub async fn strength(db: &PgPool, user: Uuid) -> sqlx::Result<(MatchProfile, Strength)> {
    let card = get(db, user).await?;
    let strength = Strength::of(&card, extras(db, user).await?);
    Ok((card, strength))
}

/// How many people in the match pool are looking for a role `card`
/// brings, listed or typed in, for the gate's "3 people are looking for
/// what you bring". The pool's own rules (blocks, match-ready, open to
/// partners) and the ranking's (`Fit::needs_mine`), so it agrees with what
/// they'll see once they're in.
pub async fn seeking_you(db: &PgPool, viewer: Uuid, card: &MatchProfile) -> sqlx::Result<i64> {
    if card.brings_count() == 0 {
        return Ok(0);
    }
    let candidates = pool(db, "", viewer, None, POOL).await?;
    let filters = MatchFilters::default();
    Ok(candidates.iter().filter(|c| Fit::of(card, &c.card, &filters).needs_mine()).count() as i64)
}

/// The roles people open to partners are looking for most, with how many
/// are, for the signed-out Matches view. Listed roles only.
pub async fn most_sought(db: &PgPool, limit: i64) -> sqlx::Result<Vec<(Skill, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT s.skill AS "skill!", count(*) AS "n!"
           FROM user_match_profiles m
           JOIN users u ON u.id = m.user_id
           CROSS JOIN LATERAL unnest(m.seeks) AS s(skill)
           WHERE m.open_to_partner AND u.username IS NOT NULL AND u.suspended_at IS NULL
           GROUP BY s.skill
           ORDER BY count(*) DESC, s.skill
           LIMIT $1"#,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| from_slugs::<Skill>(&[row.skill]).pop().map(|skill| (skill, row.n)))
        .collect())
}

/// `viewer`'s Matches view, ranked by their filters; `None` while they're
/// not match-ready. For the view itself and for "Tell me when one joins".
pub async fn matches_for(db: &PgPool, model: &str, viewer: Uuid) -> sqlx::Result<Option<Matches>> {
    let (card, strength) = strength(db, viewer).await?;
    if !strength.is_match_ready() {
        return Ok(None);
    }
    let filters = filters(db, viewer).await?;
    let me = super::embeddings::user_vector(db, model, viewer).await?;
    let candidates = pool(db, model, viewer, me.as_ref(), POOL).await?;
    let mut matches = ranking::rank(&card, &filters, candidates);
    matches.alert_set = super::match_mail::alert_waiting(db, viewer).await?;
    Ok(Some(matches))
}

/// The people `viewer` could be matched with, nearest to `rank_by` first:
/// open to partners and match-ready, leaving out the viewer, people either
/// side has blocked, suspended accounts and anyone without a username.
pub async fn pool(
    db: &PgPool,
    model: &str,
    viewer: Uuid,
    rank_by: Option<&HalfVector>,
    limit: i64,
) -> sqlx::Result<Vec<Candidate>> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, u.bio, cardinality(u.social_links) > 0 AS "has_links!",
                  COALESCE(i.kinds, '{}') AS "kinds!: Vec<PostKind>", COALESCE(i.tags, '{}') AS "tags!",
                  (SELECT count(*) FROM posts p WHERE p.author_id = u.id AND p.status = 'open') AS "open_posts!",
                  f.requested_by AS "requested_by?", f.accepted_at,
                  m.member, m.school, m.major, m.grad_year, m.goals, m.brings, m.brings_other, m.seeks,
                  m.seeks_other, m.hours, m.stage, m.ambition, m.utc_offset, m.open_to_partner,
                  (u.email_verified AND m.member = 'student'
                   AND lower(split_part(u.email, '@', 2)) LIKE '%.edu') AS "verified_student!",
                  (e.embedding <=> $3) AS distance
           FROM user_match_profiles m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN user_interests i ON i.user_id = u.id
           LEFT JOIN user_embeddings e ON e.user_id = u.id AND e.model = $1
           LEFT JOIN friendships f ON f.user_low = LEAST(u.id, $2) AND f.user_high = GREATEST(u.id, $2)
           WHERE m.open_to_partner
             AND match_card_ready(m)
             AND u.username IS NOT NULL AND u.suspended_at IS NULL AND u.id <> $2
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $2 AND ub.blocked_id = u.id)
                    OR (ub.blocker_id = u.id AND ub.blocked_id = $2))
           ORDER BY distance ASC NULLS LAST, u.created_at DESC, u.id
           LIMIT $4"#,
        model,
        viewer,
        rank_by as _,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let card = MatchProfile::from(Card {
                member: row.member,
                school: row.school,
                major: row.major,
                grad_year: row.grad_year,
                goals: row.goals,
                brings: row.brings,
                brings_other: row.brings_other,
                seeks: row.seeks,
                seeks_other: row.seeks_other,
                hours: row.hours,
                stage: row.stage,
                ambition: row.ambition,
                utc_offset: row.utc_offset,
                open_to_partner: row.open_to_partner,
            });
            let extras = Extras { has_interests: true, has_links: row.has_links };
            // The SQL is a rough cut; this has the last word (say, on
            // someone after a partner who hasn't said for what).
            Strength::of(&card, extras).is_match_ready().then(|| Candidate {
                person: Person {
                    friendship: match (row.requested_by, row.accepted_at) {
                        (None, _) => Friendship::None,
                        (Some(_), Some(_)) => Friendship::Friends,
                        (Some(by), None) if by == viewer => Friendship::Requested,
                        _ => Friendship::Incoming,
                    },
                    user: PublicUser::new(row.id, row.username, row.avatar_url),
                    bio: row.bio,
                    kinds: row.kinds,
                    tags: row.tags,
                    open_posts: row.open_posts,
                },
                card,
                distance: row.distance,
                verified_student: row.verified_student,
            })
        })
        .collect())
}
