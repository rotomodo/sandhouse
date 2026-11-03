//! Exactly what gets embedded, wrapped in the prompts EmbeddingGemma was
//! trained with. Changing anything here changes the vectors: bump
//! `MODEL_ID` with it.

use sha2::{Digest, Sha256};

use models::post::PostKind;

/// Bodies are cut to this many characters before tokenizing; `MAX_TOKENS`
/// would cut them anyway, this just saves tokenizing the rest.
const MAX_CHARS: usize = 3000;

/// A search typed into the box.
pub fn query(text: &str) -> String {
    format!("task: search result | query: {}", text.trim())
}

/// A document: something to be found.
pub fn document(title: &str, text: &str) -> String {
    let title = title.trim();
    let title = if title.is_empty() { "none" } else { title };
    format!("title: {title} | text: {}", clip(text.trim()))
}

pub fn post(kind: PostKind, title: &str, looking_for: &[String], body: &str) -> String {
    let mut text = format!("{}.", kind.label());
    if !looking_for.is_empty() {
        text.push_str(&format!(" Looking for: {}.", looking_for.join(", ")));
    }
    text.push(' ');
    text.push_str(body);
    document(title, &text)
}

/// A board: its name and what it's for, to find boards like it
/// (`space_order`).
pub fn board(name: &str, description: &str) -> String {
    document(name, description)
}

/// One of a person's open posts, as it goes into their profile text.
pub struct OwnPost {
    pub title: String,
    pub looking_for: Vec<String>,
}

/// What a person's Find people profile says about them, for `person`:
/// what they want to work on, what they're good at, and what they study.
/// Empty without any. Find people ranks by the vector this goes into, and
/// posts look for people by it too (`api::posts::people_for_post`).
pub fn card(works_on: &str, good_at: &str, major: &str) -> String {
    let mut parts = Vec::new();
    for (label, text) in [("Wants to work on", works_on), ("Good at", good_at), ("Studies", major)] {
        let text = text.trim().trim_end_matches('.');
        if !text.is_empty() {
            parts.push(format!("{label}: {text}."));
        }
    }
    parts.join(" ")
}

/// A person: their bio, what they said they're into when they signed up
/// (post kinds and tags), their Find people profile (`card`), and what
/// their open posts are about. `None` when there's none of that, rather than a vector
/// of their username alone.
pub fn person(bio: Option<&str>, kinds: &[PostKind], tags: &[String], card: &str, posts: &[OwnPost]) -> Option<String> {
    let bio = bio.map(str::trim).filter(|bio| !bio.is_empty());
    if bio.is_none() && kinds.is_empty() && tags.is_empty() && card.is_empty() && posts.is_empty() {
        return None;
    }
    let mut text = bio.unwrap_or_default().to_owned();
    if !kinds.is_empty() || !tags.is_empty() {
        let interests: Vec<&str> = kinds.iter().map(|kind| kind.label()).chain(tags.iter().map(String::as_str)).collect();
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&format!("Into: {}.", interests.join(", ")));
    }
    if !card.is_empty() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(card);
    }
    if !posts.is_empty() {
        let projects: Vec<String> = posts
            .iter()
            .map(|p| match p.looking_for.as_slice() {
                [] => p.title.clone(),
                tags => format!("{} (looking for {})", p.title, tags.join(", ")),
            })
            .collect();
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&format!("Working on: {}.", projects.join("; ")));
    }
    // No title: a username says nothing about what someone does.
    Some(document("", &text))
}

/// Identifies a text, to tell whether a stored vector is still its.
pub fn content_hash(text: &str) -> Vec<u8> {
    Sha256::digest(text.as_bytes()).to_vec()
}

fn clip(text: &str) -> &str {
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts() {
        assert_eq!(query(" synth player "), "task: search result | query: synth player");
        assert_eq!(document("", "hi"), "title: none | text: hi");
        assert_eq!(
            post(PostKind::Music, "Band", &["Drums".into(), "Bass".into()], "Garage rock."),
            "title: Band | text: Music. Looking for: Drums, Bass. Garage rock."
        );
    }

    #[test]
    fn people_without_anything_to_say_get_no_vector() {
        assert_eq!(person(None, &[], &[], "", &[]), None);
        assert_eq!(person(Some("  "), &[], &[], "", &[]), None);
        let posts = [OwnPost { title: "Zine".into(), looking_for: vec!["Illustration".into()] }];
        assert_eq!(
            person(Some("I print things."), &[], &[], "", &posts).unwrap(),
            "title: none | text: I print things. Working on: Zine (looking for Illustration)."
        );
    }

    #[test]
    fn interests_go_between_the_bio_and_the_posts() {
        let posts = [OwnPost { title: "Zine".into(), looking_for: vec![] }];
        assert_eq!(
            person(Some("I print things."), &[PostKind::Art, PostKind::Travel], &["Risograph".into()], "", &posts).unwrap(),
            "title: none | text: I print things. Into: Art, Travel, Risograph. Working on: Zine."
        );
        // Interests alone are enough for a vector.
        assert_eq!(person(None, &[PostKind::Music], &[], "", &[]).unwrap(), "title: none | text: Into: Music.");
    }

    #[test]
    fn the_profile_goes_after_interests() {
        let card = card("A budgeting app.", "Design, video editing", " Business ");
        assert_eq!(card, "Wants to work on: A budgeting app. Good at: Design, video editing. Studies: Business.");
        assert_eq!(
            person(None, &[PostKind::Startup], &[], &card, &[]).unwrap(),
            "title: none | text: Into: Startup. Wants to work on: A budgeting app. Good at: Design, video editing. \
             Studies: Business."
        );
        assert_eq!(super::card("", "", " "), "");
    }

    #[test]
    fn long_bodies_are_clipped_on_a_char_boundary() {
        let body = "é".repeat(MAX_CHARS + 10);
        assert_eq!(clip(&body).chars().count(), MAX_CHARS);
    }
}
