//! `db::meetings`: scheduling, repeats (and the clocks changing), answers
//! per occurrence, "starting soon" reminders, cancelling and pruning.

use ant::{
    models::{
        channel::ChannelKind,
        inbox::NoticeKind,
        meeting::{Answer, LOOKAHEAD_DAYS, MeetingInput, Repeat},
    },
    server::db::{boards, channels, inbox, meetings},
};
use chrono::{DateTime, Duration, DurationRound, Utc};
use sqlx::{PgPool, types::Uuid};

use crate::user;

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text).unwrap().into()
}

/// A whole minute from now, give or take, so times compare exactly after
/// a round trip through Postgres.
fn in_minutes(minutes: i64) -> DateTime<Utc> {
    Utc::now().duration_trunc(Duration::minutes(1)).unwrap() + Duration::minutes(minutes)
}

fn input(title: &str, starts_at: DateTime<Utc>, repeat: Repeat) -> MeetingInput {
    MeetingInput {
        title: title.into(),
        notes: String::new(),
        starts_at,
        duration_minutes: 60,
        // Not somewhere the clocks change, so a week on is 7 × 24 hours.
        time_zone: "UTC".into(),
        repeat,
        repeat_until: None,
        channel_id: None,
    }
}

/// A board of maya's with jonah and ines on it too.
async fn board(pool: &PgPool) -> (Uuid, Uuid, Uuid, Uuid) {
    let maya = user(pool, "maya").await;
    let jonah = user(pool, "jonah").await;
    let ines = user(pool, "ines").await;
    let board = boards::create(pool, maya.id, "Co-op puzzle game").await.unwrap();
    for member in [jonah.id, ines.id] {
        boards::request(pool, board, member).await.unwrap();
        assert!(boards::accept(pool, board, maya.id, member).await.unwrap());
    }
    (board, maya.id, jonah.id, ines.id)
}

async fn voice_channel(pool: &PgPool, board: Uuid) -> Uuid {
    let list = channels::list(pool, board).await.unwrap();
    list.into_iter().find(|channel| channel.kind == ChannelKind::Voice).expect("every board has one").id
}

#[sqlx::test]
async fn scheduling_tells_the_board_and_lists_whats_coming(pool: PgPool) {
    let (board, maya, jonah, _) = board(&pool).await;
    let lounge = voice_channel(&pool, board).await;
    let general = channels::list(&pool, board).await.unwrap().into_iter().find(|c| c.kind == ChannelKind::Text).unwrap().id;
    let other = boards::create(&pool, jonah, "Zine").await.unwrap();
    let elsewhere = voice_channel(&pool, other).await;

    let mut sync = input("Weekly sync", in_minutes(60), Repeat::Weekly);
    // Only a voice channel, and only the board's own.
    sync.channel_id = Some(general);
    assert_eq!(meetings::create(&pool, board, maya, &sync).await.unwrap(), None);
    sync.channel_id = Some(elsewhere);
    assert_eq!(meetings::create(&pool, board, maya, &sync).await.unwrap(), None);
    sync.channel_id = Some(lounge);
    let weekly = meetings::create(&pool, board, maya, &sync).await.unwrap().unwrap();
    let launch = input("Launch party", in_minutes(90 * 24 * 60), Repeat::None);
    let party = meetings::create(&pool, board, jonah, &launch).await.unwrap().unwrap();

    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert_eq!(list.meetings.len(), 2);
    let weeklies = list.occurrences.iter().filter(|o| o.meeting_id == weekly).count() as i32;
    assert!((LOOKAHEAD_DAYS / 7..=LOOKAHEAD_DAYS / 7 + 1).contains(&weeklies), "a series as far as the lookahead: {weeklies}");
    assert_eq!(list.occurrences[0].occurs_at, sync.starts_at, "soonest first");
    let last = list.occurrences.last().unwrap();
    assert_eq!((last.meeting_id, last.occurs_at), (party, launch.starts_at), "a one-off however far off");
    assert_eq!(list.meeting(weekly).unwrap().channel_id, Some(lounge));
    assert_eq!(list.meeting(party).unwrap().created_by.as_ref().unwrap().id, jonah);
    assert_eq!(meetings::upcoming(&pool, board, 3).await.unwrap().occurrences.len(), 3, "at most the limit");
    assert!(meetings::upcoming(&pool, other, 100).await.unwrap().occurrences.is_empty(), "another board's own");

    // Everyone else on the board hears of each, with when.
    let told = inbox::notices(&pool, jonah, 10).await.unwrap();
    let told: Vec<_> = told.iter().filter(|n| n.kind == NoticeKind::Meeting).collect();
    assert_eq!(told.len(), 1, "not of their own");
    let about = told[0].meeting.as_ref().unwrap();
    assert_eq!((about.title.as_str(), about.occurs_at, about.channel_id), ("Weekly sync", sync.starts_at, Some(lounge)));
    assert_eq!(told[0].actor.as_ref().unwrap().id, maya);
    assert_eq!(inbox::notices(&pool, maya, 10).await.unwrap().iter().filter(|n| n.kind == NoticeKind::Meeting).count(), 1);

    // On now still lists; over doesn't.
    let started = input("Already on", in_minutes(-30), Repeat::None);
    let on = meetings::create(&pool, board, maya, &started).await.unwrap().unwrap();
    let ended = input("All done", in_minutes(-61), Repeat::None);
    let done = meetings::create(&pool, board, maya, &ended).await.unwrap().unwrap();
    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert_eq!(list.occurrences[0].meeting_id, on);
    assert!(list.meeting(done).is_none());

    // Removing the channel keeps the meeting.
    assert!(channels::delete(&pool, board, lounge).await.unwrap());
    assert_eq!(meetings::find(&pool, board, weekly).await.unwrap().unwrap().channel_id, None);
    assert!(meetings::find(&pool, other, weekly).await.unwrap().is_none());
}

