# Find people

How onboarding's first question, the Find people profile and Discover's
**Find people** view fit together, and what to touch to change them.

## The pieces

| What | Where |
|---|---|
| "How will you use SandHouse?" (`Intent`), the first screen's input | `crates/models/src/onboarding.rs` |
| The profile (`MatchProfile`), its screens (`Step`), ready, the list's types | `crates/models/src/matching/mod.rs` |
| Filters (verified only, my school only, time zone) | `crates/models/src/matching/filters.rs` |
| Tables | `user_match_profiles`; the intent is `user_interests.intent` (migration `20261124000002`) |
| Queries: the profile, filters, the badge, the list (`find_people`) | `crates/backend/src/db/match_profiles.rs` |
| Queries: the intent, the first screen, the bio | `crates/backend/src/db/interests.rs` |
| Server functions | `crates/api/src/onboarding.rs`, `crates/api/src/matching.rs`, `crates/api/src/people.rs` (the list) |
| The welcome screens | `crates/ui/src/pages/welcome/` |
| The Find people view and its cards | `crates/ui/src/pages/feed/people.rs` |
| The "not in Find people yet" banner over posts | `crates/ui/src/pages/feed/banner.rs` |
| The Profile section's panel | `crates/ui/src/pages/account/profile.rs` (`MatchCardPanel`) |
| Settings → Find people (`/account/matching`) | `crates/ui/src/pages/account/matching.rs` |
| "Ask to team up" (a first message written from your profile) | `crates/ui/src/pages/messages/new.rs` (`partner_request`, `?about=partner`) |

The code still says "match" in places (`MatchProfile`, `user_match_profiles`,
`/account/matching`): what people see says Find people and profile.

## Onboarding

The first `/welcome` screen asks for a username (when there's none) and
how they'll use SandHouse. Saving it marks onboarding done, whatever the
answer:

- **For my own work** and **With a group I already have** go to New board.
- **Just looking around** goes to Discover.
- **To find people to build with** goes on to the profile: who you are,
  then "What do you want to work on?" and "What are you good at?" in their
  own words, then an optional bio.

Only people who said they're here to find people are nudged to finish
(`MyProfile::unfinished`): the banner over posts and the Profile panel.
Anyone can still set up a profile from Find people.

## Who's listed

Someone is in Find people when their profile is ready (`MatchProfile::is_ready`:
who they are, and both answers) and **Show me in Find people** is on
(`open_to_partner`). The database has the same rule as `match_card_ready`;
`tests/db/match_profiles.rs` (`the_database_and_rust_agree_on_ready`) fails
if they drift, so change both together, the SQL one in a new migration.

The list (`db::match_profiles::find_people`) leaves out the viewer, blocks
either way, suspended accounts and people without a username, then the
viewer's filters, then the kind and search. It's ranked nearest to the
viewer's profile vector (or the search's), the newest first when there's
nothing to rank by. Signed-out visitors see it too.

## Ranking by meaning

There are no role lists to match on. Both answers and the major go into the
person's profile vector (`embed::text::card`), next to their bio,
interests and open posts, so ranking is by what people wrote. The same
vector ranks a post's "people for this post". Changing that text changes
people's vectors; see the note at the top of `embed/text.rs`. Saving a
profile queues them for embedding (a trigger on `user_match_profiles`).

## Filters

`MatchFilters`, set under Settings → Find people. Each one leaves people
out of the list: **only verified students**, **only my school** (needs the
viewer's school), and **time zones** (within N hours of the viewer; people
whose time zone isn't known yet stay in). The time zone comes from the
browser on `/welcome`, never asked.

**Verified student** means a confirmed email whose domain ends in `.edu`
and a profile that says Student. The check is SQL, in
`db::match_profiles::verified_student` and the list query.

## Email

Find people sends no email: no alerts, reminders or nudges to finish a
profile.

## Not built yet

- Verification other than .edu: GitHub, a shipped product, or a reviewed
  portfolio.
- Picking the school from a list, or from the .edu domain, rather than
  typing it.
- Partner requests as their own thing (accept or decline). For now "Ask to
  team up" is a first message like any other, so it lands in Requests for
  people who aren't friends.
- Paging past the first `PEOPLE_PAGE` people.
