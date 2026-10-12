use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use crate::{
    models::post::Post,
    ui::{Route, components::Avatar},
};

#[component]
pub fn PostCard(post: Post) -> Element {
    let author = post.author.display_name().to_owned();
    let profile = Route::Profile { handle: post.author.handle() };

    rsx! {
        article { class: "post",
            if let Some(url) = &post.image_url {
                img { class: "post-image", src: "{url}", alt: "", loading: "lazy" }
            }
            div { class: "post-main",
                header { class: "post-head",
                    // The photo and the name both go to their profile; the
                    // photo is skipped by screen readers, so it's said once.
                    Link { class: "post-author-photo", to: profile.clone(), tabindex: "-1", "aria-hidden": "true",
                        Avatar { user_id: post.author.id, url: post.author.avatar_url.clone(), size: 28 }
                    }
                    div { class: "post-meta",
                        Link { class: "post-author", to: profile, "{author}" }
                        time { class: "post-sub", datetime: "{post.created_at.to_rfc3339()}",
                            "{ago(post.created_at)}"
                        }
                    }
                }
                h2 { class: "post-title", "{post.title}" }
                p { class: "post-body", "{post.body}" }
            }
            footer { class: "post-foot",
                div { class: "post-props",
                    span { class: "prop",
                        span { class: "prop-dot", "aria-hidden": "true" }
                        "{post.kind.label()}"
                    }
                    if !post.looking_for.is_empty() {
                        span { class: "post-wants-label", "Looking for" }
                        ul { class: "tags",
                            for tag in &post.looking_for {
                                li { class: "tag", key: "{tag}", "{tag}" }
                            }
                        }
                    }
                }
                div { class: "post-counts",
                    span { class: if post.liked { "count count-liked" } else { "count" },
                        "♥ {post.like_count}"
                    }
                    span { class: "count", "💬 {post.comment_count}" }
                }
            }
        }
    }
}

/// "5m", "3h", "2d", then the date.
pub fn ago(at: DateTime<Utc>) -> String {
    let secs = (Utc::now() - at).num_seconds().max(0);
    match secs {
        0..60 => "just now".to_owned(),
        60..3_600 => format!("{}m", secs / 60),
        3_600..86_400 => format!("{}h", secs / 3_600),
        86_400..604_800 => format!("{}d", secs / 86_400),
        _ => at.format("%b %-d").to_string(),
    }
}
