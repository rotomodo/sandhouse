//! `/inbox`: what happened on your boards (`models::inbox`), newest first,
//! with the channels piling up on top. Join requests and invites can be
//! answered right there. Wide screens open the same list in the side panel
//! (`ui::panels`) instead.
//!
//! Opening it marks everything in it read, so the top bar's dot goes; what
//! was new still looks new until it's opened again.

use chrono::Utc;
use dioxus::prelude::*;

use models::inbox::{BusyChannel, InboxFeed, Notice, NoticeKind};
use crate::{
    Route,
    components::{
        Avatar, BoardTile, ErrorLine, Footer, LoadError, Loading, Mutation, RequireSignIn, ScreenBar, TopBar, ago,
        icon::{self, Icon},
    },
    error_text,
    local_time::when,
    panels::use_panels,
    shell::use_my_boards,
};

#[component]
pub fn InboxPage() -> Element {
    rsx! {
        document::Title { "Inbox · SandHouse" }
        TopBar {}
        // Phones: instead of the top bar, back to Messages, the screen to its
        // left (see `ui::swipes`).
        ScreenBar { title: "Inbox", back: Route::Inbox {}, back_label: "Messages" }
        main { class: "inbox-page",
            h1 { "Inbox" }
            RequireSignIn { InboxFeedView { compact: false } }
        }
        Footer {}
    }
}

/// The inbox's list, on its page or in the side panel (`compact`).
#[component]
pub(crate) fn InboxFeedView(compact: bool) -> Element {
    let mut feed = use_resource(|| async { api::inbox::inbox().await.map_err(|err| error_text(&err)) });
    let error = use_signal(|| None::<String>);
    let panels = use_panels();

    // Seen: mark it read once it's here, and clear the dot.
    use_effect(move || {
        if matches!(&*feed.read(), Some(Ok(_))) {
            spawn(async move {
                if api::inbox::mark_inbox_read().await.is_ok()
                    && let Some(panels) = panels
                {
                    panels.inbox_read();
                }
            });
        }
    });

    let on_change = move |_| {
        feed.restart();
        if let Some(panels) = panels {
            panels.refresh_counts();
        }
    };

    let body = match &*feed.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load your inbox", err } },
        Some(Ok(InboxFeed { notices, channels })) if notices.is_empty() && channels.is_empty() => rsx! {
            div { class: "inbox-empty",
                span { class: "inbox-empty-icon", Icon { paths: icon::INBOX, size: 24 } }
                p { "Nothing yet. Requests to join your boards, invites, new work items, meetings and busy channels show up here." }
            }
        },
        Some(Ok(InboxFeed { notices, channels })) => rsx! {
            ul { class: "inbox-list",
                for channel in channels.clone() {
                    BusyChannelRow { key: "{channel.channel_id}", channel }
                }
                for notice in notices.clone() {
                    NoticeRow { key: "{notice.id}", notice, error, on_change }
                }
            }
        },
    };

    rsx! {
        div { class: if compact { "inbox inbox-compact" } else { "inbox" },
            ErrorLine { error: error(), class: "form-error inbox-error" }
            {body}
        }
    }
}

#[component]
fn BusyChannelRow(channel: BusyChannel) -> Element {
    rsx! {
        li { class: "inbox-row inbox-row-new",
            Link { class: "inbox-row-link", to: Route::TextChannel { id: channel.board_id, channel: channel.channel_id },
                span { class: "inbox-icon", BoardTile { id: channel.board_id, name: channel.board_name.clone(), size: 36 } }
                span { class: "inbox-text",
                    span { class: "inbox-line",
                        strong { "{channel.unread} unread" }
                        " in "
                        // A chat without a name comes as "a chat".
                        strong { if channel.channel_name == "a chat" { "a chat" } else { "#{channel.channel_name}" } }
                    }
                    span { class: "inbox-meta", "{channel.board_name} · latest {ago(channel.latest_at)}" }
                }
            }
        }
    }
}

/// One notice: who did what, where, and when, opening what it's about; a
/// request or invite still waiting on you can be answered here.
/// A meeting notice's title and time.
fn meeting_of(notice: &Notice) -> (String, Option<chrono::DateTime<Utc>>) {
    match &notice.meeting {
        Some(meeting) => (meeting.title.clone(), Some(meeting.occurs_at)),
        None => ("a meeting".to_owned(), None),
    }
}

