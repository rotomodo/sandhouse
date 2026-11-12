//! `/inbox`: what happened on your boards (`models::inbox`), newest first,
//! with channels you have unread messages in on top (those whose
//! notifications you haven't turned down: `models::notify`), and where
//! you were @mentioned among the notices, by when. Join requests and invites can be
//! answered right there. Wide screens open the same list in the side panel
//! (`ui::panels`) instead.
//!
//! Opening it marks everything in it read, so the top bar's dot goes; what
//! was new still looks new until it's opened again.

use chrono::Utc;
use dioxus::prelude::*;

use crate::{
    Route,
    components::{
        Avatar, BoardTile, ErrorLine, Footer, LoadError, Loading, Mutation, RequireSignIn, ScreenBar, TopBar, ago,
        icon::{self, Icon},
    },
    error_text,
    local_time::when,
    panels::use_panels,
    shell::{use_enter_board, use_my_boards},
};
use models::inbox::{BusyChannel, InboxFeed, Mention, Notice, NoticeKind};

#[component]
pub fn InboxPage() -> Element {
    rsx! {
        document::Title { "Inbox · SandHouse" }
        TopBar {}
        // Phones: instead of the top bar, back to wherever you came from.
        ScreenBar { title: "Inbox", fallback: use_my_boards().main_screen() }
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
        Some(Ok(feed))
            if feed.notices.is_empty()
                && feed.comments.is_empty()
                && feed.channels.is_empty()
                && feed.mentions.is_empty() =>
        {
            rsx! {
            div { class: "inbox-empty",
                span { class: "inbox-empty-icon", Icon { paths: icon::INBOX, size: 24 } }
                p { "No notifications yet." }
            }
            }
        }
        Some(Ok(InboxFeed { notices, channels, mentions, comments })) => rsx! {
            ul { class: "inbox-list",
                for channel in channels.clone() {
                    BusyChannelRow { key: "{channel.channel_id}", channel }
                }
                for entry in by_time(&[notices.as_slice(), comments.as_slice()].concat(), mentions) {
                    match entry {
                        Entry::Notice(notice) => rsx! { NoticeRow { key: "{notice.id}", notice, error, on_change } },
                        Entry::Mention(mention) => rsx! { MentionRow { key: "{mention.message_id}", mention } },
                    }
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

/// A notice or a mention, in the one list.
enum Entry {
    Notice(Notice),
    Mention(Mention),
}

/// Notices and mentions together, newest first.
fn by_time(notices: &[Notice], mentions: &[Mention]) -> Vec<Entry> {
    let mut entries: Vec<(chrono::DateTime<Utc>, Entry)> = notices
        .iter()
        .map(|notice| (notice.created_at, Entry::Notice(notice.clone())))
        .chain(mentions.iter().map(|mention| (mention.created_at, Entry::Mention(mention.clone()))))
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries.into_iter().map(|(_, entry)| entry).collect()
}

/// Someone @mentioned you, or replied in a thread you're in: who, where,
/// and what they said. One in a thread opens it.
#[component]
fn MentionRow(mention: Mention) -> Element {
    let place = match (mention.is_chat, mention.channel_name.as_str()) {
        (true, "") => "a chat".to_owned(),
        (true, name) => name.to_owned(),
        (false, name) => format!("#{name}"),
    };
    let text: String = mention.body.split_whitespace().collect::<Vec<_>>().join(" ");
    let (board, channel) = (mention.board_id, mention.channel_id);
    let to = match mention.thread_id {
        Some(thread) => Route::ChannelThread { id: board, channel, thread },
        None => Route::TextChannel { id: board, channel },
    };
    let did = match (mention.reply, mention.thread_id.is_some()) {
        (true, _) => " replied to a thread in ",
        (false, true) => " mentioned you in a thread in ",
        (false, false) => " mentioned you in ",
    };
    rsx! {
        li { class: if mention.read { "inbox-row" } else { "inbox-row inbox-row-new" },
            Link { class: "inbox-row-link", to,
                span { class: "inbox-icon", Avatar { user_id: mention.author.id, url: mention.author.avatar_url.clone(), size: 36 } }
                span { class: "inbox-text",
                    span { class: "inbox-line",
                        strong { "{mention.author.display_name()}" }
                        "{did}"
                        strong { "{place}" }
                    }
                    span { class: "inbox-quote", "{text}" }
                    span { class: "inbox-meta", "{mention.board_name} · {ago(mention.created_at)}" }
                }
            }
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
    let enter = use_enter_board();
    // Busy on its own; its errors show atop the list.
    let answering = Mutation { busy: use_signal(|| false), error };
    let busy = answering.busy;
    let board = notice.board_id;
    let actor = notice.actor.clone();
    let who = actor.as_ref().map_or("Someone".to_owned(), |user| user.display_name().to_owned());
    let actor_id = actor.as_ref().map(|user| user.id);

    let (to, line) = match notice.kind {
        NoticeKind::JoinRequest => (
            Route::BoardPage { id: board },
            rsx! {
                strong { "{who}" }
                " asked to join "
                strong { "{notice.board_name}" }
            },
        ),
        NoticeKind::MemberJoined => (
            Route::BoardPage { id: board },
            rsx! {
                strong { "{who}" }
                " joined "
                strong { "{notice.board_name}" }
            },
        ),
        NoticeKind::BoardInvite => (
            Route::BoardPage { id: board },
            rsx! {
                strong { "{who}" }
                " invited you to "
                strong { "{notice.board_name}" }
            },
        ),
        NoticeKind::WorkItem => {
            let (number, title) = notice.work_item.clone().unwrap_or((0, String::new()));
            (
                Route::WorkItemPage { id: board, number },
                rsx! {
                    strong { "{who}" }
                    " added "
                    strong { "#{number} {title}" }
                    " on "
                    strong { "{notice.board_name}" }
                },
            )
        }
        NoticeKind::WorkItemComment => {
            let (number, title) = notice.work_item.clone().unwrap_or((0, String::new()));
            let said: String =
                notice.comment.as_deref().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            (
                Route::WorkItemPage { id: board, number },
                rsx! {
                    strong { "{who}" }
                    " commented on "
                    strong { "#{number} {title}" }
                    " on "
                    strong { "{notice.board_name}" }
                    if !said.is_empty() {
                        span { class: "inbox-quote", ": {said}" }
                    }
                },
            )
        }
        NoticeKind::Meeting => {
            let (title, at) = meeting_of(&notice);
            (
                Route::MeetingsPage { id: board },
                rsx! {
                    strong { "{who}" }
                    " scheduled "
                    strong { "{title}" }
                    " on "
                    strong { "{notice.board_name}" }
                    if let Some(at) = at {
                        " for {when(at, Utc::now())}"
                    }
                },
            )
        }
        NoticeKind::MeetingSoon => {
            let (title, at) = meeting_of(&notice);
            // Straight to its voice channel, if it has one.
            let to = match notice.meeting.as_ref().and_then(|meeting| meeting.channel_id) {
                Some(channel) => Route::VoiceChannel { id: board, channel },
                None => Route::MeetingsPage { id: board },
            };
            (
                to,
                rsx! {
                    strong { "{title}" }
                    " on "
                    strong { "{notice.board_name}" }
                    if let Some(at) = at {
                        " starts {when(at, Utc::now())}"
                    } else {
                        " starts soon"
                    }
                },
            )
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
            on_change.call(());
            if kind == NoticeKind::BoardInvite && accept {
                // On it now: to the board (and the switcher's list).
                enter.enter(board);
            } else {
                // A request answered: the switcher's counts change.
                boards.refresh();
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
