use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use crate::{
    api,
    models::{
        event::{EventInput, EventKind, Surface},
        post::Post,
        safety::ReportTarget,
    },
    ui::{
        Route,
        components::{
            Avatar, JoinButton, ReportButton,
            icon::{self, Icon},
        },
    },
};

/// A post in a list. The title links to the post's page and, stretched
/// over the card (see post_card.css), makes the whole card a link; the
/// links and buttons inside sit above it. With a `surface`, opening it is
/// reported for recommendations to learn from, at `position` in the list.
#[component]
pub fn PostCard(post: Post, surface: Option<Surface>, position: Option<usize>) -> Element {
    let author = post.author.display_name().to_owned();
    let profile = Route::Profile { handle: post.author.handle() };
    let message = Route::NewMessage { handle: post.author.handle(), about: String::new() };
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
                h2 { class: "post-title",
                    Link { class: "post-link", to: Route::PostPage { id }, onclick: report_open, "{post.title}" }
                }
                p { class: "post-body", "{post.body}" }
            }
            // The board, with Ask to join, and a message to the author (a
            // message request, unless you're friends). Without a board the
            // message button sits in the footer instead.
            if let Some(board) = &post.board {
                div { class: "post-actions",
                    Link { class: "post-board", to: Route::BoardPage { id: board.id },
                        Icon { paths: icon::BOARDS, size: 16 }
                        span { class: "post-board-name", "{board.name}" }
                        span { class: "post-board-count",
                            if board.member_count == 1 { "1 member" } else { "{board.member_count} members" }
                        }
                    }
                    div { class: "post-actions-buttons",
                        JoinButton { board_id: board.id, membership: board.membership, pending_count: board.pending_count, join_policy: board.join_policy }
                        if !post.mine {
                            MessageLink { to: message.clone(), name: author.clone() }
                        }
                    }
                }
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
                    span { class: if post.liked { "count count-liked" } else { "count" }, title: "Likes",
                        Icon { paths: icon::HEART, size: 14 }
                        "{post.like_count}"
                    }
                    span { class: "count", title: "Comments",
                        Icon { paths: icon::CHAT, size: 14 }
                        "{post.comment_count}"
                    }
                    if post.board.is_none() && !post.mine {
                        MessageLink { to: message, name: author.clone() }
                    }
                }
            }
            if !post.mine {
                div { class: "post-report",
                    ReportButton { kind: ReportTarget::Post, target: post.id }
                }
            }
        }
    }
}

/// Message the author: a first message from their profile's Message
/// button, or straight to your conversation if there is one.
#[component]
fn MessageLink(to: Route, name: String) -> Element {
    rsx! {
        Link { class: "post-message", to, title: "Message {name}", "aria-label": "Message {name}",
            Icon { paths: icon::CHAT, size: 18 }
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