#[sqlx::test]
async fn repeats_keep_their_local_time_across_a_clock_change(pool: PgPool) {
    let (board, maya, jonah, _) = board(&pool).await;
    // Wednesdays at 18:00 in London: GMT, then BST from 31 March 2030.
    let mut sync = input("Weekly sync", at("2030-03-20T18:00:00Z"), Repeat::Weekly);
    sync.time_zone = "Europe/London".into();
    sync.repeat_until = Some(at("2030-04-10T18:00:00Z"));
    let weekly = meetings::create(&pool, board, maya, &sync).await.unwrap().unwrap();

    let times: Vec<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT s FROM board_meetings m,
         meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until, '2030-01-01', '2031-01-01') s
         WHERE m.id = $1",
    )
    .bind(weekly)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        times,
        [at("2030-03-20T18:00:00Z"), at("2030-03-27T18:00:00Z"), at("2030-04-03T17:00:00Z"), at("2030-04-10T17:00:00Z")],
        "an hour earlier in UTC once the clocks go forward, and none past the end",
    );

    // Only real times can be answered or skipped.
    assert!(meetings::answer(&pool, board, weekly, at("2030-04-03T17:00:00Z"), jonah, Some(Answer::Going)).await.unwrap());
    assert!(!meetings::answer(&pool, board, weekly, at("2030-04-03T18:00:00Z"), jonah, Some(Answer::Going)).await.unwrap());
    assert!(!meetings::answer(&pool, board, weekly, at("2030-04-17T17:00:00Z"), jonah, Some(Answer::Going)).await.unwrap());
    assert!(!meetings::skip(&pool, board, weekly, at("2030-03-21T18:00:00Z")).await.unwrap());

    // Every two weeks.
    let mut fortnightly = input("Retro", at("2030-03-20T18:00:00Z"), Repeat::Biweekly);
    fortnightly.time_zone = "Europe/London".into();
    let retro = meetings::create(&pool, board, maya, &fortnightly).await.unwrap().unwrap();
    assert!(meetings::answer(&pool, board, retro, at("2030-04-03T17:00:00Z"), jonah, Some(Answer::Maybe)).await.unwrap());
    assert!(!meetings::answer(&pool, board, retro, at("2030-03-27T18:00:00Z"), jonah, Some(Answer::Maybe)).await.unwrap());
}

