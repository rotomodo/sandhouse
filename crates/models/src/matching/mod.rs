//! Find people: the profile `/welcome` asks for when someone is here to
//! find people to build with (`MatchProfile`), and Discover's People view,
//! which lists everyone who's filled any of it in, nearest to you first.
//!
//! Two questions in people's own words ("What do you want to work on?",
//! "What are you good at?") rather than lists to pick from, so it fits any
//! kind of project. Ranking is by meaning: the answers go into each
//! person's profile vector (`embed::text::card`).
//!
//! Stored in `user_match_profiles`; `member` as a TEXT slug, read back with
//! `from_slug`, so a value dropped from the list just stops showing.

use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::Invalid;

use super::{onboarding::Intent, person::Person, slug::slug_enum};

pub mod filters;

slug_enum! {
    /// "I'm a…".
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Member {
        Student = "student" { label: "Student" },
        Founder = "founder" { label: "Founder" },
        Builder = "builder" { label: "Builder or maker" },
        Professional = "professional" { label: "Working professional" },
        Between = "between" { label: "Between things" },
    }
}

/// Someone's Find people profile, as saved. Everything starts empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchProfile {
    pub member: Option<Member>,
    pub school: String,
    pub major: String,
    pub grad_year: Option<i16>,
    /// "What do you want to work on?"
    pub works_on: String,
    /// "What are you good at?"
    pub good_at: String,
    /// Minutes east of UTC, from the browser; for the time zone filter.
    pub utc_offset: Option<i16>,
    /// Off: they stay out of Find people.
    pub open_to_partner: bool,
}

impl Default for MatchProfile {
    fn default() -> Self {
        Self {
            member: None,
            school: String::new(),
            major: String::new(),
            grad_year: None,
            works_on: String::new(),
            good_at: String::new(),
            utc_offset: None,
            open_to_partner: true,
        }
    }
}

impl MatchProfile {
    pub const MAX_TEXT: usize = 100;
    /// For each of the two answers.
    pub const MAX_ANSWER: usize = 300;

    /// Trims the text and clears school and year for anyone who isn't a
    /// student. Call before `validate`.
    pub fn normalize(&mut self) {
        self.school = self.school.trim().to_owned();
        self.major = self.major.trim().to_owned();
        self.works_on = self.works_on.trim().to_owned();
        self.good_at = self.good_at.trim().to_owned();
        if self.member != Some(Member::Student) {
            self.school.clear();
            self.grad_year = None;
        }
    }

    /// The limits the database enforces.
    pub fn validate(&self) -> Result<(), Invalid> {
        if self.school.chars().count() > Self::MAX_TEXT || self.major.chars().count() > Self::MAX_TEXT {
            return Err(Invalid(format!("school and major are at most {} characters", Self::MAX_TEXT)));
        }
        if [&self.works_on, &self.good_at].iter().any(|answer| answer.chars().count() > Self::MAX_ANSWER) {
            return Err(Invalid(format!("keep each answer to {} characters", Self::MAX_ANSWER)));
        }
        if self.grad_year.is_some_and(|year| !(1950..=2100).contains(&year)) {
            return Err("that graduation year doesn't look right".into());
        }
        if self.utc_offset.is_some_and(|offset| !(-720..=840).contains(&offset)) {
            return Err("that time zone doesn't look right".into());
        }
        for (text, what) in [(&self.school, "school"), (&self.major, "major"), (&self.works_on, "answer"), (&self.good_at, "answer")] {
            check_text(text, what)?;
        }
        Ok(())
    }

    /// Both profile screens answered: a finished profile, so nobody's
    /// nudged to finish it.
    pub fn is_ready(&self) -> bool {
        Step::ALL.iter().all(|step| step.answered_by(self))
    }

    /// Anything answered (who they are, what they want to work on, or what
    /// they're good at): listed in Find people, while `open_to_partner`,
    /// however much is left to fill in. The database's `match_card_listed`
    /// (migration 20261215000001) is the same rule; a database test keeps
    /// the two in step.
    pub fn is_listed(&self) -> bool {
        self.member.is_some() || !self.works_on.trim().is_empty() || !self.good_at.trim().is_empty()
    }

    /// The first profile screen not answered yet, where "Finish your
    /// profile" starts.
    pub fn next_step(&self) -> Option<Step> {
        Step::ALL.into_iter().find(|step| !step.answered_by(self))
    }

    /// "Student · University of Michigan '28", for their card.
    pub fn who_line(&self) -> String {
        let mut parts: Vec<String> = self.member.map(|m| m.label().to_owned()).into_iter().collect();
        if !self.school.is_empty() {
            parts.push(match self.grad_year {
                Some(year) => format!("{} '{:02}", self.school, year.rem_euclid(100)),
                None => self.school.clone(),
            });
        }
        if !self.major.is_empty() {
            parts.push(self.major.clone());
        }
        parts.join(" · ")
    }
}

/// The profile's `/welcome` screens, after "How will you use SandHouse?"
/// (and before the last, optional one: a few lines about you).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// I'm a… (and school, for students).
    Who,
    /// What you want to work on, and what you're good at.
    Work,
}

