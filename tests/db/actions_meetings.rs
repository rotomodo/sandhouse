//! `backend::actions` for meetings (see actions.rs for the shared setup), from both
//! ways in: the app's (`Actor::app`) and MCP's (`Actor::mcp`).

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards},
};
use chrono::{DateTime, Duration, DurationRound, Utc};
use models::{
    board::{Role, RoleRef},
    channel::ChannelKind,
    inbox::NoticeKind,
    meeting::{Answer, BoardMeetings, MeetingInput, Repeat},
    user::User,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{bearer, board_with, forbidden, signed_in, state},
    user,
};

/// A whole minute from now, give or take, so times compare exactly after a
/// round trip through Postgres.
fn in_minutes(minutes: i64) -> DateTime<Utc> {
    Utc::now().duration_trunc(Duration::minutes(1)).unwrap() + Duration::minutes(minutes)
}

fn input(title: &str, starts_at: DateTime<Utc>, repeat: Repeat) -> MeetingInput {
    MeetingInput {
        title: title.into(),
        notes: String::new(),
        starts_at,
        duration_minutes: 60,
        time_zone: "UTC".into(),
        repeat,
        repeat_until: None,
        channel_id: None,
    }
}

fn bad_request<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(message)) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

fn not_found<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::NotFound(message)) => message.into_owned(),
        other => panic!("expected NotFound, got {other:?}"),
    }
}

async fn make_viewer(pool: &PgPool, board: Uuid, who: Uuid) {
    assert!(boards::set_role(pool, board, who, RoleRef::Builtin(Role::Viewer)).await.unwrap());
}

/// Who answered the first time coming up, and how, by user id.
fn answers(upcoming: BoardMeetings) -> Vec<(Uuid, Answer)> {
    let mut answers: Vec<_> = upcoming.occurrences[0].rsvps.iter().map(|rsvp| (rsvp.user.id, rsvp.answer)).collect();
    answers.sort_by_key(|(id, _)| *id);
    answers
}

#[sqlx::test]
async fn scheduling_takes_a_role_that_may_both_ways(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    make_viewer(&pool, board, vic.id).await;
    let soon = in_minutes(60);

    let app = Actor::app(&state, &signed_in(priya.clone()));
    let id = actions::meetings::create(&app, board, input("  Sync ", soon, Repeat::None)).await.unwrap();
    let meeting = db::meetings::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(meeting.title, "Sync", "trimmed");
    let theirs = db::inbox::notices(&pool, maya.id, 10).await.unwrap();
    assert!(theirs.iter().any(|notice| notice.kind == NoticeKind::Meeting), "the board hears of it");

    let viewer = Actor::app(&state, &signed_in(vic.clone()));
    forbidden(actions::meetings::create(&viewer, board, input("Sync", soon, Repeat::None)).await);

    // Through MCP: refused until the board turns it on, then as in the app.
    let token = bearer(priya.id, true);
    forbidden(actions::meetings::create(&Actor::mcp(&state, &token), board, input("Sync", soon, Repeat::None)).await);
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    actions::meetings::create(&Actor::mcp(&state, &token), board, input("Sync", soon, Repeat::None)).await.unwrap();
    let unverified = bearer(priya.id, false);
    let result =
        actions::meetings::create(&Actor::mcp(&state, &unverified), board, input("Sync", soon, Repeat::None)).await;
    assert!(forbidden(result).contains("verify"));
}

#[sqlx::test]
async fn a_meeting_is_checked_before_its_scheduled(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let other = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya));

    let mut mars = input("Sync", in_minutes(60), Repeat::None);
    mars.time_zone = "Mars/Olympus_Mons".into();
    assert!(bad_request(actions::meetings::create(&app, board, mars).await).contains("time zone"));
    let past = input("Sync", in_minutes(-120), Repeat::None);
    assert!(bad_request(actions::meetings::create(&app, board, past).await).contains("passed"));
    let elsewhere = db::channels::list(&pool, other).await.unwrap();
    let mut wrong_channel = input("Sync", in_minutes(60), Repeat::None);
    wrong_channel.channel_id = elsewhere.into_iter().find(|c| c.kind == ChannelKind::Voice).map(|c| c.id);
    assert!(bad_request(actions::meetings::create(&app, board, wrong_channel).await).contains("voice channels"));
    assert!(db::meetings::upcoming(&pool, board, 10).await.unwrap().meetings.is_empty());
}

