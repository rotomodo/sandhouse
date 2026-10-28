//! Discover's Matches view: exact matches first, and when there are few,
//! labelled sections that loosen one thing at a time (like a marketplace's
//! "nothing near you, but…"), so the page is never empty while anyone is
//! looking.

use serde::{Deserialize, Serialize};

use super::{
    Goal, MatchProfile, Skill,
    fit::{Fit, looking_for, reasons},
    strength::Strength,
};
use crate::models::person::Person;

/// How many exact matches to show.
pub const EXACT_LIMIT: usize = 24;
/// Fewer exact matches than this, and the looser sections show too.
pub const FEW: usize = 5;
/// How many each looser section shows.
pub const SECTION_LIMIT: usize = 6;

/// Someone in the match pool, as the server hands them to `rank`.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub person: Person,
    pub card: MatchProfile,
    /// How far their profile's vector is from the viewer's, when both exist.
    pub distance: Option<f64>,
}

/// Someone on the Matches view, with why they're there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Match {
    pub person: Person,
    /// Their card, without the time zone (the reasons say "3h ahead").
    pub card: MatchProfile,
    pub reasons: Vec<String>,
}

/// Which way a looser section loosens the search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Loosened {
    /// Fit both ways, but hours, stage or time zone don't line up.
    FurtherOut,
    /// Bring a role close to what's needed.
    CloseRoles,
    /// Bring what's needed, but aren't looking for what the viewer brings.
    OneWay,
    /// Students of the same subject at other schools.
    SameSubject,
    /// Profiles near the viewer's, whatever their roles.
    Similar,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub loosened: Loosened,
    pub heading: String,
    pub matches: Vec<Match>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Matches {
    /// The roles matched against, for "No exact matches for … yet".
    pub looking_for: Vec<Skill>,
    pub exact: Vec<Match>,
    /// Only when `exact` is short; never an empty section.
    pub more: Vec<Section>,
}

/// What the Matches view gets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MatchesPage {
    SignedOut,
    /// Not match-ready: the gate, with how many people are looking for
    /// what they bring.
    Gate { strength: Strength, seeking_you: i64 },
    Ready(Matches),
}

/// Sorts the pool for `me`. Candidates must already leave out `me`,
/// blocked people, and anyone not match-ready or open to partners.
pub fn rank(me: &MatchProfile, pool: Vec<Candidate>) -> Matches {
    let wanted = looking_for(me);
    let mut rest: Vec<(Candidate, Fit)> = pool
        .into_iter()
        .filter(|c| !c.card.goals.iter().all(|goal| *goal == Goal::JustLooking))
        .map(|c| {
            let fit = Fit::of(me, &c.card);
            (c, fit)
        })
        .collect();
    // Nearest first, so every section below keeps that order.
    rest.sort_by(|(a, _), (b, _)| a.distance.unwrap_or(f64::MAX).total_cmp(&b.distance.unwrap_or(f64::MAX)));

    let mut exact = take(&mut rest, EXACT_LIMIT, |c, fit| fit.mutual(me) && fit.in_range && c.card.open_to_partner);
    exact.sort_by_key(|(_, fit)| std::cmp::Reverse(fit.score()));
    let exact: Vec<Match> = exact.into_iter().map(|(c, fit)| to_match(me, c, &fit)).collect();

    let mut more = Vec::new();
    if exact.len() < FEW {
        let names = names(&wanted);
        let mine = names_of(&me.brings);
        let major = me.major.clone();
        let mut section = |loosened, heading: String, keep: &dyn Fn(&Candidate, &Fit) -> bool| {
            let picked = take(&mut rest, SECTION_LIMIT, keep);
            if !picked.is_empty() {
                let matches = picked.into_iter().map(|(c, fit)| to_match(me, c, &fit)).collect();
                more.push(Section { loosened, heading, matches });
            }
        };
        section(Loosened::FurtherOut, format!("{names}, a little further out"), &|_, fit| fit.mutual(me));
        section(Loosened::CloseRoles, format!("Roles close to {}", lower_first(&names)), &|_, fit| {
            fit.they_bring.is_empty() && !fit.close.is_empty()
        });
        section(Loosened::OneWay, format!("Bring what you need, not looking for {} yet", lower_first(&mine)), &|_, fit| {
            !fit.they_bring.is_empty()
        });
        if !major.is_empty() {
            section(Loosened::SameSubject, format!("Studying {major} at other schools"), &|c, _| {
                c.card.major.eq_ignore_ascii_case(&major) && !c.card.school.eq_ignore_ascii_case(&me.school)
            });
        }
        section(Loosened::Similar, "Into similar things".to_owned(), &|_, _| true);
    }
    Matches { looking_for: wanted, exact, more }
}

/// Moves up to `limit` of `rest` that pass `keep` out, in order.
fn take(rest: &mut Vec<(Candidate, Fit)>, limit: usize, keep: impl Fn(&Candidate, &Fit) -> bool) -> Vec<(Candidate, Fit)> {
    let mut picked = Vec::new();
    let mut left = Vec::with_capacity(rest.len());
    for (c, fit) in rest.drain(..) {
        if picked.len() < limit && keep(&c, &fit) {
            picked.push((c, fit));
        } else {
            left.push((c, fit));
        }
    }
    *rest = left;
    picked
}

fn to_match(me: &MatchProfile, c: Candidate, fit: &Fit) -> Match {
    let reasons = reasons(me, &c.card, fit);
    Match { person: c.person, card: MatchProfile { utc_offset: None, ..c.card }, reasons }
}

/// "Marketing or sales", for headings.
pub fn names(skills: &[Skill]) -> String {
    names_of(skills)
}

fn names_of(skills: &[Skill]) -> String {
    match skills {
        [] => "People".to_owned(),
        [one] => one.label().to_owned(),
        [init @ .., last] => {
            let init: Vec<&str> = init.iter().map(|skill| skill.label()).collect();
            format!("{} or {}", init.join(", "), last.label().to_lowercase())
        }
    }
}

fn lower_first(text: &str) -> String {
    if text.starts_with("AI") {
        return text.to_owned();
    }
    let mut chars = text.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
#[path = "ranking_tests.rs"]
mod tests;