impl Step {
    pub const ALL: [Step; 2] = [Step::Who, Step::Work];

    pub fn answered_by(self, card: &MatchProfile) -> bool {
        match self {
            Step::Who => card.member.is_some(),
            Step::Work => !card.works_on.trim().is_empty() && !card.good_at.trim().is_empty(),
        }
    }

    /// What Continue says when the screen isn't answered yet.
    pub fn unanswered(self) -> &'static str {
        match self {
            Step::Who => "Choose one under I'm a… to continue.",
            Step::Work => "Answer both questions, or skip for now.",
        }
    }
}

/// Your own profile, for Settings, your Profile page and the Discover
/// banner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MyProfile {
    pub card: MatchProfile,
    /// How they said they'd use SandHouse; `None` for accounts from before
    /// the question.
    pub intent: Option<Intent>,
}

impl MyProfile {
    /// Here to find people, but with nothing on their profile yet, so not in
    /// Find people: the banner over posts says so. Nobody else is nudged.
    pub fn unlisted(&self) -> bool {
        self.intent == Some(Intent::FindPeople) && !self.card.is_listed()
    }
}

/// Someone in Find people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub person: Person,
    pub card: MatchProfile,
    /// A student with a confirmed .edu email.
    pub verified_student: bool,
}

/// Where the viewer stands in Find people.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum You {
    #[default]
    SignedOut,
    /// Nothing on their profile yet (`MatchProfile::is_listed`).
    NotListed,
    /// Something on their profile, with "Show me in Find people" off.
    Hidden,
    /// In the list. Their profile may not be finished (`MatchProfile::is_ready`).
    Listed,
}

/// The Find people view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FindPeople {
    pub people: Vec<Listed>,
    /// Ranked for you (by your profile's vector or a search), rather than
    /// the newest first.
    pub ranked: bool,
    /// Any of the viewer's filters are on (Settings → Find people).
    pub filtered: bool,
    pub you: You,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> MatchProfile {
        MatchProfile {
            member: Some(Member::Student),
            works_on: "A climate app for my portfolio".into(),
            good_at: "Design".into(),
            ..Default::default()
        }
    }

    #[test]
    fn slugs_match_serde() {
        for member in Member::ALL {
            assert_eq!(serde_json::to_string(&member).unwrap(), format!("\"{}\"", member.slug()));
        }
    }

    #[test]
    fn normalize_trims_and_drops_student_only_fields() {
        let mut card = MatchProfile {
            member: Some(Member::Founder),
            school: " MIT ".into(),
            grad_year: Some(2027),
            works_on: "  a game  ".into(),
            ..Default::default()
        };
        card.normalize();
        assert_eq!(card.school, "");
        assert_eq!(card.grad_year, None);
        assert_eq!(card.works_on, "a game");
        assert_eq!(card.validate(), Ok(()));
    }

    #[test]
    fn validate_enforces_the_limits() {
        let bad_year = MatchProfile { grad_year: Some(3000), ..Default::default() };
        assert!(bad_year.validate().is_err());
        let long = MatchProfile { good_at: "x".repeat(MatchProfile::MAX_ANSWER + 1), ..Default::default() };
        assert!(long.validate().is_err());
    }

    #[test]
    fn ready_needs_who_and_both_answers() {
        assert!(ready().is_ready());
        assert_eq!(ready().next_step(), None);
        let no_good_at = MatchProfile { good_at: " ".into(), ..ready() };
        assert!(!no_good_at.is_ready());
        assert_eq!(no_good_at.next_step(), Some(Step::Work));
        assert_eq!(MatchProfile::default().next_step(), Some(Step::Who));
    }

    #[test]
    fn who_line_reads_naturally() {
        let card = MatchProfile { school: "UMich".into(), grad_year: Some(2028), major: "Design".into(), ..ready() };
        assert_eq!(card.who_line(), "Student · UMich '28 · Design");
        let founder = MatchProfile { member: Some(Member::Founder), ..Default::default() };
        assert_eq!(founder.who_line(), "Founder");
    }

    #[test]
    fn listed_needs_any_one_answer() {
        assert!(!MatchProfile::default().is_listed());
        assert!(!MatchProfile { works_on: "  ".into(), ..Default::default() }.is_listed());
        assert!(MatchProfile { member: Some(Member::Founder), ..Default::default() }.is_listed());
        assert!(MatchProfile { works_on: "A game".into(), ..Default::default() }.is_listed());
        assert!(MatchProfile { good_at: "Design".into(), ..Default::default() }.is_listed());
        assert!(ready().is_listed());
    }

    #[test]
    fn only_people_here_to_find_people_with_nothing_listed_are_nudged() {
        let mine = |intent| MyProfile { card: MatchProfile::default(), intent };
        assert!(mine(Some(Intent::FindPeople)).unlisted());
        assert!(!mine(Some(Intent::Personal)).unlisted());
        assert!(!mine(None).unlisted());
        let partial = MatchProfile { works_on: "A game".into(), ..Default::default() };
        assert!(!MyProfile { card: partial, intent: Some(Intent::FindPeople) }.unlisted());
        assert!(!MyProfile { card: ready(), intent: Some(Intent::FindPeople) }.unlisted());
    }
}
