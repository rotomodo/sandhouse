//! Onboarding: the `/welcome` page a new account lands on. It asks how
//! they'll use SandHouse (`Intent`); only people here to find others to
//! build with go on to the Find people profile (`matching`). The answer and
//! "been through it" are kept in `user_interests`: a row means they have.

use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::{Invalid, not_too_long, trim_in_place};

use super::{
    matching::MatchProfile,
    slug::slug_enum,
    user::{ProfileInput, User},
};

slug_enum! {
    /// "How will you use SandHouse?", the first question.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Intent {
        Personal = "personal" {
            label: "For my own work",
            description: "Notes, studying and personal projects.",
        },
        Group = "group" {
            label: "With a group I already have",
            description: "A class, club or team.",
        },
        FindPeople = "find_people" {
            label: "To find people to build with",
            description: "For a portfolio project, a startup, or anything else.",
        },
        Looking = "looking" {
            label: "Just looking around",
            description: "See what people are making.",
        },
    }
}

/// What `/welcome` needs to know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingStatus {
    pub user: User,
    /// They've been through it already (or signed up before it existed).
    pub done: bool,
    pub intent: Option<Intent>,
    /// What they've answered so far, to fill the screens in again and to
    /// start at the first one left (`MatchProfile::next_step`).
    pub card: MatchProfile,
}

/// The first screen: a username (when they have none) and how they'll use
/// SandHouse. Saving it marks onboarding done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartInput {
    /// Empty leaves the username as it is.
    pub username: String,
    pub intent: Intent,
}

impl StartInput {
    fn normalize(&mut self) {
        trim_in_place(&mut self.username);
    }

    /// `normalize`, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        self.normalize();
        self.validate()?;
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self.username() {
            Some(username) => User::validate_username(username),
            None => Ok(()),
        }
    }

    /// The username to set, if they typed one.
    pub fn username(&self) -> Option<&str> {
        Some(self.username.as_str()).filter(|name| !name.is_empty())
    }
}

/// The profile's last screen: a few lines about them, for their bio.
pub fn validate_bio(bio: &str) -> Result<(), Invalid> {
    not_too_long(bio, ProfileInput::MAX_BIO, "your bio")?;
    check_text(bio, "bio")
}

/// A bio as typed, trimmed, if `validate_bio` takes it.
pub fn clean_bio(bio: &str) -> Result<&str, Invalid> {
    let bio = bio.trim();
    validate_bio(bio)?;
    Ok(bio)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intents_match_serde() {
        for intent in Intent::ALL {
            assert_eq!(serde_json::to_string(&intent).unwrap(), format!("\"{}\"", intent.slug()));
        }
    }

    #[test]
    fn start_trims_and_checks_the_username() {
        let mut input = StartInput { username: "  maya ".into(), intent: Intent::Personal };
        input.normalize();
        assert_eq!(input.username(), Some("maya"));
        assert_eq!(input.validate(), Ok(()));

        let keep = StartInput { username: String::new(), intent: Intent::Looking };
        assert_eq!(keep.username(), None);
        assert_eq!(keep.validate(), Ok(()));

        let bad = StartInput { username: "no spaces".into(), intent: Intent::Group };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn bios_have_a_limit() {
        assert!(validate_bio("I make noise.").is_ok());
        assert!(validate_bio(&"x".repeat(ProfileInput::MAX_BIO + 1)).is_err());
    }
}
