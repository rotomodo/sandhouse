//! Find people profiles (`user_match_profiles`, `models::matching`):
//! saving them, and the Find people list.

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::{
    friend::Friendship,
    matching::{Listed, MatchProfile, Member, MyProfile, filters::MatchFilters},
    person::Person,
    post::PostKind,
    user::PublicUser,
};

/// Their profile; an empty one if they've never saved it.
pub async fn get(db: &PgPool, user: Uuid) -> sqlx::Result<MatchProfile> {
    let row = sqlx::query!(
        "SELECT member, school, major, grad_year, works_on, good_at, utc_offset, open_to_partner
         FROM user_match_profiles WHERE user_id = $1",
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row
        .map(|row| MatchProfile {
            member: row.member.as_deref().and_then(Member::from_slug),
            school: row.school,
            major: row.major,
            grad_year: row.grad_year,
            works_on: row.works_on,
            good_at: row.good_at,
            utc_offset: row.utc_offset,
            open_to_partner: row.open_to_partner,
        })
        .unwrap_or_default())
}

/// Their profile and how they said they'd use SandHouse.
pub async fn mine(db: &PgPool, user: Uuid) -> sqlx::Result<MyProfile> {
    let card = get(db, user).await?;
    let intent = super::interests::intent(db, user).await?;
    Ok(MyProfile { card, intent })
}

/// Replaces their profile, leaving their filters as they are. `card` must
/// be normalized and validated.
pub async fn save(db: &PgPool, user: Uuid, card: &MatchProfile) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_match_profiles
             (user_id, member, school, major, grad_year, works_on, good_at, utc_offset, open_to_partner)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (user_id) DO UPDATE SET
             member = EXCLUDED.member, school = EXCLUDED.school, major = EXCLUDED.major,
             grad_year = EXCLUDED.grad_year, works_on = EXCLUDED.works_on, good_at = EXCLUDED.good_at,
             utc_offset = EXCLUDED.utc_offset, open_to_partner = EXCLUDED.open_to_partner",
        user,
        card.member.map(|m| m.slug()),
        card.school,
        card.major,
        card.grad_year,
        card.works_on,
        card.good_at,
        card.utc_offset,
        card.open_to_partner,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Their filters (Settings → Find people); none if they've never set any.
pub async fn filters(db: &PgPool, user: Uuid) -> sqlx::Result<MatchFilters> {
    let row = sqlx::query!(
        "SELECT verified_only, same_school_only, max_gap_hours FROM user_match_profiles WHERE user_id = $1",
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row
        .map(|row| MatchFilters {
            verified_only: row.verified_only,
            same_school_only: row.same_school_only,
            max_gap_hours: row.max_gap_hours,
        })
        .unwrap_or_default())
}

/// Replaces their filters and the "Show me in Find people" switch in one
/// go, leaving the rest of the profile as it is (an empty one if there's
/// none yet). `filters` must be validated.
pub async fn save_filters(db: &PgPool, user: Uuid, filters: &MatchFilters, open_to_partner: bool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_match_profiles (user_id, verified_only, same_school_only, max_gap_hours, open_to_partner)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id) DO UPDATE SET
             verified_only = EXCLUDED.verified_only, same_school_only = EXCLUDED.same_school_only,
             max_gap_hours = EXCLUDED.max_gap_hours, open_to_partner = EXCLUDED.open_to_partner",
        user,
        filters.verified_only,
        filters.same_school_only,
        filters.max_gap_hours,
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

/// What narrows Find people.
#[derive(Clone, Debug, Default)]
pub struct FindFilter<'a> {
    /// Into this kind: picked it at sign-up, or have an open post of it.
    pub kind: Option<PostKind>,
    /// Searched for: a name, a word in their answers or bio, one of their
    /// tags, or (with `text_vector`) near what it means.
    pub text: Option<&'a str>,
    pub text_vector: Option<&'a HalfVector>,
    /// The viewer's own filters, and what they need of the viewer.
    pub mine: MatchFilters,
    pub my_school: &'a str,
    pub my_offset: Option<i16>,
}

/// How near a person's vector has to be to the searched text's to count as
/// a match without the words in it. Measured on the seed people: people
/// about what was searched for sat 0.55-0.74 from the query ("public
/// transport" to jonah, the transport planner, the farthest), unrelated
/// ones 0.741 and up, and gibberish's best hit at 0.78. Worth re-checking
/// once there are real profiles.
const TEXT_WITHIN: f64 = 0.74;

