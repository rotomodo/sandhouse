//! Matching: the match card `/welcome` asks for (`MatchProfile`), how far
//! along someone is with it (`strength`), and Discover's Matches view,
//! which pairs what people bring with what others need (`ranking`).
//!
//! Stored in `user_match_profiles` as TEXT slugs, read back with
//! `from_slug`, so a value dropped from a list below just stops showing.

use serde::{Deserialize, Serialize};

use super::slug::slug_enum;

pub mod filters;
pub mod fit;
pub mod ranking;
pub mod strength;
pub mod write_in;

slug_enum! {
    /// "I'm a…": the first question.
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

slug_enum! {
    /// "I'm here to…".
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Goal {
        FindCofounder = "find_cofounder" { label: "Find a cofounder" },
        JoinProject = "join_project" { label: "Join a project" },
        FindPeople = "find_people" { label: "Find people for my project" },
        MeetPeople = "meet_people" { label: "Meet people in my field" },
        JustLooking = "just_looking" { label: "Just looking" },
    }
}

slug_enum! {
    /// A role someone brings or is looking for.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Skill {
        Frontend = "frontend" { label: "Front-end engineering" },
        Backend = "backend" { label: "Back-end engineering" },
        Mobile = "mobile" { label: "Mobile engineering" },
        Ai = "ai" { label: "AI and ML" },
        Design = "design" { label: "Design" },
        Product = "product" { label: "Product" },
        Marketing = "marketing" { label: "Marketing" },
        Growth = "growth" { label: "Growth" },
        Sales = "sales" { label: "Sales" },
        Content = "content" { label: "Content and video" },
        Community = "community" { label: "Community" },
        Research = "research" { label: "Research" },
        Ops = "ops" { label: "Ops and finance" },
        Domain = "domain" { label: "Domain expert" },
    }
}

impl Skill {
    /// Roles that often cover for this one early on: what the Matches view
    /// offers when nobody brings the role itself. Ours, not learned; tune
    /// it as people show what they accept.
    pub fn related(self) -> &'static [Skill] {
        use Skill::*;
        match self {
            Frontend => &[Backend, Mobile, Design],
            Backend => &[Frontend, Ai, Mobile],
            Mobile => &[Frontend, Backend],
            Ai => &[Backend, Research],
            Design => &[Product, Frontend, Content],
            Product => &[Design, Growth, Frontend],
            Marketing => &[Growth, Content, Sales, Community],
            Growth => &[Marketing, Sales, Content],
            Sales => &[Marketing, Growth, Community],
            Content => &[Marketing, Community, Design],
            Community => &[Content, Marketing],
            Research => &[Ai, Domain],
            Ops => &[Sales, Product],
            Domain => &[Research, Product],
        }
    }
}

slug_enum! {
    /// Time someone can give a week. In order, so neighbours are close.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    pub enum Hours {
        #[serde(rename = "under_5")]
        Under5 = "under_5" { label: "Under 5 hours a week" },
        #[serde(rename = "5_10")]
        From5To10 = "5_10" { label: "5–10 hours a week" },
        #[serde(rename = "10_20")]
        From10To20 = "10_20" { label: "10–20 hours a week" },
        #[serde(rename = "full_time")]
        FullTime = "full_time" { label: "Full time" },
    }
}

slug_enum! {
    /// How far along the project they want is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Stage {
        Idea = "idea" { label: "Just an idea" },
        Building = "building" { label: "Building it" },
        Launched = "launched" { label: "Launched" },
        Any = "any" { label: "Any stage" },
    }
}

slug_enum! {
    /// What they want it to become.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Ambition {
        Passion = "passion" { label: "A passion project" },
        SideIncome = "side_income" { label: "Side income" },
        Venture = "venture" { label: "A venture-scale startup" },
    }
}

/// Someone's match card, as saved. Everything starts empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchProfile {
    pub member: Option<Member>,
    pub school: String,
    pub major: String,
    pub grad_year: Option<i16>,
    pub goals: Vec<Goal>,
    pub brings: Vec<Skill>,
    /// A role they bring that isn't on the list ("Other"); empty for none.
    /// Counts toward `MAX_SKILLS`.
    pub brings_other: String,
    pub seeks: Vec<Skill>,
    /// A role they're looking for that isn't on the list.
    pub seeks_other: String,
    pub hours: Option<Hours>,
    pub stage: Option<Stage>,
    pub ambition: Option<Ambition>,
    /// Minutes east of UTC.
    pub utc_offset: Option<i16>,
    pub open_to_partner: bool,
}

impl Default for MatchProfile {
    fn default() -> Self {
        Self {
            member: None,
            school: String::new(),
            major: String::new(),
            grad_year: None,
            goals: Vec::new(),
            brings: Vec::new(),
            brings_other: String::new(),
            seeks: Vec::new(),
            seeks_other: String::new(),
            hours: None,
            stage: None,
            ambition: None,
            utc_offset: None,
            open_to_partner: true,
        }
    }
}

impl MatchProfile {
    pub const MAX_TEXT: usize = 100;
    pub const MAX_SKILLS: usize = 3;

    /// Trims the text, drops repeats, and clears school and year for
    /// anyone who isn't a student. Call before `validate`.
    pub fn normalize(&mut self) {
        self.school = self.school.trim().to_owned();
        self.major = self.major.trim().to_owned();
        // No commas: a write-in becomes one tag when it starts a post.
        self.brings_other = write_in::clean(&self.brings_other);
        self.seeks_other = write_in::clean(&self.seeks_other);
        if self.member != Some(Member::Student) {
            self.school.clear();
            self.grad_year = None;
        }
        dedup(&mut self.goals);
        dedup(&mut self.brings);
        dedup(&mut self.seeks);
    }

