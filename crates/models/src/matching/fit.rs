//! How two match cards fit: who brings what the other needs, whether
//! their time, stage and time zone line up, and the "why you matched"
//! lines shown on each card.

use serde::{Deserialize, Serialize};

use super::{Hours, MatchProfile, Skill, Stage, filters::MatchFilters, lower, write_in};

/// Time zones further apart than this (in minutes) fail the exact match.
pub const MAX_OFFSET_GAP: i16 = 4 * 60;

/// How `them` fits `me`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fit {
    /// What they bring that I'm looking for.
    pub they_bring: Vec<Skill>,
    /// What I bring that they're looking for.
    pub i_bring: Vec<Skill>,
    /// Their "Other" role, when it's the one I typed in too.
    pub they_bring_other: Option<String>,
    /// My "Other" role, when it's the one they typed in.
    pub i_bring_other: Option<String>,
    /// What they bring that's close to what I'm looking for (and not it).
    pub close: Vec<(Skill, Skill)>,
    /// Hours, stage and time zone all line up (or aren't known), by the
    /// viewer's filters.
    pub in_range: bool,
    /// The viewer's, for what the reasons say doesn't line up.
    pub filters: MatchFilters,
}

impl Fit {
    pub fn of(me: &MatchProfile, them: &MatchProfile, filters: &MatchFilters) -> Self {
        let wanted = looking_for(me);
        let they_bring: Vec<Skill> = them.brings.iter().copied().filter(|skill| wanted.contains(skill)).collect();
        let i_bring: Vec<Skill> = me.brings.iter().copied().filter(|skill| them.seeks.contains(skill)).collect();
        let close = them
            .brings
            .iter()
            .filter(|skill| !wanted.contains(skill))
            .filter_map(|&skill| wanted.iter().find(|want| want.related().contains(&skill)).map(|&want| (skill, want)))
            .collect();
        let they_bring_other = same_other(&them.brings_other, other_looking_for(me));
        let i_bring_other = same_other(&me.brings_other, &them.seeks_other);
        let in_range = hours_fit(me, them, filters) && stage_fits(me, them) && gap_fits(me, them, filters);
        Fit { they_bring, i_bring, they_bring_other, i_bring_other, close, in_range, filters: *filters }
    }

    /// They bring a role I'm looking for, listed or typed in.
    pub fn brings_wanted(&self) -> bool {
        !self.they_bring.is_empty() || self.they_bring_other.is_some()
    }

    /// They're looking for a role I bring, listed or typed in.
    pub fn needs_mine(&self) -> bool {
        !self.i_bring.is_empty() || self.i_bring_other.is_some()
    }

    /// Both bring what the other needs. Someone not looking for a role
    /// (here to meet people in their field) only needs the one way.
    pub fn mutual(&self, me: &MatchProfile) -> bool {
        self.brings_wanted() && (me.seeks_count() == 0 || self.needs_mine())
    }

    /// Listed roles count double: a typed-in match is a looser guess.
    pub fn score(&self) -> usize {
        2 * (self.they_bring.len() + self.i_bring.len())
            + usize::from(self.they_bring_other.is_some())
            + usize::from(self.i_bring_other.is_some())
    }
}

/// `theirs`, when it names the same thing as `wanted` (both typed in).
fn same_other(theirs: &str, wanted: &str) -> Option<String> {
    (!theirs.is_empty() && !wanted.is_empty() && write_in::overlaps(theirs, wanted)).then(|| theirs.to_owned())
}

/// The roles to match against: what I'm looking for, or, if nothing,
/// what I do (to meet people in my field).
pub fn looking_for(me: &MatchProfile) -> Vec<Skill> {
    if me.seeks_count() == 0 { me.brings.clone() } else { me.seeks.clone() }
}

/// The "Other" side of `looking_for`.
pub fn other_looking_for(me: &MatchProfile) -> &str {
    if me.seeks_count() == 0 { &me.brings_other } else { &me.seeks_other }
}

