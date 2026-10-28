//! How two match cards fit: who brings what the other needs, whether
//! their time, stage and time zone line up, and the "why you matched"
//! lines shown on each card.

use super::{Hours, MatchProfile, Skill, Stage};

/// Time zones further apart than this (in minutes) fail the exact match.
pub const MAX_OFFSET_GAP: i16 = 4 * 60;

/// How `them` fits `me`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fit {
    /// What they bring that I'm looking for.
    pub they_bring: Vec<Skill>,
    /// What I bring that they're looking for.
    pub i_bring: Vec<Skill>,
    /// What they bring that's close to what I'm looking for (and not it).
    pub close: Vec<(Skill, Skill)>,
    /// Hours, stage and time zone all line up (or aren't known).
    pub in_range: bool,
}

impl Fit {
    pub fn of(me: &MatchProfile, them: &MatchProfile) -> Self {
        let wanted = looking_for(me);
        let they_bring: Vec<Skill> = them.brings.iter().copied().filter(|skill| wanted.contains(skill)).collect();
        let i_bring: Vec<Skill> = me.brings.iter().copied().filter(|skill| them.seeks.contains(skill)).collect();
        let close = them
            .brings
            .iter()
            .filter(|skill| !wanted.contains(skill))
            .filter_map(|&skill| wanted.iter().find(|want| want.related().contains(&skill)).map(|&want| (skill, want)))
            .collect();
        Fit { they_bring, i_bring, close, in_range: in_range(me, them) }
    }

    /// Both bring what the other needs. Someone not looking for a role
    /// (here to meet people in their field) only needs the one way.
    pub fn mutual(&self, me: &MatchProfile) -> bool {
        !self.they_bring.is_empty() && (me.seeks.is_empty() || !self.i_bring.is_empty())
    }

    pub fn score(&self) -> usize {
        self.they_bring.len() + self.i_bring.len()
    }
}

/// The roles to match against: what I'm looking for, or, if nothing,
/// what I do (to meet people in my field).
pub fn looking_for(me: &MatchProfile) -> Vec<Skill> {
    if me.seeks.is_empty() { me.brings.clone() } else { me.seeks.clone() }
}

fn in_range(me: &MatchProfile, them: &MatchProfile) -> bool {
    let hours = match (me.hours, them.hours) {
        (Some(a), Some(b)) => (a as i32 - b as i32).abs() <= 1,
        _ => true,
    };
    let stage = match (me.stage, them.stage) {
        (Some(a), Some(b)) => a == b || a == Stage::Any || b == Stage::Any,
        _ => true,
    };
    hours && stage && offset_gap(me, them).is_none_or(|gap| gap.abs() <= MAX_OFFSET_GAP)
}

/// How far ahead of me they are, in minutes, when both are known.
fn offset_gap(me: &MatchProfile, them: &MatchProfile) -> Option<i16> {
    Some(them.utc_offset? - me.utc_offset?)
}

/// Why they're on my list, most telling first, at most `MAX_REASONS`:
/// the roles, then (when hours, stage or time zone keep them out of the
/// exact matches) what doesn't line up, then what's shared.
pub fn reasons(me: &MatchProfile, them: &MatchProfile, fit: &Fit) -> Vec<String> {
    let mut lines = Vec::new();
    for skill in fit.i_bring.iter().take(1) {
        lines.push(format!("Needs {}, which you bring", lower(skill.label())));
    }
    match (fit.they_bring.first(), fit.close.first()) {
        (Some(skill), _) => lines.push(format!("Brings {}", lower(skill.label()))),
        (None, Some((skill, want))) => lines.push(format!("Brings {}, close to {}", lower(skill.label()), lower(want.label()))),
        _ => {}
    }
    let gap = offset_gap(me, them).filter(|gap| gap.abs() >= SHOWN_GAP);
    if !fit.in_range {
        lines.extend(mismatches(me, them));
    }
    if !me.school.is_empty() && me.school.eq_ignore_ascii_case(&them.school) {
        lines.push(format!("Both at {}", them.school));
    } else if !them.school.is_empty() {
        lines.push(them.school.clone());
    }
    if fit.in_range
        && let Some(gap) = gap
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
    lines.truncate(MAX_REASONS);
    lines
}

pub const MAX_REASONS: usize = 3;

