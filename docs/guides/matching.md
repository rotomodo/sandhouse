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

## How a match is made

1. **The pool** (`db::match_profiles::pool`): open to partners and
   match-ready, minus the viewer, blocks either way, suspended accounts and
   people without a username. Nearest to the viewer's profile vector first
   (the same embeddings as Discover). Up to `POOL` people, ranked in memory,
   which is fine while the site is small. Move the filters into SQL once
   that stops being true.
2. **Exact** (`Fit::mutual` and `Fit::in_range`): they bring a role I'm
   looking for, I bring one they're looking for, and hours (within one
   step), stage and time zone (within 4 hours) line up. Someone not looking
   for a role (here to meet people in their field) is matched on what they
   bring themselves, one way.
3. **Fewer than `FEW` exact matches** adds labelled sections, in this
   order, each person in only one: further out (fits both ways, hours,
   stage or time zone don't), close roles (`Skill::related`), one way
   (bring what I need, don't need me), same subject at other schools, and
   similar (the rest, nearest first). Empty sections are left out, so the
   page is only blank when nobody is in the pool at all.

## Changing it

- **A new role, goal or other value:** one line in its `slug_enum!` and
  the matching `CHECK` in a new migration (they're `TEXT`, not Postgres
  enums, so no `ALTER TYPE`). For a role, give it `related()` roles too.
  A value dropped from an enum is skipped when read (`from_slugs`), not an
  error.
- **What counts as match-ready:** `strength::answered`. The pool's SQL
  makes a rough cut of the same thing, and `Strength::of` has the last
  word, so keep the two close.
- **The card goes into the profile's embedding** (`embed::text::card`).
  Changing that text changes people's vectors; see the note at the top of
  `embed/text.rs`.

## Not built yet

From the plan (`retomodo-network-review/SANDHOUSE-ONBOARDING-MATCHING.md`
in the company folder): match filters in settings (verified only, my school
only, time zone, minimum hours), the reminder email two days after an
incomplete signup, "Tell me when one joins" saved searches, prefilling a
post from "Post that you're looking for…", .edu verification, and partner
requests.