/// `looking_for` as people read it, "Other" included.
pub fn looking_for_labels(me: &MatchProfile) -> Vec<String> {
    if me.seeks_count() == 0 { me.brings_labels() } else { me.seeks_labels() }
}

/// At least the viewer's minimum, if they set one; otherwise within a
/// step of the viewer's own hours.
fn hours_fit(me: &MatchProfile, them: &MatchProfile, filters: &MatchFilters) -> bool {
    match (filters.min_hours, me.hours, them.hours) {
        (Some(min), _, Some(theirs)) => theirs >= min,
        (None, Some(mine), Some(theirs)) => (mine as i32 - theirs as i32).abs() <= 1,
        _ => true,
    }
}

fn stage_fits(me: &MatchProfile, them: &MatchProfile) -> bool {
    match (me.stage, them.stage) {
        (Some(a), Some(b)) => a == b || a == Stage::Any || b == Stage::Any,
        _ => true,
    }
}

fn gap_fits(me: &MatchProfile, them: &MatchProfile, filters: &MatchFilters) -> bool {
    offset_gap(me, them).is_none_or(|gap| gap.abs() <= filters.max_gap_minutes())
}

/// How far ahead of me they are, in minutes, when both are known.
fn offset_gap(me: &MatchProfile, them: &MatchProfile) -> Option<i16> {
    Some(them.utc_offset? - me.utc_offset?)
}

/// One line on a match: why they're there, or (`fits` false) something
/// that doesn't line up, which the card marks differently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub text: String,
    pub fits: bool,
}

impl From<String> for Reason {
    fn from(text: String) -> Self {
        Reason { text, fits: true }
    }
}

/// Why they're on my list, most telling first, at most `MAX_REASONS`:
/// the roles, then (when hours, stage or time zone keep them out of the
/// exact matches) what doesn't line up, then what's shared.
pub fn reasons(me: &MatchProfile, them: &MatchProfile, fit: &Fit) -> Vec<Reason> {
    let mut lines: Vec<Reason> = Vec::new();
    let mut fits = |text: String| lines.push(Reason { text, fits: true });
    if let Some(needs) = fit.i_bring.first().map(|skill| skill.label()).or(fit.i_bring_other.as_deref()) {
        fits(format!("Needs {}, which you bring", lower(needs)));
    }
    match (fit.they_bring.first(), &fit.they_bring_other, fit.close.first()) {
        (Some(skill), _, _) => fits(format!("Brings {}", lower(skill.label()))),
        (None, Some(other), _) => fits(format!("Brings {}", lower(other))),
        (None, None, Some((skill, want))) => fits(format!("Brings {}, close to {}", lower(skill.label()), lower(want.label()))),
        _ => {}
    }
    if !fit.in_range {
        lines.extend(mismatches(me, them, &fit.filters).into_iter().map(|text| Reason { text, fits: false }));
    }
    lines.extend(shared(me, them, fit).into_iter().map(Reason::from));
    lines.truncate(MAX_REASONS);
    lines
}

/// What they and I have in common, for `reasons`.
fn shared(me: &MatchProfile, them: &MatchProfile, fit: &Fit) -> Vec<String> {
    let mut lines = Vec::new();
    if !me.school.is_empty() && me.school.eq_ignore_ascii_case(&them.school) {
        lines.push(format!("Both at {}", them.school));
    } else if !them.school.is_empty() {
        lines.push(them.school.clone());
    }
    if fit.in_range
        && let Some(gap) = offset_gap(me, them).filter(|gap| gap.abs() >= SHOWN_GAP)
    {
        lines.push(time_apart(gap));
    }
    if let (Some(a), Some(b)) = (me.hours, them.hours)
        && a == b
    {
        lines.push(format!("Both {}", lower(b.label())));
    }
    if let (Some(a), Some(b)) = (me.ambition, them.ambition)
        && a == b
    {
        lines.push(format!("Both want {}", lower(b.label())));
    }
    lines
}

pub const MAX_REASONS: usize = 3;

/// Time zones closer than this (in minutes) aren't worth a line.
const SHOWN_GAP: i16 = 2 * 60;

