# Matching

How the match card, profile strength and Discover's **Your matches** view
fit together, and what to touch to change them.

## The pieces

| What | Where |
|---|---|
| The card's values (roles, goals, hours, stage, ambition), related roles | `src/models/matching/mod.rs` |
| Profile strength: Incomplete → Basic → Match-ready → All-star, the next screen | `src/models/matching/strength.rs` |
| How two cards fit, and the "why you matched" lines | `src/models/matching/fit.rs` |
| Ranking: exact matches, then the looser sections | `src/models/matching/ranking.rs` (tests in `ranking_tests.rs`) |
| Table | `user_match_profiles` (`migrations/20261103000001_match_profiles.sql`) |
| Queries: the card, strength, the pool, "N people are looking for…" | `src/server/db/match_profiles.rs` |
| Server functions | `src/api/matching.rs`, plus `skip_onboarding` in `src/api/onboarding.rs` |
| The five screens | `src/ui/pages/welcome/` |
| The Matches view, the gate and the Discover banner | `src/ui/pages/feed/matches.rs` |
| The Profile section's card and "Open to partner" | `src/ui/pages/account/profile.rs` (`MatchCardPanel`) |
| Filters (verified only, my school only, time zone, minimum hours) | `src/models/matching/filters.rs`, Settings → Matching (`src/ui/pages/account/matching.rs`) |
| The reminder and "Tell me when one joins" emails | `src/server/match_mail.rs` (the job), `src/server/db/match_mail.rs` (`match_reminders`, `match_alerts`) |
| "Ask to partner" (a first message written from your card) | `src/ui/pages/messages/new.rs` (`partner_request`, `?about=partner`) |
| "Other" roles (typed in), "Did you mean…?" and how two write-ins match | `src/models/matching/write_in.rs`, the screen in `src/ui/pages/welcome/other_role.rs` |
| "Post that you're looking for…" | `src/ui/pages/new_post.rs` (`?looking=Marketing,Sales`) |

## How a match is made

1. **The pool** (`db::match_profiles::pool`): open to partners and
   match-ready, minus the viewer, blocks either way, suspended accounts and
   people without a username. Nearest to the viewer's profile vector first
   (the same embeddings as Discover). Up to `POOL` people, ranked in memory,
   which is fine while the site is small. Move the filters into SQL once
   that stops being true.
2. **Exact** (`Fit::mutual` and `Fit::in_range`): they bring a role I'm
   looking for, I bring one they're looking for, and hours (within one
   step, or at least my minimum), stage and time zone (within 4 hours, or
   my own range) line up. Someone not looking
   for a role (here to meet people in their field) is matched on what they
   bring themselves, one way.
   A role typed in under **Other** (`brings_other`, `seeks_other`)
   counts the same way when it shares a word with the other person's
   ("video editing" and "video editor", `write_in::overlaps`), but scores
   half a listed role, so it ranks below them.
3. **Fewer than `FEW` exact matches** adds labelled sections, in this
   order, each person in only one: further out (fits both ways, hours,
   stage or time zone don't), close roles (`Skill::related`), one way
   (bring what I need, don't need me), same subject at other schools, and
   similar (the rest, nearest first). Empty sections are left out, so the
   page is only blank when nobody is in the pool at all.

## Other

Both role questions end with an **Other** chip. It opens a box that must
be filled in before the screen can continue (an empty one is a
"Type the role…" error, not a silent drop), takes one of the 3 slots, and
holds up to 40 characters. Typing something that's really a listed role
("UI/UX", "SEO", "iOS") offers **Use Design** and the like
(`write_in::suggest`), which swaps it for the listed role so it matches
exactly. What someone brings, write-in included, also goes into the
profile's embedding, so people with related roles show under "Into
similar things" even without a shared word.

To promote a common write-in to a listed role: add it to `Skill`, move
the people over in a migration (`brings = brings || 'video'`, clear
`brings_other`), and drop its words from `write_in::MEANS` if they're
there.

```sql
SELECT lower(brings_other), count(*) FROM user_match_profiles
WHERE brings_other <> '' GROUP BY 1 ORDER BY 2 DESC LIMIT 20;
```

## Filters

Two kinds (`MatchFilters`). **Only verified students** and **only my
school** leave people out of every section. **Time zones** and **time
they can give** only decide what's exact, so people outside them still
show under "a little further out", with the reason ("Can give 5–10 hours
a week"). That keeps a filter from emptying the page.

**Verified student** means a confirmed email whose domain ends in `.edu`
and a card that says Student. The check is SQL, in
`db::match_profiles::verified_student` and the pool query.

## The emails

`server::match_mail` runs every 10 minutes, and only when email is set up
(`SMTP_HOST`). Each email goes once: a row is claimed before it's sent, so
two servers can't both send it.

- **Reminder:** confirmed, signed up 2 to 7 days ago, short of the first
  four screens, never reminded (`match_reminders`).
- **Tell me when one joins:** the button on Your matches when there are no
  exact matches (`match_alerts`). The first time the person has an exact
  match, one email, then the alert is done. Asking again starts over.

## Changing it

- **A new role, goal or other value:** one line in its `slug_enum!` and
  the matching `CHECK` in a new migration (they're `TEXT`, not Postgres
  enums, so no `ALTER TYPE`). For a role, give it `related()` roles too.
  A value dropped from an enum is skipped when read (`from_slugs`), not an
  error.
- **What counts as match-ready:** `strength::answered`. The pool's SQL
  makes a rough cut of the same thing, and `Strength::of` has the last
  word, so keep the two close.
- **Part of the card goes into the profile's embedding**
  (`embed::text::card`): what they bring and study, not what they seek.
  The same vector ranks Discover People and a post's "people for this
  post", which look for who someone *is*; "Looking for: Marketing" would
  make a person look like a marketer. Changing that text changes people's
  vectors; see the note at the top of `embed/text.rs`.

## Not built yet

- Verification other than .edu: GitHub, a shipped product, or a reviewed
  portfolio.
- Picking the school from a list, or from the .edu domain, rather than
  typing it.
- Partner requests as their own thing (accept or decline). For now "Ask to
  partner" is a first message like any other, so it lands in Requests for
  people who aren't friends.
- Moving the ranking into SQL, once the pool outgrows `POOL`.