/// Time zones closer than this (in minutes) aren't worth a line.
const SHOWN_GAP: i16 = 2 * 60;

/// What keeps them out of the exact matches.
fn mismatches(me: &MatchProfile, them: &MatchProfile) -> Vec<String> {
    let mut lines = Vec::new();
    if let (Some(a), Some(b)) = (me.hours, them.hours)
        && (a as i32 - b as i32).abs() > 1
    {
        lines.push(match b {
            Hours::FullTime => "Can work full time".to_owned(),
            _ => format!("Can give {}", lower(b.label())),
        });
    }
    if let (Some(a), Some(b)) = (me.stage, them.stage)
        && a != b
        && a != Stage::Any
        && b != Stage::Any
    {
        lines.push(format!("Wants a project that's {}", lower(b.label())));
    }
    if let Some(gap) = offset_gap(me, them).filter(|gap| gap.abs() > MAX_OFFSET_GAP) {
        lines.push(time_apart(gap));
    }
    lines
}

fn time_apart(gap: i16) -> String {
    format!("{}h {}", gap.abs() / 60, if gap > 0 { "ahead" } else { "behind" })
}

/// "Front-end engineering" stays, "AI and ML" stays; only a leading
/// capital that starts an ordinary word drops.
fn lower(label: &str) -> String {
    let mut chars = label.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if second.is_lowercase() => first.to_lowercase().chain(label.chars().skip(1)).collect(),
        _ => label.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::matching::Ambition;

    fn card(brings: &[Skill], seeks: &[Skill]) -> MatchProfile {
        MatchProfile { brings: brings.to_vec(), seeks: seeks.to_vec(), ..Default::default() }
    }

    #[test]
    fn mutual_needs_both_ways() {
        let me = card(&[Skill::Design], &[Skill::Marketing]);
        let both = card(&[Skill::Marketing], &[Skill::Design]);
        let one_way = card(&[Skill::Marketing], &[Skill::Backend]);
        assert!(Fit::of(&me, &both).mutual(&me));
        assert!(!Fit::of(&me, &one_way).mutual(&me));
        assert_eq!(Fit::of(&me, &one_way).they_bring, [Skill::Marketing]);
    }

    #[test]
    fn related_roles_count_as_close() {
        let me = card(&[Skill::Design], &[Skill::Marketing]);
        let growth = card(&[Skill::Growth], &[]);
        assert_eq!(Fit::of(&me, &growth).close, [(Skill::Growth, Skill::Marketing)]);
    }

    #[test]
    fn far_time_zones_and_hours_are_out_of_range() {
        let me = MatchProfile { utc_offset: Some(-300), hours: Some(Hours::Under5), ..Default::default() };
        let near = MatchProfile { utc_offset: Some(-480), hours: Some(Hours::From5To10), ..Default::default() };
        let far = MatchProfile { utc_offset: Some(60), ..Default::default() };
        let full_time = MatchProfile { hours: Some(Hours::FullTime), ..Default::default() };
        assert!(Fit::of(&me, &near).in_range);
        assert!(!Fit::of(&me, &far).in_range);
        assert!(!Fit::of(&me, &full_time).in_range);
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
        let fit = Fit::of(&me, &them);
        assert_eq!(reasons(&me, &them, &fit), ["Needs design, which you bring", "Brings marketing", "Both at umich"]);
        let growth = card(&[Skill::Growth], &[]);
        assert_eq!(reasons(&me, &growth, &Fit::of(&me, &growth)), ["Brings growth, close to marketing"]);
    }

    #[test]
    fn out_of_range_matches_say_what_doesn_t_line_up_first() {
        let me = MatchProfile { hours: Some(Hours::FullTime), school: "UMich".into(), ..card(&[Skill::Design], &[Skill::Marketing]) };
        let them = MatchProfile { hours: Some(Hours::Under5), school: "UCLA".into(), ..card(&[Skill::Marketing], &[Skill::Design]) };
        let fit = Fit::of(&me, &them);
        assert!(!fit.in_range);
        assert_eq!(
            reasons(&me, &them, &fit),
            ["Needs design, which you bring", "Brings marketing", "Can give under 5 hours a week"]
        );
    }

    #[test]
    fn lower_keeps_acronyms() {
        assert_eq!(lower("AI and ML"), "AI and ML");
        assert_eq!(lower("Design"), "design");
    }
}
