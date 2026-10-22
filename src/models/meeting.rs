//! Meetings on a board: a time to get together, once or every week or two,
//! optionally in one of the board's voice channels. Members say whether
//! they're going to each occurrence. See `migrations/*_meetings.sql`.
//!
//! Occurrences are worked out by the database (`meeting_starts`), in the
//! time zone the meeting was set in, so repeats keep their wall-clock time
//! through a change of clocks.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    board::{Access, Permission},
    user::PublicUser,
};

pub const MAX_TITLE: usize = 120;
pub const MAX_NOTES: usize = 2000;
pub const MIN_DURATION: i32 = 5;
pub const MAX_DURATION: i32 = 720;
/// How far ahead, in days, the meetings page lists a series' occurrences.
pub const LOOKAHEAD_DAYS: i32 = 60;
/// How long before an occurrence starts, in minutes, its "starting soon"
/// notices go out.
pub const REMIND_MINUTES: i32 = 15;
/// How long before an occurrence starts, in minutes, Join shows.
pub const JOIN_EARLY_MINUTES: i64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "meeting_repeat", rename_all = "lowercase"))]
pub enum Repeat {
    None,
    Weekly,
    Biweekly,
}

impl Repeat {
    pub const ALL: [Repeat; 3] = [Repeat::None, Repeat::Weekly, Repeat::Biweekly];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Doesn't repeat",
            Self::Weekly => "Every week",
            Self::Biweekly => "Every two weeks",
        }
    }

    /// For a `<select>`'s values.
    pub fn slug(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Weekly => "weekly",
            Self::Biweekly => "biweekly",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|repeat| repeat.slug() == slug)
    }
}

/// Whether someone's coming to an occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "meeting_answer", rename_all = "snake_case"))]
pub enum Answer {
    Going,
    Maybe,
    NotGoing,
}

impl Answer {
    pub const ALL: [Answer; 3] = [Answer::Going, Answer::Maybe, Answer::NotGoing];

    pub fn label(self) -> &'static str {
        match self {
            Self::Going => "Going",
            Self::Maybe => "Maybe",
            Self::NotGoing => "Can't go",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    pub id: Uuid,
    pub board_id: Uuid,
    pub title: String,
    pub notes: String,
    /// The first occurrence.
    pub starts_at: DateTime<Utc>,
    pub duration_minutes: i32,
    /// IANA name, the time zone it was set in.
    pub time_zone: String,
    pub repeat: Repeat,
    /// No occurrence starts after this.
    pub repeat_until: Option<DateTime<Utc>>,
    /// A voice channel of the board's to meet in.
    pub channel_id: Option<Uuid>,
    /// `None` once they've deleted their account.
    pub created_by: Option<PublicUser>,
}

impl Meeting {
    pub fn duration(&self) -> Duration {
        Duration::minutes(self.duration_minutes.into())
    }

    /// When the occurrence starting at `occurs_at` is over.
    pub fn ends(&self, occurs_at: DateTime<Utc>) -> DateTime<Utc> {
        occurs_at + self.duration()
    }

    /// Whether the occurrence starting at `occurs_at` is on now.
    pub fn is_on(&self, occurs_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        occurs_at <= now && now < self.ends(occurs_at)
    }

    /// Whether Join shows for the occurrence: from a little before it starts
    /// until it's over, if there's a channel to join.
    pub fn joinable(&self, occurs_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        self.channel_id.is_some() && occurs_at - Duration::minutes(JOIN_EARLY_MINUTES) <= now && now < self.ends(occurs_at)
    }

    /// Whether `user`, with `access`, may cancel it: it's theirs, or their
    /// role may delete things (`Permission::Delete`).
    pub fn cancellable_by(&self, user: Uuid, access: &Access) -> bool {
        self.created_by.as_ref().is_some_and(|by| by.id == user) || access.can(Permission::Delete)
    }

    /// What scheduling it again would send, for the edit form.
    pub fn input(&self) -> MeetingInput {
        MeetingInput {
            title: self.title.clone(),
            notes: self.notes.clone(),
            starts_at: self.starts_at,
            duration_minutes: self.duration_minutes,
            time_zone: self.time_zone.clone(),
            repeat: self.repeat,
            repeat_until: self.repeat_until,
            channel_id: self.channel_id,
        }
    }
}

/// What scheduling or changing a meeting sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingInput {
    pub title: String,
    pub notes: String,
    pub starts_at: DateTime<Utc>,
    pub duration_minutes: i32,
    pub time_zone: String,
    pub repeat: Repeat,
    pub repeat_until: Option<DateTime<Utc>>,
    pub channel_id: Option<Uuid>,
}

