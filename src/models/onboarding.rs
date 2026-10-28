//! Onboarding: the `/welcome` page a new account lands on, asking what
//! they're after so Discover can put it first. What they pick is saved as
//! their interests (the `user_interests` table).

use serde::{Deserialize, Serialize};

use super::{
    matching::{MatchProfile, strength::Strength},
    post::{PostInput, PostKind, normalize_tags},
    user::{ProfileInput, User},
};

/// What `/welcome` needs to know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingStatus {
    pub user: User,
    /// They've been through it already (or signed up before it existed).
    pub done: bool,
    /// What they've answered so far, to fill the screens in again and to
    /// start at the first one left (`strength.next`).
    pub card: MatchProfile,
    pub strength: Strength,
    pub kinds: Vec<PostKind>,
    pub tags: Vec<String>,
}

/// What the welcome form sends. Everything is optional: skipping sends it
/// empty, which still counts as done.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingInput {
    /// Empty leaves the username as it is.
    pub username: String,
    /// The kinds of post they'd like to see.
    pub kinds: Vec<PostKind>,
    /// Topics and skills they're into, like a post's "Looking for".
    pub tags: Vec<String>,
    /// Empty leaves the bio as it is.
    pub bio: String,
}

impl OnboardingInput {
    /// Same as a post's tags, which these sit next to in the profile text.
    pub const MAX_TAGS: usize = PostInput::MAX_TAGS;
    pub const MAX_TAG: usize = PostInput::MAX_TAG;

    /// Trims everything and drops repeated kinds and blank or repeated tags.
    /// Call before `validate`.
    pub fn normalize(&mut self) {
        self.username = self.username.trim().to_owned();
        self.bio = self.bio.trim().to_owned();
        let mut kinds = Vec::new();
        for &kind in &self.kinds {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        self.kinds = kinds;
        self.tags = normalize_tags(&self.tags);
    }

    /// The same limits the database enforces, plus the username rules and
    /// only offered kinds.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(username) = self.username() {
            User::validate_username(username)?;
        }
        if let Some(kind) = self.kinds.iter().find(|kind| !kind.is_offered()) {
            return Err(format!("{} posts are turned off for now", kind.label().to_lowercase()));
        }
        if self.tags.len() > Self::MAX_TAGS {
            return Err(format!("at most {} interests", Self::MAX_TAGS));
        }
        if self.tags.iter().any(|tag| tag.chars().count() > Self::MAX_TAG) {
            return Err(format!("interests are at most {} characters", Self::MAX_TAG));
        }
        if self.bio.chars().count() > ProfileInput::MAX_BIO {
            return Err(format!("your bio is too long (at most {} characters)", ProfileInput::MAX_BIO));
        }
        Ok(())
    }

    /// The username to set, if they typed one.
    pub fn username(&self) -> Option<&str> {
        Some(self.username.as_str()).filter(|name| !name.is_empty())
    }

    /// The bio to set, if they wrote one.
    pub fn bio(&self) -> Option<&str> {
        Some(self.bio.as_str()).filter(|bio| !bio.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> OnboardingInput {
        OnboardingInput {
            username: "  maya ".into(),
            kinds: vec![PostKind::Game, PostKind::App, PostKind::Game],
            tags: vec![" Rust ".into(), "rust".into(), " ".into(), "Synths".into()],
            bio: " I make noise. ".into(),
        }
    }

    #[test]
    fn normalize_trims_and_drops_repeats() {
        let mut input = input();
        input.normalize();
        assert_eq!(input.username(), Some("maya"));
        assert_eq!(input.kinds, [PostKind::Game, PostKind::App]);
        assert_eq!(input.tags, ["Rust", "Synths"]);
        assert_eq!(input.bio(), Some("I make noise."));
        assert_eq!(input.validate(), Ok(()));
    }

    #[test]
    fn skipping_is_valid() {
        let mut input = OnboardingInput::default();
        input.normalize();
        assert_eq!(input.validate(), Ok(()));
        assert_eq!(input.username(), None);
        assert_eq!(input.bio(), None);
    }

    #[test]
    fn validate_enforces_the_limits() {
        let bad_name = OnboardingInput { username: "no spaces".into(), ..Default::default() };
        assert!(bad_name.validate().is_err());

        let turned_off = OnboardingInput { kinds: vec![PostKind::Contract], ..Default::default() };
        assert!(turned_off.validate().is_err());

        let too_many = OnboardingInput {
            tags: (0..=OnboardingInput::MAX_TAGS).map(|i| format!("tag {i}")).collect(),
            ..Default::default()
        };
        assert!(too_many.validate().is_err());

        let too_long = OnboardingInput { tags: vec!["x".repeat(OnboardingInput::MAX_TAG + 1)], ..Default::default() };
        assert!(too_long.validate().is_err());

        let long_bio = OnboardingInput { bio: "x".repeat(ProfileInput::MAX_BIO + 1), ..Default::default() };
        assert!(long_bio.validate().is_err());
    }
}