#[sqlx::test]
async fn a_series_is_changed_skipped_and_stopped(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    make_viewer(&pool, board, vic.id).await;
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let first = in_minutes(60);
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = actions::meetings::create(&app, board, input("Standup", first, Repeat::Weekly)).await.unwrap();

    let token = bearer(priya.id, true);
    let mcp = Actor::mcp(&state, &token);
    let mut changed = db::meetings::find(&pool, board, id).await.unwrap().unwrap().input();
    changed.title = "Weekly standup".into();
    actions::meetings::update(&mcp, board, id, changed).await.unwrap();
    assert_eq!(db::meetings::find(&pool, board, id).await.unwrap().unwrap().title, "Weekly standup");

    let week = Duration::weeks(1);
    actions::meetings::skip(&mcp, board, id, first + week).await.unwrap();
    // Not one of its times.
    assert!(
        not_found(actions::meetings::skip(&mcp, board, id, first + Duration::hours(1)).await).contains("list_meetings")
    );
    actions::meetings::stop(&app, board, id, first + week * 2).await.unwrap();

    let upcoming = db::meetings::upcoming(&pool, board, 10).await.unwrap();
    let times: Vec<_> = upcoming.occurrences.iter().map(|occurrence| occurrence.occurs_at).collect();
    assert_eq!(times, vec![first, first + week * 2], "the second skipped, nothing after the third");

    // A viewer may do none of it.
    let viewer = Actor::app(&state, &signed_in(vic));
    forbidden(actions::meetings::skip(&viewer, board, id, first).await);
    forbidden(actions::meetings::stop(&viewer, board, id, first).await);
    forbidden(actions::meetings::update(&viewer, board, id, input("Mine now", first, Repeat::None)).await);
    not_found(actions::meetings::update(&app, board, Uuid::new_v4(), input("x", first, Repeat::None)).await);
}

#[sqlx::test]
async fn whoever_scheduled_it_or_an_editor_cancels_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[priya.id, jonah.id]).await;
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let schedule = async |who: &User| {
        let actor = Actor::app(&state, &signed_in(who.clone()));
        actions::meetings::create(&actor, board, input("Sync", in_minutes(60), Repeat::None)).await.unwrap()
    };

    let priyas = schedule(&priya).await;
    // Another collaborator can't; she can, through MCP too.
    let jonah_app = Actor::app(&state, &signed_in(jonah.clone()));
    assert!(forbidden(actions::meetings::cancel(&jonah_app, board, priyas).await).contains("whoever scheduled it"));
    let token = bearer(priya.id, true);
    actions::meetings::cancel(&Actor::mcp(&state, &token), board, priyas).await.unwrap();
    assert!(db::meetings::find(&pool, board, priyas).await.unwrap().is_none());

    // The owner may delete things, so cancels anyone's.
    let jonahs = schedule(&jonah).await;
    actions::meetings::cancel(&Actor::app(&state, &signed_in(maya)), board, jonahs).await.unwrap();
    not_found(actions::meetings::cancel(&jonah_app, board, jonahs).await);
}

#[sqlx::test]
async fn any_member_answers_and_through_mcp_it_takes_write_access(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[priya.id, vic.id]).await;
    make_viewer(&pool, board, vic.id).await;
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let at = in_minutes(60);
    let app = Actor::app(&state, &signed_in(maya));
    let id = actions::meetings::create(&app, board, input("Sync", at, Repeat::None)).await.unwrap();

    // A viewer answers in the app, but has no MCP access by default.
    let vic_app = Actor::app(&state, &signed_in(vic.clone()));
    actions::meetings::answer(&vic_app, board, id, at, Some(Answer::Maybe)).await.unwrap();
    let vics = bearer(vic.id, true);
    forbidden(actions::meetings::answer(&Actor::mcp(&state, &vics), board, id, at, Some(Answer::Going)).await);

    let priyas = bearer(priya.id, true);
    let mcp = Actor::mcp(&state, &priyas);
    actions::meetings::answer(&mcp, board, id, at, Some(Answer::Going)).await.unwrap();
    // Not a time it happens.
    let later = at + Duration::days(1);
    assert!(
        not_found(actions::meetings::answer(&mcp, board, id, later, Some(Answer::Going)).await)
            .contains("list_meetings")
    );

    let mut expected = vec![(vic.id, Answer::Maybe), (priya.id, Answer::Going)];
    expected.sort_by_key(|(id, _)| *id);
    assert_eq!(answers(db::meetings::upcoming(&pool, board, 10).await.unwrap()), expected);

    actions::meetings::answer(&mcp, board, id, at, None).await.unwrap();
    assert_eq!(answers(db::meetings::upcoming(&pool, board, 10).await.unwrap()), vec![(vic.id, Answer::Maybe)]);
}
