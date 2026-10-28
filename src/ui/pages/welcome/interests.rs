//! The match card's last screen: the kinds of project and topics someone's
//! into, and a few lines about them (`user_interests`, `users.bio`), which
//! also rank Discover for them (see `api::posts::recommended_posts`).

use dioxus::prelude::*;

use super::{
    Draft,
    steps::{Chip, Chips},
};
use crate::{
    models::{
        post::{PostInput, PostKind},
        user::ProfileInput,
    },
    ui::components::TagField,
};

#[component]
pub(super) fn Interests(draft: Draft) -> Element {
    let mut kinds = draft.kinds;
    let mut bio = draft.bio;
    let picked = kinds.read().clone();
    rsx! {
        Chips { legend: "What kinds of projects?",
            for kind in PostKind::OFFERED {
                Chip { key: "{kind.slug()}", label: kind.label(), on: picked.contains(&kind),
                    onclick: move |_| {
                        let mut picked = kinds.write();
                        match picked.iter().position(|k| *k == kind) {
                            Some(i) => {
                                picked.remove(i);
                            }
                            None => picked.push(kind),
                        }
                    },
                }
            }
        }

        TagField {
            id: "welcome-tags",
            label: "Interests",
            placeholder: "Rust, Climate, Indie games…",
            hint: format!(
                "Topics and skills you're into, up to {}. Press Enter or type a comma after each.",
                PostInput::MAX_TAGS,
            ),
            tags: draft.tags,
            draft: draft.tag_draft,
        }

        label { r#for: "welcome-bio", "About you" }
        textarea {
            id: "welcome-bio",
            name: "bio",
            rows: "4",
            placeholder: "I'm building… I need someone who… The best thing I've made is…",
            maxlength: "{ProfileInput::MAX_BIO}",
            "aria-describedby": "welcome-bio-hint",
            value: "{bio}",
            oninput: move |evt| bio.set(evt.value()),
        }
        p { id: "welcome-bio-hint", class: "form-hint", "Shown on your profile." }
    }
}
