# Sign-up sources

Which link brought someone to SandHouse, so the marketing can be measured
by where people came from: a blog post, TikTok, a Reddit thread. There's no
analytics script and nothing is sent to another company. A link carries a
tag, the tag waits in a cookie, and making an account notes it in our own
database.

## How it fits together

| Piece | Where |
|---|---|
| Reading the tag off a link, the cookie, noting it at sign-up | `crates/backend/src/signup_source.rs` |
| The table (`signup_sources`) | `migrations/20261228000001_signup_sources.sql` |
| The queries | `crates/backend/src/db/signup_sources.rs` |
| Tests | `signup_source.rs` (tags), `tests/db/signup_sources.rs` (new accounts only) |
| What the privacy policy says | `crates/ui/src/pages/privacy.md`, "How you use SandHouse" and the cookies line |

1. Someone opens a link to any page with `?src=<tag>`, like
   `https://sandhouse.app/?src=tiktok`. The `remember` middleware sets the
   `ant_src` cookie to the tag, for 30 days. A browser that already has one
   keeps it: the first tagged link wins.
2. When they make an account, `finish_sign_in` (every browser sign-up
   passes through it) calls `signup_source::note`, which adds a row to
   `signup_sources` and clears the cookie. Only accounts made in the last
   ten minutes get a row, so an old account signing in from a tagged link
   isn't counted as a sign-up from it. Signing in clears the cookie either way.
3. No row means no tag: they typed the address, came from a search, or
   signed up in an app.

A tag is 1 to 40 lowercase letters, digits, `-` or `_`; it's lowercased on
the way in, and anything else is ignored (`signup_source::parse`, and a
`CHECK` on the table).

## Tagging links

Put `?src=` on every link we post, one tag per channel, the same tag every
time:

| Channel | Tag |
|---|---|
| X | `x` |
| LinkedIn | `li` |
| Instagram | `ig` |
| TikTok | `tt` |
| Facebook | `fb` |
| Reddit posts and replies | `reddit` |
| Product Hunt | `ph` |
| Hacker News | `hn` |
| Blog posts (the link at the end of each) | `guide` |
| Emails | `email` |

These are the marketing plan's (`marketing/link-tags.md` in the
`sandhouse-outreach` repository).
Any page works, and other query parameters can come too:
`https://sandhouse.app/discover?kind=game&src=reddit`. A link without a tag
still works; the sign-up just shows up under `(none)`.

## The numbers

Admins see them at **Admin → Sign-up sources** (`/admin/sources`): the
first two below over the past 7, 30 or 90 days, the year or all time, and
the third. Each source links to its sign-ups in **Users**, which can be
filtered by source too, and each account's page shows its source
(docs/guides/admin.md).

To look further than the page goes, run these against the production
database. In dev, start them with
`docker exec ant_dev_db psql -U ant -d ant -c "..."`. They count the last
30 days; change the interval for a different window.

**Sign-ups by source:**

```sql
SELECT coalesce(s.source, '(none)') AS source, count(*) AS signups
FROM users u
LEFT JOIN signup_sources s ON s.user_id = u.id
WHERE NOT u.is_guest AND u.created_at > now() - interval '30 days'
GROUP BY 1
ORDER BY 2 DESC;
```

**How far each source's sign-ups got:** listed in Find people (the same
rule as Find people, `match_card_listed`), at least one friend (an accepted
request; the nearest thing to a mutual match until partner requests are
their own thing), and on a team (a board with at least one other member).

```sql
WITH people AS (
    SELECT u.id, coalesce(s.source, '(none)') AS source
    FROM users u
    LEFT JOIN signup_sources s ON s.user_id = u.id
    WHERE NOT u.is_guest AND u.created_at > now() - interval '30 days'
)
SELECT p.source,
       count(*) AS signups,
       count(*) FILTER (WHERE EXISTS (
           SELECT 1 FROM user_match_profiles m
           WHERE m.user_id = p.id AND match_card_listed(m))) AS listed,
       count(*) FILTER (WHERE EXISTS (
           SELECT 1 FROM friendships f
           WHERE p.id IN (f.user_low, f.user_high) AND f.accepted_at IS NOT NULL)) AS has_a_friend,
       count(*) FILTER (WHERE EXISTS (
           SELECT 1 FROM board_members me
           JOIN board_members other ON other.board_id = me.board_id
                AND other.user_id <> me.user_id AND other.joined_at IS NOT NULL
           WHERE me.user_id = p.id AND me.joined_at IS NOT NULL)) AS on_a_team
FROM people p
GROUP BY p.source
ORDER BY signups DESC;
```

**Teams still going after four weeks, by where the board's owner came
from:** boards at least 28 days old with two or more members, two of whom
opened it in the last week.

```sql
SELECT coalesce(s.source, '(none)') AS source, count(*) AS active_teams
FROM boards b
LEFT JOIN signup_sources s ON s.user_id = b.owner_id
WHERE b.created_at < now() - interval '28 days'
  AND (SELECT count(*) FROM board_members bm
       WHERE bm.board_id = b.id AND bm.joined_at IS NOT NULL) >= 2
  AND (SELECT count(*) FROM board_members bm
       WHERE bm.board_id = b.id AND bm.last_visited_at > now() - interval '7 days') >= 2
GROUP BY 1
ORDER BY 2 DESC;
```

## Not built yet

- Tags from the apps: an app sign-up has no row.