#[sqlx::test]
async fn answers_are_per_occurrence_and_go_with_the_times_they_were_for(pool: PgPool) {
    let (board, maya, jonah, ines) = board(&pool).await;
    let sync = input("Weekly sync", in_minutes(60), Repeat::Weekly);
    let weekly = meetings::create(&pool, board, maya, &sync).await.unwrap().unwrap();
    let (first, second, third) = (sync.starts_at, sync.starts_at + Duration::days(7), sync.starts_at + Duration::days(14));

    assert!(meetings::answer(&pool, board, weekly, first, jonah, Some(Answer::Going)).await.unwrap());
    assert!(meetings::answer(&pool, board, weekly, first, ines, Some(Answer::NotGoing)).await.unwrap());
    assert!(meetings::answer(&pool, board, weekly, second, jonah, Some(Answer::Maybe)).await.unwrap());
    // Changing your mind replaces the answer.
    assert!(meetings::answer(&pool, board, weekly, second, jonah, Some(Answer::NotGoing)).await.unwrap());
    // Not on another board.
    let other = boards::create(&pool, jonah, "Zine").await.unwrap();
    assert!(!meetings::answer(&pool, other, weekly, first, jonah, Some(Answer::Going)).await.unwrap());

    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    let (one, two) = (&list.occurrences[0], &list.occurrences[1]);
    assert_eq!((one.answer_of(jonah), one.answer_of(ines), one.answer_of(maya)), (Some(Answer::Going), Some(Answer::NotGoing), None));
    assert_eq!(two.answer_of(jonah), Some(Answer::NotGoing));
    assert_eq!(two.rsvps.len(), 1);

    // Taken back; and someone who leaves takes theirs along.
    assert!(meetings::answer(&pool, board, weekly, first, ines, None).await.unwrap());
    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert_eq!(list.occurrences[0].answer_of(ines), None);
    assert!(meetings::answer(&pool, board, weekly, first, ines, Some(Answer::Maybe)).await.unwrap());
    assert!(boards::remove(&pool, board, ines).await.unwrap());
    assert_eq!(meetings::upcoming(&pool, board, 100).await.unwrap().occurrences[0].answer_of(ines), None);

    // Skipped: gone from the list, and not to be answered.
    assert!(meetings::skip(&pool, board, weekly, second).await.unwrap());
    assert!(meetings::skip(&pool, board, weekly, second).await.unwrap(), "skipping twice is fine");
    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert_eq!(list.occurrences[1].occurs_at, third);
    assert!(!meetings::answer(&pool, board, weekly, second, jonah, Some(Answer::Going)).await.unwrap());

    // A new title keeps the answers; a new time drops those for times it
    // no longer meets.
    let mut renamed = sync.clone();
    renamed.title = "Sync".into();
    meetings::update(&pool, board, weekly, &renamed).await.unwrap().unwrap();
    assert_eq!(meetings::upcoming(&pool, board, 100).await.unwrap().occurrences[0].answer_of(jonah), Some(Answer::Going));
    let mut moved = renamed.clone();
    moved.starts_at = sync.starts_at + Duration::hours(1);
    meetings::update(&pool, board, weekly, &moved).await.unwrap().unwrap();
    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert!(list.occurrences.iter().all(|o| o.rsvps.is_empty()));
    assert_eq!(list.occurrences[1].occurs_at, second + Duration::hours(1), "the skip was for the old time");

    // Stopped after the second: nothing past it, and answers past it go.
    let new_second = second + Duration::hours(1);
    assert!(meetings::answer(&pool, board, weekly, new_second + Duration::days(7), jonah, Some(Answer::Going)).await.unwrap());
    assert!(meetings::stop_after(&pool, board, weekly, new_second).await.unwrap());
    let list = meetings::upcoming(&pool, board, 100).await.unwrap();
    assert_eq!(list.occurrences.iter().map(|o| o.occurs_at).collect::<Vec<_>>(), [moved.starts_at, new_second]);
    assert!(!meetings::stop_after(&pool, board, weekly, new_second + Duration::minutes(5)).await.unwrap(), "not one of its times");

    // A one-off isn't skipped or stopped, only cancelled.
    let once = meetings::create(&pool, board, maya, &input("Once", in_minutes(120), Repeat::None)).await.unwrap().unwrap();
    assert!(!meetings::skip(&pool, board, once, in_minutes(120)).await.unwrap());
    assert!(!meetings::stop_after(&pool, board, once, in_minutes(120)).await.unwrap());
}

