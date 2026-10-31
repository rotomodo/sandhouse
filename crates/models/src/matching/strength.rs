//! How far along someone is with their match card, like LinkedIn's
//! profile strength: what the "Finish match signup" card, the Discover
//! banner and the Matches gate go by. Worked out from what's saved, never
//! stored, so it can't drift.

use serde::{Deserialize, Serialize};

use super::{Goal, MatchProfile};

/// The `/welcome` screens, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// I'm a… (and school, for students).
    Who,
    /// I'm here to…
    Goals,
    /// I bring / I'm looking for.
    Roles,
    /// Hours, stage and ambition.
    TimeAndStage,
    /// Interests and a bio (`user_interests`, `users.bio`).
    Interests,
}

impl Step {
    pub const ALL: [Step; 5] = [Step::Who, Step::Goals, Step::Roles, Step::TimeAndStage, Step::Interests];

    pub fn number(self) -> usize {
        Step::ALL.iter().position(|step| *step == self).unwrap_or(0) + 1
    }

    /// Whether `card` answers this screen. Interests aren't on the card
    /// (`Extras`), so that one is never answered here.
    pub fn answered_by(self, card: &MatchProfile) -> bool {
        match self {
            Step::Who => card.member.is_some(),
            Step::Goals => !card.goals.is_empty(),
            // Someone only here to meet people or look around needn't say
            // what they're looking for.
            Step::Roles => card.brings_count() > 0 && (card.seeks_count() > 0 || !wants_partners(card)),
            Step::TimeAndStage => card.hours.is_some() && card.stage.is_some() && card.ambition.is_some(),
            Step::Interests => false,
        }
    }

    /// What Continue says when the screen isn't answered yet.
    pub fn unanswered(self) -> &'static str {
        match self {
            Step::Who => "Choose one under I'm a… to continue.",
            Step::Goals => "Pick at least one, or skip for now.",
            Step::Roles => "Pick what you bring and what you're looking for, or skip for now.",
            Step::TimeAndStage => "Pick your hours, stage and what you want it to become, or skip for now.",
            Step::Interests => "",
        }
    }

    /// What finishing it does for them, for the card's next-step line.
    pub fn nudge(self) -> &'static str {
        match self {
            Step::Who => "Say who you are, so people know who they're talking to.",
            Step::Goals => "Say what you're here to do, so we know who to show you.",
            Step::Roles => "Add what you bring and what you're looking for, so the right people find you.",
            Step::TimeAndStage => "Add your hours and stage, so matches fit your schedule.",
            Step::Interests => "Add your interests, so people into the same things find you.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level {
    /// Skipped everything.
    Incomplete,
    /// Some of the first four screens.
    Basic,
    /// The first four screens: in the match pool, and can see matches.
    MatchReady,
    /// All five, and a link to their work.
    AllStar,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Incomplete => "Incomplete",
            Level::Basic => "Basic",
            Level::MatchReady => "Match-ready",
            Level::AllStar => "All-star",
        }
    }
}

/// Where someone's profile stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strength {
    pub level: Level,
    /// The screens they've answered.
    pub done: Vec<Step>,
    /// The first one they haven't, where "Finish match signup" starts.
    pub next: Option<Step>,
}

/// What strength goes by besides the match card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extras {
    /// Any interests, or a bio.
    pub has_interests: bool,
    /// Any links on their profile.
    pub has_links: bool,
}

impl Strength {
    pub fn of(card: &MatchProfile, extras: Extras) -> Self {
        let done: Vec<Step> = Step::ALL.into_iter().filter(|step| answered(*step, card, extras)).collect();
        let next = Step::ALL.into_iter().find(|step| !done.contains(step));
        let first_four = card.is_match_ready();
        let level = if first_four && next.is_none() && extras.has_links {
            Level::AllStar
        } else if first_four {
            Level::MatchReady
        } else if done.iter().any(|step| *step != Step::Interests) {
            Level::Basic
        } else {
            Level::Incomplete
        };
        Strength { level, done, next }
    }

    pub fn is_match_ready(&self) -> bool {
        self.level >= Level::MatchReady
    }

    /// For the progress bar: "3 of 5".
    pub fn answered(&self) -> usize {
        self.done.len()
    }
}

fn answered(step: Step, card: &MatchProfile, extras: Extras) -> bool {
    match step {
        Step::Interests => extras.has_interests,
        _ => step.answered_by(card),
    }
}

/// Here to team up on something, rather than to meet people or look.
pub fn wants_partners(card: &MatchProfile) -> bool {
    card.goals.iter().any(|goal| matches!(goal, Goal::FindCofounder | Goal::JoinProject | Goal::FindPeople))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::{Ambition, Hours, Member, Skill, Stage};

    fn ready() -> MatchProfile {
        MatchProfile {
            member: Some(Member::Student),
            goals: vec![Goal::FindCofounder],
            brings: vec![Skill::Design],
            seeks: vec![Skill::Marketing],
            hours: Some(Hours::From5To10),
            stage: Some(Stage::Idea),
            ambition: Some(Ambition::Venture),
            ..Default::default()
        }
    }

    #[test]
    fn skipping_everything_is_incomplete() {
        let strength = Strength::of(&MatchProfile::default(), Extras::default());
        assert_eq!(strength.level, Level::Incomplete);
        assert_eq!(strength.next, Some(Step::Who));
        assert!(!strength.is_match_ready());
    }

    #[test]
    fn the_first_four_screens_make_it_match_ready() {
        let partial = MatchProfile { hours: None, ..ready() };
        let strength = Strength::of(&partial, Extras::default());
        assert_eq!(strength.level, Level::Basic);
        assert_eq!(strength.next, Some(Step::TimeAndStage));

        let strength = Strength::of(&ready(), Extras::default());
        assert_eq!(strength.level, Level::MatchReady);
        assert_eq!(strength.next, Some(Step::Interests));
        assert_eq!(strength.answered(), 4);
    }

    #[test]
    fn all_star_needs_interests_and_a_link() {
        let interests = Extras { has_interests: true, has_links: false };
        assert_eq!(Strength::of(&ready(), interests).level, Level::MatchReady);
        let both = Extras { has_interests: true, has_links: true };
        let strength = Strength::of(&ready(), both);
        assert_eq!(strength.level, Level::AllStar);
        assert_eq!(strength.next, None);
    }

    #[test]
    fn people_just_meeting_others_needn_t_say_what_they_seek() {
        let card = MatchProfile { goals: vec![Goal::MeetPeople], seeks: vec![], ..ready() };
        assert!(Strength::of(&card, Extras::default()).done.contains(&Step::Roles));
        let card = MatchProfile { seeks: vec![], ..ready() };
        assert!(!Strength::of(&card, Extras::default()).done.contains(&Step::Roles));
    }

    #[test]
    fn interests_alone_are_still_incomplete() {
        let strength = Strength::of(&MatchProfile::default(), Extras { has_interests: true, has_links: true });
        assert_eq!(strength.level, Level::Incomplete);
    }
}
