//! Exactly what gets embedded, wrapped in the prompts EmbeddingGemma was
//! trained with. Changing anything here changes the vectors: bump
//! `MODEL_ID` with it.

use sha2::{Digest, Sha256};

use crate::models::post::PostKind;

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

/// One of a person's open posts, as it goes into their profile text.
pub struct OwnPost {
    pub title: String,
    pub looking_for: Vec<String>,
}

/// A person: their bio and what their open posts are about. `None` when
/// there's neither, rather than a vector of their username alone.
pub fn person(bio: Option<&str>, posts: &[OwnPost]) -> Option<String> {
    let bio = bio.map(str::trim).filter(|bio| !bio.is_empty());
    if bio.is_none() && posts.is_empty() {
        return None;
    }
    let mut text = bio.unwrap_or_default().to_owned();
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
        assert_eq!(person(None, &[]), None);
        assert_eq!(person(Some("  "), &[]), None);
        let posts = [OwnPost { title: "Zine".into(), looking_for: vec!["Illustration".into()] }];
        assert_eq!(
            person(Some("I print things."), &posts).unwrap(),
            "title: none | text: I print things. Working on: Zine (looking for Illustration)."
        );
    }

    #[test]
    fn long_bodies_are_clipped_on_a_char_boundary() {
        let body = "é".repeat(MAX_CHARS + 10);
        assert_eq!(clip(&body).chars().count(), MAX_CHARS);
    }
}
