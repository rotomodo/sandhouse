use uuid::Uuid;

use super::*;
use crate::{
    friend::Friendship,
    matching::{Hours, Member, Skill},
    user::PublicUser,
};

fn candidate(name: &str, card: MatchProfile, distance: f64) -> Candidate {
    Candidate {
        person: Person {
            user: PublicUser::new(Uuid::new_v4(), Some(name.to_owned()), None),
            bio: None,
            kinds: vec![],
            tags: vec![],
            open_posts: 0,
            friendship: Friendship::None,
        },
        card,
        distance: Some(distance),
        verified_student: false,
    }
}

fn none() -> MatchFilters {
    MatchFilters::default()
}

fn card(brings: &[Skill], seeks: &[Skill]) -> MatchProfile {
    MatchProfile {
        member: Some(Member::Student),
        goals: vec![Goal::FindCofounder],
        brings: brings.to_vec(),
        seeks: seeks.to_vec(),
        ..Default::default()
    }
}

fn names_in(matches: &[Match]) -> Vec<String> {
    matches.iter().map(|m| m.person.user.display_name().to_owned()).collect()
}

/// A designer who needs a marketing lead.
fn designer() -> MatchProfile {
    MatchProfile { major: "Business".into(), school: "UMich".into(), ..card(&[Skill::Design], &[Skill::Marketing]) }
}

#[test]
fn exact_matches_fit_both_ways_and_come_first() {
    let pool = vec![
        candidate("growth", card(&[Skill::Growth], &[Skill::Design]), 0.1),
        candidate("marketer", card(&[Skill::Marketing], &[Skill::Design]), 0.5),
    ];
    let matches = rank(&designer(), &none(), pool);
    assert_eq!(names_in(&matches.exact), ["marketer"]);
    assert_eq!(matches.looking_for, ["Marketing"]);
}

#[test]
fn no_exact_match_still_shows_something_in_labelled_sections() {
    let far = MatchProfile { hours: Some(Hours::FullTime), ..card(&[Skill::Marketing], &[Skill::Design]) };
    let me = MatchProfile { hours: Some(Hours::Under5), ..designer() };
    let pool = vec![
        candidate("far", far, 0.2),
        candidate("growth", card(&[Skill::Growth], &[Skill::Backend]), 0.3),
        candidate("one-way", card(&[Skill::Marketing], &[Skill::Backend]), 0.4),
        candidate(
            "classmate",
            MatchProfile { major: "business".into(), school: "UCLA".into(), ..card(&[Skill::Ops], &[]) },
            0.5,
        ),
        candidate("other", card(&[Skill::Backend], &[Skill::Ai]), 0.6),
    ];
    let matches = rank(&me, &none(), pool);
    assert!(matches.exact.is_empty());
    let sections: Vec<(Loosened, Vec<String>)> =
        matches.more.iter().map(|s| (s.loosened, names_in(&s.matches))).collect();
    assert_eq!(
        sections,
        [
            (Loosened::FurtherOut, vec!["far".to_owned()]),
            (Loosened::CloseRoles, vec!["growth".to_owned()]),
            (Loosened::OneWay, vec!["one-way".to_owned()]),
            (Loosened::SameSubject, vec!["classmate".to_owned()]),
            (Loosened::Similar, vec!["other".to_owned()]),
        ]
    );
    assert_eq!(matches.more[1].heading, "Roles close to marketing");
}

#[test]
fn enough_exact_matches_skip_the_looser_sections() {
    let pool = (0..FEW)
        .map(|i| candidate(&format!("m{i}"), card(&[Skill::Marketing], &[Skill::Design]), i as f64))
        .chain([candidate("growth", card(&[Skill::Growth], &[]), 0.0)])
        .collect();
    let matches = rank(&designer(), &none(), pool);
    assert_eq!(matches.exact.len(), FEW);
    assert!(matches.more.is_empty());
}

#[test]
fn empty_sections_are_left_out_and_just_looking_is_skipped() {
    let looking = MatchProfile { goals: vec![Goal::JustLooking], ..card(&[Skill::Marketing], &[Skill::Design]) };
    let matches = rank(&designer(), &none(), vec![candidate("looker", looking, 0.1)]);
    assert!(matches.exact.is_empty());
    assert!(matches.more.is_empty());
}

#[test]
fn time_zones_stay_private() {
    let them = MatchProfile { utc_offset: Some(60), ..card(&[Skill::Marketing], &[Skill::Design]) };
    let matches = rank(&designer(), &none(), vec![candidate("them", them, 0.1)]);
    assert_eq!(matches.exact[0].card.utc_offset, None);
}

#[test]
fn typed_in_roles_match_but_rank_below_listed_ones() {
    let me = MatchProfile { seeks_other: "Video editing".into(), ..designer() };
    let pool = vec![
        candidate("editor", MatchProfile { brings_other: "video editor".into(), ..card(&[], &[Skill::Design]) }, 0.1),
        candidate("marketer", card(&[Skill::Marketing], &[Skill::Design]), 0.5),
    ];
    let matches = rank(&me, &none(), pool);
    assert_eq!(names_in(&matches.exact), ["marketer", "editor"]);
    assert_eq!(matches.looking_for, ["Marketing", "Video editing"]);
    assert_eq!(matches.exact[1].reasons.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["Needs design, which you bring", "Brings video editor"]);
}

#[test]
fn names_join_with_or() {
    assert_eq!(names(&["Marketing".into(), "Sales".into()]), "marketing or sales");
    assert_eq!(names(&["Product".into(), "Research".into(), "AI and ML".into()]), "product, research or AI and ML");
    assert_eq!(names(&[]), "people");
}

#[test]
fn strict_filters_leave_people_out_everywhere() {
    let marketer = card(&[Skill::Marketing], &[Skill::Design]);
    let verified = Candidate { verified_student: true, ..candidate("verified", marketer.clone(), 0.2) };
    let elsewhere = MatchProfile { school: "UCLA".into(), ..marketer.clone() };
    let pool = vec![candidate("unverified", marketer, 0.1), verified, candidate("elsewhere", elsewhere, 0.3)];

    let only_verified = MatchFilters { verified_only: true, ..none() };
    let matches = rank(&designer(), &only_verified, pool.clone());
    assert_eq!(names_in(&matches.exact), ["verified"]);
    assert!(matches.exact[0].verified_student);
    assert!(matches.filtered);

    // The designer is at UMich; the two with no school are left out too.
    let same_school = MatchFilters { same_school_only: true, ..none() };
    assert!(rank(&designer(), &same_school, pool).exact.is_empty());
}