#[sqlx::test]
async fn reminders_go_once_and_not_to_those_who_cant_go(pool: PgPool) {
    let (board, maya, jonah, ines) = board(&pool).await;
    let soon = input("Playtest", in_minutes(10), Repeat::None);
    let playtest = meetings::create(&pool, board, maya, &soon).await.unwrap().unwrap();
    let later = input("Later", in_minutes(40), Repeat::None);
    meetings::create(&pool, board, maya, &later).await.unwrap().unwrap();
    let mut skipped = input("Skipped", in_minutes(5), Repeat::Weekly);
    skipped.title = "Skipped".into();
    let series = meetings::create(&pool, board, maya, &skipped).await.unwrap().unwrap();
    assert!(meetings::skip(&pool, board, series, skipped.starts_at).await.unwrap());
    assert!(meetings::answer(&pool, board, playtest, soon.starts_at, ines, Some(Answer::NotGoing)).await.unwrap());

    assert_eq!(meetings::send_reminders(&pool).await.unwrap(), 1, "only the playtest starts within the window");
    assert_eq!(meetings::send_reminders(&pool).await.unwrap(), 0, "and only once");

    let soon_for = |user| {
        let pool = pool.clone();
        async move {
            inbox::notices(&pool, user, 20).await.unwrap().into_iter().filter(|n| n.kind == NoticeKind::MeetingSoon).collect::<Vec<_>>()
        }
    };
    let maya_told = soon_for(maya).await;
    assert_eq!(maya_told.len(), 1, "whoever scheduled it too");
    assert_eq!(maya_told[0].meeting.as_ref().unwrap().occurs_at, soon.starts_at);
    assert!(maya_told[0].actor.is_none());
    assert_eq!(soon_for(jonah).await.len(), 1);
    assert!(soon_for(ines).await.is_empty(), "she said she can't go");

    // Pruning keeps reminders until they're well past.
    meetings::prune(&pool).await.unwrap();
    assert_eq!(meetings::send_reminders(&pool).await.unwrap(), 0);
}

#[sqlx::test]
async fn cancelling_takes_its_answers_and_notices_and_old_meetings_are_cleared(pool: PgPool) {
    let (board, maya, jonah, _) = board(&pool).await;
    let sync = input("Weekly sync", in_minutes(60), Repeat::Weekly);
    let weekly = meetings::create(&pool, board, maya, &sync).await.unwrap().unwrap();
    assert!(meetings::answer(&pool, board, weekly, sync.starts_at, jonah, Some(Answer::Going)).await.unwrap());
    assert_eq!(inbox::notices(&pool, jonah, 10).await.unwrap().iter().filter(|n| n.kind == NoticeKind::Meeting).count(), 1);

    let other = boards::create(&pool, jonah, "Zine").await.unwrap();
    assert!(!meetings::cancel(&pool, other, weekly).await.unwrap(), "not from another board");
    assert!(meetings::cancel(&pool, board, weekly).await.unwrap());
    assert!(meetings::upcoming(&pool, board, 100).await.unwrap().occurrences.is_empty());
    assert!(inbox::notices(&pool, jonah, 10).await.unwrap().iter().all(|n| n.kind != NoticeKind::Meeting));
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM meeting_rsvps").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);

    // A month after they're over, meetings go; a series that never ends
    // stays.
    let old = meetings::create(&pool, board, maya, &input("Kickoff", in_minutes(-40 * 24 * 60), Repeat::None)).await.unwrap().unwrap();
    let recent = meetings::create(&pool, board, maya, &input("Demo", in_minutes(-2 * 24 * 60), Repeat::None)).await.unwrap().unwrap();
    let mut ended = input("Old series", in_minutes(-90 * 24 * 60), Repeat::Weekly);
    ended.repeat_until = Some(in_minutes(-60 * 24 * 60));
    let finished = meetings::create(&pool, board, maya, &ended).await.unwrap().unwrap();
    let forever = meetings::create(&pool, board, maya, &input("Standup", in_minutes(-90 * 24 * 60), Repeat::Weekly)).await.unwrap().unwrap();
    assert_eq!(meetings::prune(&pool).await.unwrap(), 2);
    for (meeting, kept) in [(old, false), (recent, true), (finished, false), (forever, true)] {
        assert_eq!(meetings::find(&pool, board, meeting).await.unwrap().is_some(), kept);
    }
}

#[sqlx::test]
async fn time_zones_are_checked_against_postgres(pool: PgPool) {
    assert!(meetings::is_time_zone(&pool, "Europe/London").await.unwrap());
    assert!(meetings::is_time_zone(&pool, "America/Los_Angeles").await.unwrap());
    assert!(!meetings::is_time_zone(&pool, "Mars/Olympus_Mons").await.unwrap());
}