impl MeetingInput {
    /// Trims what's typed, and drops an end date on a meeting that doesn't
    /// repeat.
    pub fn cleaned(mut self) -> Self {
        self.title = self.title.trim().to_owned();
        self.notes = self.notes.trim().to_owned();
        self.time_zone = self.time_zone.trim().to_owned();
        if self.repeat == Repeat::None {
            self.repeat_until = None;
        }
        self
    }

    /// Checks a cleaned input; errors read as lowercase phrases.
    pub fn validate(&self) -> Result<(), String> {
        if self.title.is_empty() {
            return Err("give the meeting a title".into());
        }
        if self.title.chars().count() > MAX_TITLE {
            return Err(format!("keep the title to {MAX_TITLE} characters"));
        }
        if self.notes.chars().count() > MAX_NOTES {
            return Err(format!("keep the notes to {MAX_NOTES} characters"));
        }
        if !(MIN_DURATION..=MAX_DURATION).contains(&self.duration_minutes) {
            return Err(format!("a meeting runs from {MIN_DURATION} minutes to {} hours", MAX_DURATION / 60));
        }
        let tz_ok = !self.time_zone.is_empty()
            && self.time_zone.len() <= 64
            && self.time_zone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c));
        if !tz_ok {
            return Err("that's not a time zone".into());
        }
        if self.repeat == Repeat::None && self.repeat_until.is_some() {
            return Err("only a repeating meeting has an end date".into());
        }
        if self.repeat_until.is_some_and(|until| until < self.starts_at) {
            return Err("it can't stop repeating before it starts".into());
        }
        Ok(())
    }

    /// `validate`, and for a new meeting, that it isn't over already.
    pub fn validate_new(&self, now: DateTime<Utc>) -> Result<(), String> {
        self.validate()?;
        if self.starts_at + Duration::minutes(self.duration_minutes.into()) <= now {
            return Err("that time has passed".into());
        }
        Ok(())
    }
}

/// Someone's answer to an occurrence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rsvp {
    pub user: PublicUser,
    pub answer: Answer,
}

/// One time a meeting happens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Occurrence {
    pub meeting_id: Uuid,
    pub occurs_at: DateTime<Utc>,
    /// By when they answered.
    pub rsvps: Vec<Rsvp>,
}

impl Occurrence {
    pub fn answer_of(&self, user: Uuid) -> Option<Answer> {
        self.rsvps.iter().find(|rsvp| rsvp.user.id == user).map(|rsvp| rsvp.answer)
    }

    pub fn with_answer(&self, answer: Answer) -> impl Iterator<Item = &PublicUser> {
        self.rsvps.iter().filter(move |rsvp| rsvp.answer == answer).map(|rsvp| &rsvp.user)
    }

    /// Changes `user`'s answer here, for the page to show it at once.
    pub fn answered(&mut self, user: &PublicUser, answer: Option<Answer>) {
        self.rsvps.retain(|rsvp| rsvp.user.id != user.id);
        if let Some(answer) = answer {
            self.rsvps.push(Rsvp { user: user.clone(), answer });
        }
    }
}

/// A board's meetings that are on or coming up, and their occurrences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardMeetings {
    /// The meetings `occurrences` are of.
    pub meetings: Vec<Meeting>,
    /// Soonest first: those on now, then those to come (for a series, as
    /// far as `LOOKAHEAD_DAYS` ahead).
    pub occurrences: Vec<Occurrence>,
    /// Who asked, for which answers are theirs.
    pub you: Option<PublicUser>,
}

