//! "Other" on the roles screen: a role someone types because it isn't on
//! the list (`MatchProfile::brings_other`, `seeks_other`).
//!
//! No model in the loop: `suggest` catches the ones that are really a
//! listed role ("UI/UX" is Design) so they match exactly, and `overlaps`
//! matches two write-ins that share a word ("video editing" and "video
//! editor"). Anything looser is left to the profile's embedding, which
//! has the brings write-in in it (`embed::text::card`).

use super::Skill;

/// The longest write-in, in characters.
pub const MAX_LEN: usize = 40;

/// Words that, alone, mean a listed role. Lowercase; matched against
/// whole words, or the whole write-in for the ones with a space.
const MEANS: &[(&str, Skill)] = &[
    ("frontend", Skill::Frontend),
    ("front-end", Skill::Frontend),
    ("front end", Skill::Frontend),
    ("react", Skill::Frontend),
    ("web developer", Skill::Frontend),
    ("backend", Skill::Backend),
    ("back-end", Skill::Backend),
    ("back end", Skill::Backend),
    ("devops", Skill::Backend),
    ("database", Skill::Backend),
    ("ios", Skill::Mobile),
    ("android", Skill::Mobile),
    ("flutter", Skill::Mobile),
    ("ml", Skill::Ai),
    ("llm", Skill::Ai),
    ("machine learning", Skill::Ai),
    ("data science", Skill::Ai),
    ("ux", Skill::Design),
    ("ui", Skill::Design),
    ("ui/ux", Skill::Design),
    ("figma", Skill::Design),
    ("branding", Skill::Design),
    ("pm", Skill::Product),
    ("product manager", Skill::Product),
    ("seo", Skill::Marketing),
    ("ads", Skill::Marketing),
    ("social media", Skill::Marketing),
    ("growth hacking", Skill::Growth),
    ("bizdev", Skill::Sales),
    ("business development", Skill::Sales),
    ("partnerships", Skill::Sales),
    ("video", Skill::Content),
    ("writing", Skill::Content),
    ("copywriting", Skill::Content),
    ("youtube", Skill::Content),
    ("discord", Skill::Community),
    ("finance", Skill::Ops),
    ("accounting", Skill::Ops),
    ("operations", Skill::Ops),
];

/// Trimmed, single-spaced, without commas.
pub fn clean(text: &str) -> String {
    text.replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The listed role a write-in most likely means, for "Did you mean
/// Design?". `None` for something genuinely new.
pub fn suggest(text: &str) -> Option<Skill> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    if let Some(skill) = Skill::ALL.iter().find(|skill| skill.label().eq_ignore_ascii_case(&text)) {
        return Some(*skill);
    }
    let words = words(&text);
    MEANS
        .iter()
        .find(|(means, _)| if means.contains(' ') { text.contains(means) } else { words.iter().any(|word| word == means) || text == *means })
        .map(|&(_, skill)| skill)
}

/// Two write-ins name the same thing: they share a word, allowing for
/// endings ("editing" and "editor").
pub fn overlaps(a: &str, b: &str) -> bool {
    let (a, b) = (words(&a.to_lowercase()), words(&b.to_lowercase()));
    a.iter().filter(|word| !SKIP.contains(&word.as_str())).any(|x| b.iter().any(|y| same_word(x, y)))
}

/// Too common to say two write-ins are the same thing.
const SKIP: &[&str] = &["and", "the", "for", "with", "someone", "person", "expert", "help", "lead", "engineer", "engineering", "developer"];

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '/' || c == '-'))
        .filter(|word| word.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

/// Equal, or (both at least 4 letters) the same first 4: "edit", "video".
fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let stem = |word: &str| word.chars().take(4).collect::<String>();
    a.chars().count() >= 4 && b.chars().count() >= 4 && stem(a) == stem(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_listed_role_it_means() {
        assert_eq!(suggest("UI/UX"), Some(Skill::Design));
        assert_eq!(suggest("  marketing "), Some(Skill::Marketing));
        assert_eq!(suggest("Machine learning research"), Some(Skill::Ai));
        assert_eq!(suggest("iOS apps"), Some(Skill::Mobile));
        assert_eq!(suggest("Hardware and PCB design"), None);
        assert_eq!(suggest("Music production"), None);
        assert_eq!(suggest(""), None);
    }

    #[test]
    fn clean_drops_commas_and_extra_spaces() {
        assert_eq!(clean("  Legal,  finance "), "Legal finance");
    }

    #[test]
    fn overlaps_on_a_shared_word() {
        assert!(overlaps("Video editing", "a video editor"));
        assert!(overlaps("Legal", "legal advice"));
        assert!(overlaps("3D modelling", "3d"));
        assert!(!overlaps("Hardware engineer", "Audio engineer"));
        assert!(!overlaps("Music production", "Legal"));
    }
}
