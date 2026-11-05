use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use models::{
    event::{EventInput, EventKind, Surface},
    post::Post,
};
use crate::{
    Route,
    components::{
        Avatar, JoinButton,
        icon::{self, Icon},
    },
};

/// How many "Looking for" tags a card shows before "+2"; the post's page
/// has them all.
const CARD_TAGS: usize = 3;

/// A post in a list: who, what, and the way in. The rest (messaging the
/// author, reporting, the board's members, every tag) is on the post's
/// page. The title links there and, stretched over the card (see
/// post_card.css), makes the whole card a link; the links and buttons
/// inside sit above it. With a `surface`, opening it is reported for
/// recommendations to learn from, at `position` in the list.
#[component]
pub fn PostCard(post: Post, surface: Option<Surface>, position: Option<usize>) -> Element {
    let author = post.author.display_name().to_owned();
    let profile = Route::Profile { handle: post.author.handle() };
    let id = post.id;
    let report_open = move |_| {
        let Some(surface) = surface else {
            return;
        };
        let event = EventInput {
            kind: EventKind::Open,
            post_id: Some(id),
            subject_id: None,
            surface,
            position: position.and_then(|position| i16::try_from(position).ok()),
        };
        spawn(async move {
            let _ = api::events::log_events(vec![event]).await;
        });
    };
    let more_tags = post.looking_for.len().saturating_sub(CARD_TAGS);
    let comments = match post.comment_count {
        1 => "1 comment".to_owned(),
        n => format!("{n} comments"),
    };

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
                        span { class: "post-sub post-kind", "{post.kind.label()}" }
                    }
                }
                h2 { class: "post-title",
                    Link { class: "post-link", to: Route::PostPage { id }, onclick: report_open, "{post.title}" }
                }
                p { class: "post-body", "{post.body}" }
                if !post.looking_for.is_empty() {
                    ul { class: "tags", "aria-label": "Looking for",
                        for tag in post.looking_for.iter().take(CARD_TAGS) {
                            li { class: "tag", key: "{tag}", "{tag}" }
                        }
                        if more_tags > 0 {
                            li { class: "tag tag-more", "aria-label": "and {more_tags} more", "+{more_tags}" }
                        }
                    }
                }
            }
            // The board, the comments, and the way in.
            footer { class: "post-foot",
                if let Some(board) = &post.board {
                    Link { class: "post-board", to: Route::BoardPage { id: board.id },
                        Icon { paths: icon::BOARDS, size: 14 }
                        span { class: "post-board-name", "{board.name}" }
                    }
                }
                span { class: "post-count", title: "{comments}", "aria-label": "{comments}",
                    Icon { paths: icon::CHAT, size: 14 }
                    "{post.comment_count}"
                }
                if let Some(board) = &post.board {
                    div { class: "post-join",
                        JoinButton { board_id: board.id, membership: board.membership, pending_count: board.pending_count, join_policy: board.join_policy }
                    }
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