impl BoardMeetings {
    pub fn meeting(&self, id: Uuid) -> Option<&Meeting> {
        self.meetings.iter().find(|meeting| meeting.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::board::Role;

    fn input() -> MeetingInput {
        MeetingInput {
            title: "  Weekly sync ".into(),
            notes: String::new(),
            starts_at: DateTime::parse_from_rfc3339("2026-10-20T17:00:00Z").unwrap().into(),
            duration_minutes: 60,
            time_zone: "Europe/London".into(),
            repeat: Repeat::Weekly,
            repeat_until: None,
            channel_id: None,
        }
    }

    #[test]
    fn input_is_checked() {
        let ok = input().cleaned();
        assert_eq!(ok.title, "Weekly sync");
        assert_eq!(ok.validate(), Ok(()));

        let bad = |change: fn(&mut MeetingInput)| {
            let mut input = input();
            change(&mut input);
            input.cleaned().validate()
        };
        assert!(bad(|i| i.title = "   ".into()).is_err());
        assert!(bad(|i| i.title = "x".repeat(MAX_TITLE + 1)).is_err());
        assert!(bad(|i| i.duration_minutes = 4).is_err());
        assert!(bad(|i| i.duration_minutes = 721).is_err());
        assert!(bad(|i| i.time_zone = "Mars; DROP TABLE".into()).is_err());
        assert!(bad(|i| i.repeat_until = Some(i.starts_at - Duration::days(1))).is_err());
        assert_eq!(bad(|i| i.repeat_until = Some(i.starts_at + Duration::days(30))), Ok(()));

        // An end date means nothing without repeats, so it goes.
        let mut once = input();
        once.repeat = Repeat::None;
        once.repeat_until = Some(once.starts_at + Duration::days(30));
        assert_eq!(once.cleaned().repeat_until, None);
    }

    #[test]
    fn a_new_meeting_cant_be_over_already() {
        let input = input().cleaned();
        let during = input.starts_at + Duration::minutes(30);
        assert_eq!(input.validate_new(during), Ok(()), "on now is fine");
        assert!(input.validate_new(input.starts_at + Duration::minutes(60)).is_err());
    }

    #[test]
    fn join_shows_from_just_before_until_its_over() {
        let input = input();
        let meeting = Meeting {
            id: Uuid::nil(),
            board_id: Uuid::nil(),
            title: input.title,
            notes: input.notes,
            starts_at: input.starts_at,
            duration_minutes: 60,
            time_zone: input.time_zone,
            repeat: Repeat::Weekly,
            repeat_until: None,
            channel_id: Some(Uuid::from_u128(1)),
            created_by: None,
        };
        let at = meeting.starts_at;
        assert!(!meeting.joinable(at, at - Duration::minutes(11)));
        assert!(meeting.joinable(at, at - Duration::minutes(10)));
        assert!(meeting.joinable(at, at + Duration::minutes(59)));
        assert!(!meeting.joinable(at, at + Duration::minutes(60)));
        assert!(!meeting.is_on(at, at - Duration::minutes(1)));
        assert!(meeting.is_on(at, at));

        let nowhere = Meeting { channel_id: None, ..meeting };
        assert!(!nowhere.joinable(at, at), "nothing to join");
    }

    #[test]
    fn whoever_scheduled_it_and_editors_cancel_it() {
        let (maya, jonah) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let input = input();
        let meeting = Meeting {
            id: Uuid::nil(),
            board_id: Uuid::nil(),
            title: input.title,
            notes: input.notes,
            starts_at: input.starts_at,
            duration_minutes: 60,
            time_zone: input.time_zone,
            repeat: Repeat::None,
            repeat_until: None,
            channel_id: None,
            created_by: Some(PublicUser { id: maya, username: None, avatar_url: None }),
        };
        let as_role = |role: Role| Access::builtin(role, role.default_permissions());
        assert!(meeting.cancellable_by(maya, &as_role(Role::Collaborator)));
        assert!(meeting.cancellable_by(maya, &as_role(Role::Viewer)), "still theirs after a demotion");
        assert!(!meeting.cancellable_by(jonah, &as_role(Role::Collaborator)));
        assert!(meeting.cancellable_by(jonah, &as_role(Role::Editor)));
        assert!(meeting.cancellable_by(jonah, &as_role(Role::Owner)));
        let orphaned = Meeting { created_by: None, ..meeting };
        assert!(!orphaned.cancellable_by(jonah, &as_role(Role::Collaborator)));
    }

    #[test]
    fn slugs_round_trip() {
        for repeat in Repeat::ALL {
            assert_eq!(Repeat::from_slug(repeat.slug()), Some(repeat));
        }
        assert_eq!(Repeat::from_slug("daily"), None);
    }
}