/// What keeps them out of the exact matches.
fn mismatches(me: &MatchProfile, them: &MatchProfile, filters: &MatchFilters) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(b) = them.hours
        && !hours_fit(me, them, filters)
    {
        lines.push(match b {
            Hours::FullTime => "Can work full time".to_owned(),
            _ => format!("Can give {}", lower(b.label())),
        });
    }
    if let Some(b) = them.stage
        && !stage_fits(me, them)
    {
        lines.push(
            match b {
                Stage::Idea => "Wants to start from an idea",
                Stage::Building => "Wants a project already being built",
                Stage::Launched => "Wants a project that's launched",
                Stage::Any => "Open to any stage",
            }
            .to_owned(),
        );
    }
    if let Some(gap) = offset_gap(me, them)
        && !gap_fits(me, them, filters)
    {
        lines.push(time_apart(gap));
    }
    lines
}

fn time_apart(gap: i16) -> String {
    format!("{}h {}", gap.abs() / 60, if gap > 0 { "ahead" } else { "behind" })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the reasons say, for comparing with text.
    fn lines(me: &MatchProfile, them: &MatchProfile, fit: &Fit) -> Vec<String> {
        reasons(me, them, fit).into_iter().map(|reason| reason.text).collect()
    }
    use crate::matching::Ambition;

    fn card(brings: &[Skill], seeks: &[Skill]) -> MatchProfile {
        MatchProfile { brings: brings.to_vec(), seeks: seeks.to_vec(), ..Default::default() }
    }

    fn none() -> MatchFilters {
        MatchFilters::default()
    }

    #[test]
    fn filters_replace_the_default_ranges() {
        let me = MatchProfile { utc_offset: Some(0), hours: Some(Hours::Under5), ..Default::default() };
        let them = MatchProfile { utc_offset: Some(360), hours: Some(Hours::FullTime), ..Default::default() };
        assert!(!Fit::of(&me, &them, &none()).in_range);
        let wide = MatchFilters { max_gap_hours: Some(8), min_hours: Some(Hours::From10To20), ..none() };
        assert!(Fit::of(&me, &them, &wide).in_range);
        let part_time = MatchProfile { hours: Some(Hours::From5To10), ..them };
        let fit = Fit::of(&me, &part_time, &wide);
        assert!(!fit.in_range);
        assert_eq!(mismatches(&me, &part_time, &wide), ["Can give 5–10 hours a week"]);
        let idea = MatchProfile { stage: Some(Stage::Idea), ..Default::default() };
        let built = MatchProfile { stage: Some(Stage::Building), ..Default::default() };
        assert_eq!(mismatches(&idea, &built, &none()), ["Wants a project already being built"]);
    }

    #[test]
    fn mutual_needs_both_ways() {
        let me = card(&[Skill::Design], &[Skill::Marketing]);
        let both = card(&[Skill::Marketing], &[Skill::Design]);
        let one_way = card(&[Skill::Marketing], &[Skill::Backend]);
        assert!(Fit::of(&me, &both, &none()).mutual(&me));
        assert!(!Fit::of(&me, &one_way, &none()).mutual(&me));
        assert_eq!(Fit::of(&me, &one_way, &none()).they_bring, [Skill::Marketing]);
    }

    #[test]
    fn related_roles_count_as_close() {
        let me = card(&[Skill::Design], &[Skill::Marketing]);
        let growth = card(&[Skill::Growth], &[]);
        assert_eq!(Fit::of(&me, &growth, &none()).close, [(Skill::Growth, Skill::Marketing)]);
    }

    #[test]
    fn far_time_zones_and_hours_are_out_of_range() {
        let me = MatchProfile { utc_offset: Some(-300), hours: Some(Hours::Under5), ..Default::default() };
        let near = MatchProfile { utc_offset: Some(-480), hours: Some(Hours::From5To10), ..Default::default() };
        let far = MatchProfile { utc_offset: Some(60), ..Default::default() };
        let full_time = MatchProfile { hours: Some(Hours::FullTime), ..Default::default() };
        assert!(Fit::of(&me, &near, &none()).in_range);
        assert!(!Fit::of(&me, &far, &none()).in_range);
        assert!(!Fit::of(&me, &full_time, &none()).in_range);
    }

    #[test]
    fn reasons_say_why() {
        let me = MatchProfile {
            school: "UMich".into(),
            utc_offset: Some(-300),
            ambition: Some(Ambition::Venture),
            ..card(&[Skill::Design], &[Skill::Marketing])
        };
        let them = MatchProfile {
            school: "umich".into(),
            utc_offset: Some(-480),
            ambition: Some(Ambition::Venture),
            ..card(&[Skill::Marketing], &[Skill::Design])
        };
        let fit = Fit::of(&me, &them, &none());
        assert_eq!(lines(&me, &them, &fit), ["Needs design, which you bring", "Brings marketing", "Both at umich"]);
        let growth = card(&[Skill::Growth], &[]);
        assert_eq!(lines(&me, &growth, &Fit::of(&me, &growth, &none())), ["Brings growth, close to marketing"]);
    }

    #[test]
    fn out_of_range_matches_say_what_doesn_t_line_up_first() {
        let me = MatchProfile { hours: Some(Hours::FullTime), school: "UMich".into(), ..card(&[Skill::Design], &[Skill::Marketing]) };
        let them = MatchProfile { hours: Some(Hours::Under5), school: "UCLA".into(), ..card(&[Skill::Marketing], &[Skill::Design]) };
        let fit = Fit::of(&me, &them, &none());
        assert!(!fit.in_range);
        assert_eq!(
            lines(&me, &them, &fit),
            ["Needs design, which you bring", "Brings marketing", "Can give under 5 hours a week"]
        );
    }

    #[test]
    fn typed_in_roles_match_each_other() {
        let me = MatchProfile { seeks_other: "Video editing".into(), ..card(&[Skill::Design], &[]) };
        let editor = MatchProfile { brings_other: "Video editor".into(), ..card(&[], &[Skill::Design]) };
        let fit = Fit::of(&me, &editor, &none());
        assert!(fit.mutual(&me));
        assert_eq!(fit.score(), 3, "below a match on two listed roles");
        assert_eq!(lines(&me, &editor, &fit), ["Needs design, which you bring", "Brings video editor"]);

        let legal = MatchProfile { brings_other: "Legal".into(), ..card(&[], &[Skill::Design]) };
        assert!(!Fit::of(&me, &legal, &none()).mutual(&me));

        // Both ways typed in.
        let me = MatchProfile { brings_other: "Hardware".into(), seeks_other: "Legal".into(), ..Default::default() };
        let lawyer = MatchProfile { brings_other: "Legal advice".into(), seeks_other: "hardware prototyping".into(), ..Default::default() };
        let fit = Fit::of(&me, &lawyer, &none());
        assert!(fit.mutual(&me));
        assert_eq!(lines(&me, &lawyer, &fit), ["Needs hardware, which you bring", "Brings legal advice"]);
    }

    #[test]
    fn lower_keeps_acronyms() {
        assert_eq!(lower("AI and ML"), "AI and ML");
        assert_eq!(lower("Design"), "design");
        assert_eq!(lower("A venture-scale startup"), "a venture-scale startup");
        assert_eq!(lower("5–10 hours a week"), "5–10 hours a week");
    }

    #[test]
    fn what_keeps_them_out_is_marked() {
        let me = MatchProfile { hours: Some(Hours::FullTime), ..card(&[Skill::Design], &[Skill::Marketing]) };
        let them = MatchProfile { hours: Some(Hours::Under5), ..card(&[Skill::Marketing], &[Skill::Design]) };
        let fit = Fit::of(&me, &them, &MatchFilters::default());
        let lines = reasons(&me, &them, &fit);
        assert!(lines[0].fits && lines[1].fits);
        assert_eq!(lines[2], Reason { text: "Can give under 5 hours a week".into(), fits: false });
    }
}