#[component]
fn NoticeRow(notice: Notice, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let boards = use_my_boards();
    // Busy on its own; its errors show atop the list.
    let answering = Mutation { busy: use_signal(|| false), error };
    let busy = answering.busy;
    let board = notice.board_id;
    let actor = notice.actor.clone();
    let who = actor.as_ref().map_or("Someone".to_owned(), |user| user.display_name().to_owned());
    let actor_id = actor.as_ref().map(|user| user.id);

    let (to, line) = match notice.kind {
        NoticeKind::JoinRequest => (Route::BoardPage { id: board }, rsx! {
            strong { "{who}" }
            " asked to join "
            strong { "{notice.board_name}" }
        }),
        NoticeKind::MemberJoined => (Route::BoardPage { id: board }, rsx! {
            strong { "{who}" }
            " joined "
            strong { "{notice.board_name}" }
        }),
        NoticeKind::BoardInvite => (Route::BoardPage { id: board }, rsx! {
            strong { "{who}" }
            " invited you to "
            strong { "{notice.board_name}" }
        }),
        NoticeKind::WorkItem => {
            let (number, title) = notice.work_item.clone().unwrap_or((0, String::new()));
            (Route::WorkItemPage { id: board, number }, rsx! {
                strong { "{who}" }
                " added "
                strong { "#{number} {title}" }
                " on "
                strong { "{notice.board_name}" }
            })
        }
        NoticeKind::Meeting => {
            let (title, at) = meeting_of(&notice);
            (Route::MeetingsPage { id: board }, rsx! {
                strong { "{who}" }
                " scheduled "
                strong { "{title}" }
                " on "
                strong { "{notice.board_name}" }
                if let Some(at) = at {
                    " for {when(at, Utc::now())}"
                }
            })
        }
        NoticeKind::MeetingSoon => {
            let (title, at) = meeting_of(&notice);
            // Straight to its voice channel, if it has one.
            let to = match notice.meeting.as_ref().and_then(|meeting| meeting.channel_id) {
                Some(channel) => Route::VoiceChannel { id: board, channel },
                None => Route::MeetingsPage { id: board },
            };
            (to, rsx! {
                strong { "{title}" }
                " on "
                strong { "{notice.board_name}" }
                if let Some(at) = at {
                    " starts {when(at, Utc::now())}"
                } else {
                    " starts soon"
                }
            })
        }
    };

    // Accept or decline: a request to your board, or an invite to theirs.
    let answer = move |accept: bool| {
        let kind = notice.kind;
        let call = async move {
            match (kind, accept, actor_id) {
                (NoticeKind::JoinRequest, true, Some(member)) => api::boards::accept_member(board, member).await,
                (NoticeKind::JoinRequest, false, Some(member)) => api::boards::decline_member(board, member).await,
                (NoticeKind::BoardInvite, true, _) => api::boards::accept_invite(board).await,
                (NoticeKind::BoardInvite, false, _) => api::boards::decline_invite(board).await,
                _ => Ok(()),
            }
        };
        answering.run(call, move |()| {
            // A board joined, or a request answered: the rail's tiles and
            // counts change.
            boards.refresh();
            on_change.call(());
            if kind == NoticeKind::BoardInvite && accept {
                navigator().push(Route::BoardPage { id: board });
            }
        });
    };
    let answerable = notice.pending && matches!(notice.kind, NoticeKind::JoinRequest | NoticeKind::BoardInvite);

    rsx! {
        li { class: if notice.read { "inbox-row" } else { "inbox-row inbox-row-new" },
            Link { class: "inbox-row-link", to,
                span { class: "inbox-icon",
                    if let Some(user) = &actor {
                        Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 36 }
                    } else {
                        BoardTile { id: board, name: notice.board_name.clone(), size: 36 }
                    }
                }
                span { class: "inbox-text",
                    span { class: "inbox-line", {line} }
                    span { class: "inbox-meta", "{ago(notice.created_at)}" }
                }
            }
            if answerable {
                div { class: "inbox-actions",
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| answer(true),
                        if notice.kind == NoticeKind::BoardInvite { "Join" } else { "Accept" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| answer(false),
                        "Decline"
                    }
                }
            }
        }
    }
}