    /// The limits the database enforces.
    pub fn validate(&self) -> Result<(), String> {
        if self.school.chars().count() > Self::MAX_TEXT || self.major.chars().count() > Self::MAX_TEXT {
            return Err(format!("school and major are at most {} characters", Self::MAX_TEXT));
        }
        if [&self.brings_other, &self.seeks_other].iter().any(|other| other.chars().count() > write_in::MAX_LEN) {
            return Err(format!("keep \"Other\" to {} characters", write_in::MAX_LEN));
        }
        if self.brings_count() > Self::MAX_SKILLS || self.seeks_count() > Self::MAX_SKILLS {
            return Err(format!("pick at most {} roles each", Self::MAX_SKILLS));
        }
        if self.grad_year.is_some_and(|year| !(1950..=2100).contains(&year)) {
            return Err("that graduation year doesn't look right".into());
        }
        if self.utc_offset.is_some_and(|offset| !(-720..=840).contains(&offset)) {
            return Err("that time zone doesn't look right".into());
        }
        Ok(())
    }
}

impl MatchProfile {
    /// Roles they bring, "Other" included.
    pub fn brings_count(&self) -> usize {
        self.brings.len() + usize::from(!self.brings_other.is_empty())
    }

    pub fn seeks_count(&self) -> usize {
        self.seeks.len() + usize::from(!self.seeks_other.is_empty())
    }

    /// What they bring, as people read it: the labels, then "Other".
    pub fn brings_labels(&self) -> Vec<String> {
        labels(&self.brings, &self.brings_other)
    }

    /// The first four screens answered: in the match pool, and able to
    /// see matches. The database's `match_card_ready` (migration
    /// 20261113000005) is the same rule, for the pool and the reminder; a
    /// database test keeps the two in step.
    pub fn is_match_ready(&self) -> bool {
        strength::Step::ALL[..4].iter().all(|step| step.answered_by(self))
    }

    pub fn seeks_labels(&self) -> Vec<String> {
        labels(&self.seeks, &self.seeks_other)
    }
}

fn labels(skills: &[Skill], other: &str) -> Vec<String> {
    let mut labels: Vec<String> = skills.iter().map(|skill| skill.label().to_owned()).collect();
    if !other.is_empty() {
        labels.push(other.to_owned());
    }
    labels
}

fn dedup<T: PartialEq + Copy>(values: &mut Vec<T>) {
    let mut kept = Vec::with_capacity(values.len());
    for &value in values.iter() {
        if !kept.contains(&value) {
            kept.push(value);
        }
    }
    *values = kept;
}

/// A label as it reads mid-sentence: "Design" is "design", "A passion
/// project" is "a passion project", and an acronym like "AI and ML" stays.
pub fn lower(label: &str) -> String {
    let first = label.split_whitespace().next().unwrap_or_default();
    let acronym = first.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !first.chars().any(char::is_lowercase);
    if acronym {
        return label.to_owned();
    }
    let mut chars = label.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// Reads stored slugs, skipping any no longer on offer.
pub fn from_slugs<T: super::slug::Slugged>(slugs: &[String]) -> Vec<T> {
    slugs.iter().filter_map(|slug| T::from_slug(slug)).collect()
}

/// The slugs to store.
pub fn to_slugs<T: super::slug::Slugged>(values: &[T]) -> Vec<String> {
    values.iter().map(|value| value.slug().to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::Slugged;

    #[test]
    fn slugs_round_trip_and_match_serde() {
        for hours in Hours::ALL {
            assert_eq!(<Hours as Slugged>::from_slug(hours.slug()), Some(hours));
            assert_eq!(serde_json::to_string(&hours).unwrap(), format!("\"{}\"", hours.slug()));
        }
        for skill in Skill::ALL {
            assert_eq!(serde_json::to_string(&skill).unwrap(), format!("\"{}\"", skill.slug()));
            assert!(!skill.related().contains(&skill));
        }
        for goal in Goal::ALL {
            assert_eq!(serde_json::to_string(&goal).unwrap(), format!("\"{}\"", goal.slug()));
        }
    }

    #[test]
    fn normalize_drops_repeats_and_student_only_fields() {
        let mut card = MatchProfile {
            member: Some(Member::Founder),
            school: " MIT ".into(),
            grad_year: Some(2027),
            brings: vec![Skill::Design, Skill::Design],
            ..Default::default()
        };
        card.normalize();
        assert_eq!(card.school, "");
        assert_eq!(card.grad_year, None);
        assert_eq!(card.brings, [Skill::Design]);
        assert_eq!(card.validate(), Ok(()));
    }

    #[test]
    fn validate_enforces_the_limits() {
        let too_many = MatchProfile { seeks: Skill::ALL[..4].to_vec(), ..Default::default() };
        assert!(too_many.validate().is_err());
        let bad_year = MatchProfile { grad_year: Some(3000), ..Default::default() };
        assert!(bad_year.validate().is_err());
        let other_too = MatchProfile { brings: Skill::ALL[..3].to_vec(), brings_other: "Legal".into(), ..Default::default() };
        assert!(other_too.validate().is_err(), "Other counts toward the 3");
        let long = MatchProfile { seeks_other: "x".repeat(write_in::MAX_LEN + 1), ..Default::default() };
        assert!(long.validate().is_err());
    }

    #[test]
    fn unknown_slugs_are_skipped() {
        let skills: Vec<Skill> = from_slugs(&["design".into(), "juggling".into()]);
        assert_eq!(skills, [Skill::Design]);
        assert_eq!(to_slugs(&skills), ["design"]);
    }
}