/// Find people for `viewer` (`None` signed out): everyone listed (anything
/// on their profile, "Show me in Find people" on), nearest to `rank_by`
/// first when it's given (the viewer's profile vector, or the search's),
/// the newest otherwise. Leaves out the viewer, people either side has
/// blocked, suspended accounts and anyone without a username, then
/// whatever `filter` says.
pub async fn find_people(
    db: &PgPool,
    model: &str,
    viewer: Option<Uuid>,
    rank_by: Option<&HalfVector>,
    filter: &FindFilter<'_>,
    limit: i64,
) -> sqlx::Result<Vec<Listed>> {
    let text = filter.text.unwrap_or("").trim();
    // A substring, with LIKE's own wildcards taken literally.
    let like = format!("%{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let max_gap = filter.mine.max_gap_hours.map(|hours| hours * 60);
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, u.bio,
                  COALESCE(i.kinds, '{}') AS "kinds!: Vec<PostKind>", COALESCE(i.tags, '{}') AS "tags!",
                  (SELECT count(*) FROM posts p WHERE p.author_id = u.id AND p.status = 'open') AS "open_posts!",
                  f.requested_by AS "requested_by?", f.accepted_at,
                  m.member, m.school, m.major, m.grad_year, m.works_on, m.good_at, m.utc_offset, m.open_to_partner,
                  (u.email_verified AND m.member = 'student'
                   AND lower(split_part(u.email, '@', 2)) LIKE '%.edu') AS "verified_student!"
           FROM user_match_profiles m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN user_interests i ON i.user_id = u.id
           LEFT JOIN user_embeddings e ON e.user_id = u.id AND e.model = $1
           LEFT JOIN friendships f ON f.user_low = LEAST(u.id, $2) AND f.user_high = GREATEST(u.id, $2)
           WHERE m.open_to_partner
             AND match_card_listed(m)
             AND u.username IS NOT NULL AND u.suspended_at IS NULL
             AND ($2::uuid IS NULL OR u.id <> $2)
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $2 AND ub.blocked_id = u.id)
                    OR (ub.blocker_id = u.id AND ub.blocked_id = $2))
             AND ($4::post_kind IS NULL
                  OR $4 = ANY(i.kinds)
                  OR EXISTS (SELECT 1 FROM posts p WHERE p.author_id = u.id AND p.status = 'open' AND p.kind = $4))
             AND ($5 = ''
                  OR u.username ILIKE $6 OR u.bio ILIKE $6 OR m.works_on ILIKE $6 OR m.good_at ILIKE $6
                  OR lower($5) = ANY(SELECT lower(tag) FROM unnest(i.tags) AS tag)
                  OR ($7::halfvec IS NOT NULL AND e.embedding <=> $7 < $8))
             AND (NOT $9 OR (u.email_verified AND m.member = 'student'
                             AND lower(split_part(u.email, '@', 2)) LIKE '%.edu'))
             AND ($10 = '' OR lower(m.school) = lower($10))
             AND ($11::smallint IS NULL OR $12::smallint IS NULL OR m.utc_offset IS NULL
                  OR abs(m.utc_offset - $12) <= $11)
           ORDER BY (e.embedding <=> $3) ASC NULLS LAST, u.created_at DESC, u.id
           LIMIT $13"#,
        model,
        viewer,
        rank_by as _,
        filter.kind as Option<PostKind>,
        text,
        like,
        filter.text_vector as _,
        TEXT_WITHIN,
        filter.mine.verified_only,
        if filter.mine.same_school_only { filter.my_school } else { "" },
        max_gap,
        filter.my_offset,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Listed {
            person: Person {
                friendship: match (viewer, row.requested_by, row.accepted_at) {
                    (None, _, _) | (_, None, _) => Friendship::None,
                    (_, Some(_), Some(_)) => Friendship::Friends,
                    (Some(me), Some(by), None) if by == me => Friendship::Requested,
                    _ => Friendship::Incoming,
                },
                user: PublicUser::new(row.id, row.username, row.avatar_url),
                bio: row.bio,
                kinds: row.kinds,
                tags: row.tags,
                open_posts: row.open_posts,
            },
            card: MatchProfile {
                member: row.member.as_deref().and_then(Member::from_slug),
                school: row.school,
                major: row.major,
                grad_year: row.grad_year,
                works_on: row.works_on,
                good_at: row.good_at,
                utc_offset: row.utc_offset,
                open_to_partner: row.open_to_partner,
            },
            verified_student: row.verified_student,
        })
        .collect())
}

/// Whether they're listed: anything on their profile, with "Show me in
/// Find people" on. The database's half of `MatchProfile::is_listed`,
/// which a test keeps in step.
pub async fn listed(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM user_match_profiles m
                          WHERE m.user_id = $1 AND m.open_to_partner AND match_card_listed(m)) AS "listed!""#,
        user,
    )
    .fetch_one(db)
    .await
}
