//! A list of short tags typed one at a time, shown as chips: a post's
//! "Looking for", and the interests on `/welcome`. Both share a post's
//! limits (`PostInput::MAX_TAGS`, `MAX_TAG`).

use dioxus::prelude::*;

use crate::models::post::PostInput;

/// Tags as chips, plus a box for the next one: Enter or a comma adds it,
/// Backspace in the empty box takes the last one back. `draft` is the tag
/// still being typed; forms run `finish_tag_draft` on submit to count it.
#[component]
pub fn TagField(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    hint: String,
    tags: Signal<Vec<String>>,
    draft: Signal<String>,
) -> Element {
    let mut error = use_signal(|| None::<String>);
    let mut draft = draft;
    let mut tags = tags;
    let hint_id = format!("{id}-hint");

    rsx! {
        label { r#for: id, "{label}" }
        div { class: "tag-field",
            ul { class: "tags",
                for (i, tag) in tags.read().iter().enumerate() {
                    li { class: "tag", key: "{tag}",
                        "{tag}"
                        button {
                            class: "tag-remove",
                            r#type: "button",
                            "aria-label": "Remove {tag}",
                            onclick: move |_| {
                                tags.write().remove(i);
                                error.set(None);
                            },
                            "×"
                        }
                    }
                }
            }
            input {
                id,
                placeholder: if tags.read().is_empty() { placeholder } else { "" },
                "aria-describedby": "{hint_id}",
                value: "{draft}",
                oninput: move |evt| {
                    // Typed or pasted commas finish the tags before them.
                    let value = evt.value();
                    let Some((done, rest)) = value.rsplit_once(',') else {
                        draft.set(value);
                        error.set(None);
                        return;
                    };
                    match add_tags(&mut tags.write(), done) {
                        Ok(()) => {
                            draft.set(rest.to_owned());
                            error.set(None);
                        }
                        Err((err, left)) => {
                            draft.set(format!("{left},{rest}"));
                            error.set(Some(err));
                        }
                    }
                },
                onkeydown: move |evt| match evt.key() {
                    Key::Enter => {
                        // Not a submit: finish the tag instead.
                        evt.prevent_default();
                        error.set(finish_tag_draft(tags, draft).err());
                    }
                    Key::Backspace if draft.read().is_empty() => {
                        tags.write().pop();
                        error.set(None);
                    }
                    _ => {}
                },
            }
        }
        p { id: "{hint_id}", class: "form-hint", "{hint}" }
        if let Some(err) = error() {
            p { class: "form-error", role: "alert", "{err}" }
        }
    }
}

/// Turns what's in the tag box into tags. Whatever doesn't fit stays in the
/// box.
pub fn finish_tag_draft(mut tags: Signal<Vec<String>>, mut draft: Signal<String>) -> Result<(), String> {
    let text = draft.peek().clone();
    match add_tags(&mut tags.write(), &text) {
        Ok(()) => {
            draft.set(String::new());
            Ok(())
        }
        Err((err, left)) => {
            draft.set(left);
            Err(err)
        }
    }
}

/// Adds each comma-separated tag in `text`. Stops at the first that doesn't
/// fit, and returns why along with that tag and the rest, to put back in the
/// box so nothing typed is lost.
fn add_tags(tags: &mut Vec<String>, text: &str) -> Result<(), (String, String)> {
    let mut parts = text.split(',');
    while let Some(part) = parts.next() {
        if let Err(err) = add_tag(tags, part) {
            let left: Vec<&str> = std::iter::once(part).chain(parts).collect();
            return Err((err, left.join(",").trim_start().to_owned()));
        }
    }
    Ok(())
}

/// `PostInput::normalize` would drop blanks and duplicates too; doing it
/// here keeps the chips honest.
fn add_tag(tags: &mut Vec<String>, tag: &str) -> Result<(), String> {
    let tag = tag.trim();
    if tag.is_empty() || tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
        return Ok(());
    }
    if tag.chars().count() > PostInput::MAX_TAG {
        return Err(format!("tags are at most {} characters", PostInput::MAX_TAG));
    }
    if tags.len() >= PostInput::MAX_TAGS {
        return Err(format!("at most {} tags", PostInput::MAX_TAGS));
    }
    tags.push(tag.to_owned());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_tag_skips_blanks_and_duplicates() {
        let mut tags = vec!["Rust".to_owned()];
        add_tag(&mut tags, "  ").unwrap();
        add_tag(&mut tags, " rust ").unwrap();
        add_tag(&mut tags, " Pixel art ").unwrap();
        assert_eq!(tags, ["Rust", "Pixel art"]);
    }

    #[test]
    fn add_tags_keeps_what_does_not_fit() {
        let mut tags: Vec<String> = (1..PostInput::MAX_TAGS).map(|i| format!("tag {i}")).collect();
        let (_, left) = add_tags(&mut tags, "Rust, Audio, Maps").unwrap_err();
        assert_eq!(tags.last().unwrap(), "Rust");
        assert_eq!(left, "Audio, Maps");
    }

    #[test]
    fn add_tag_enforces_the_limits() {
        let mut tags = Vec::new();
        assert!(add_tag(&mut tags, &"x".repeat(PostInput::MAX_TAG + 1)).is_err());
        for i in 0..PostInput::MAX_TAGS {
            add_tag(&mut tags, &format!("tag {i}")).unwrap();
        }
        assert!(add_tag(&mut tags, "one more").is_err());
        assert_eq!(tags.len(), PostInput::MAX_TAGS);
    }
}
