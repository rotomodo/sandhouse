//! `/boards/<id>/c/<channel>`: a text channel, or a chat among some of a
//! board's people. The messages, the box and threads are the shared chat
//! (`components::chat`); this page gives it the board's people, its
//! header (with the channel's ⋯ menu), and making a work item of a message
//! (`channel_to_item`).
//!
//! Also home to what the voice channel page (`voice.rs`) shares with it: the
//! header, and the page for a channel that isn't there.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader,
    channel_dialog::channel_title,
    channel_menu::{self, ChannelMenu},
    channel_to_item::{ToWorkItemDialog, can_make_items},
    use_board,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cached},
    components::{
        ErrorLine, LoadError, Loading,
        chat::{ChatCtx, ChatPlace, ChatView, PinsButton, SearchButton},
        icon::{self, Icon},
    },
    error_text, keyed,
    shell::use_me,
};
use models::channel::{self as wire, Channel, ChannelKind, ChannelMessage};

#[component]
pub fn TextChannel(id: Uuid, channel: Uuid) -> Element {
    rsx! { ChannelPage { id, channel, thread: None } }
}

/// A text channel with `thread` open beside it.
#[component]
pub fn ChannelThread(id: Uuid, channel: Uuid, thread: Uuid) -> Element {
    rsx! { ChannelPage { id, channel, thread: Some(thread) } }
}

#[component]
fn ChannelPage(id: Uuid, channel: Uuid, thread: Option<Uuid>) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    // A channel seen before shows at once, from the cache (its latest
    // page), and `ChatView` fetches it again. One request: when you'd last
    // read it, its messages (marking it read) and a linked thread.
    let loaded = use_cached(
        (channel, thread),
        |(channel, _)| CacheKey::Channel(*channel),
        |_| true,
        |(channel, thread)| async move { api::chats::open_chat(channel, thread).await.map_err(|err| error_text(&err)) },
    )?;
    let stale = loaded.stale;

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Text) else {
        return rsx! { MissingChannel {} };
    };

    match (&loaded.result, me) {
        // Keyed, so moving to another channel starts fresh.
        (Some(Ok(opened)), Some(me)) => keyed(rsx! {
            BoardChat {
                key: "{channel}",
                channel: found,
                me,
                newest_first: opened.messages.clone(),
                read_at: opened.read_at,
                opened_thread: opened.thread.clone(),
                stale,
                thread,
            }
        }),
        (Some(Ok(_)), None) => rsx! {
            ChannelHead { channel: found }
            div { class: "bw-scroll", p { "Sign in to read this channel." } }
        },
        (Some(Err(err)), _) => rsx! {
            ChannelHead { channel: found.clone() }
            div { class: "bw-scroll",
                LoadError { what: format!("load {}", if found.is_chat { "this chat".to_owned() } else { format!("#{}", found.name) }), err }
            }
        },
        (None, _) => rsx! {
            ChannelHead { channel: found }
            div { class: "bw-scroll", Loading {} }
        },
    }
}

/// The chat for `channel`, given the board's people. The rest is
/// `ChatView`'s.
#[component]
fn BoardChat(
    channel: Channel,
    me: Uuid,
    newest_first: Vec<ChannelMessage>,
    read_at: Option<DateTime<Utc>>,
    opened_thread: Option<wire::ChannelThread>,
    stale: bool,
    thread: Option<Uuid>,
) -> Element {
    let ctx = use_board();
    use_context_provider(|| chat_of(ctx, &channel, me));
    // The work item dialog: how many times it's been opened, and for which
    // message.
    let mut to_item = use_signal(|| (0u64, None::<ChannelMessage>));
    let make_item = move |message: ChannelMessage| {
        to_item.with_mut(|(opened, shown)| {
            *opened += 1;
            *shown = Some(message);
        });
    };

    // A channel by its #name; a chat by who's in it.
    let name = if channel.is_chat { channel_title(ctx, Some(me), &channel) } else { format!("#{}", channel.name) };
    let start = {
        let name = name.clone();
        let what = if channel.is_chat { "chat" } else { "channel" };
        let paths = if channel.is_chat { icon::PEOPLE } else { icon::HASH };
        move |empty: bool| {
            rsx! {
                span { class: "ch-start-icon", Icon { paths, size: 32 } }
                h2 { "Welcome to {name}" }
                p {
                    if empty {
                        "This is the start of the {what}. Say something to get it going."
                    } else {
                        "This is the start of the {what}."
                    }
                }
            }
        }
    };

    rsx! {
        ChannelHead {
            channel: channel.clone(),
            tools: rsx! {
                SearchButton {}
                PinsButton {}
            },
        }
        ChatView {
            name: name.clone(),
            placeholder: "Message {name}",
            newest_first,
            read_at,
            stale,
            thread,
            opened_thread,
            start,
            onitem: can_make_items(ctx).then_some(EventHandler::new(make_item)),
        }
        ToWorkItemDialog { channel: channel.clone(), opened: to_item().0, message: to_item().1 }
    }
}

/// What the shared chat needs to know of `channel`, on the board `ctx`
/// shows, for `me`: everyone on the board can be named; a members-only
/// channel's members can be mentioned (everyone, in one the whole board
/// sees). Everyone in it may write and do the rest.
fn chat_of(ctx: BoardCtx, channel: &Channel, me: Uuid) -> ChatCtx {
    let board = ctx.board;
    let members = channel.members.clone();
    ChatCtx {
        channel: channel.id,
        place: ChatPlace::Board(ctx.id()),
        me,
        people: Memo::new(move || board.read().members.clone()),
        mentionable: Memo::new(move || {
            let board = board.read();
            let within = |id| members.as_ref().is_none_or(|members| members.contains(&id));
            board.members.iter().filter(|member| within(member.id)).cloned().collect()
        }),
        can_send: Memo::new(|| true),
        can_act: Memo::new(|| true),
        reportable: false,
        pins_opened: Signal::new(0),
    }
}

/// The bar on top of a channel: its name (a chat's people), how many are
/// in a members-only channel or chat, `tools` (a text channel's search and
/// pins), and its ⋯
/// menu (`channel_menu`), if it has anything for you. Also used by
/// `VoiceChannel`.
#[component]
pub(super) fn ChannelHead(channel: Channel, tools: Option<Element>) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let board = ctx.board.read().name.clone();
    let shown = channel_title(ctx, me, &channel);
    let (paths, title) = match channel.kind {
        _ if channel.is_chat => (icon::PEOPLE, shown.clone()),
        ChannelKind::Text => (if channel.members.is_some() { icon::LOCK } else { icon::HASH }, format!("#{shown}")),
        ChannelKind::Voice => (icon::SPEAKER, shown.clone()),
    };
    let count = channel.members.as_ref().map(Vec::len);
    let mut error = use_signal(|| None::<String>);
    let actions = rsx! {
        ErrorLine { error: error(), class: "ch-delete-error", inline: true }
        if let Some(count) = count {
            span { class: "ch-members", title: "Only its members see it",
                Icon { paths: icon::PEOPLE, size: 14 }
                "{count}"
                // Not on phones, for the channel's name's sake.
                span { class: "ch-members-word", if count == 1 { "member" } else { "members" } }
            }
        }
        {tools}
        if channel_menu::has_menu(ctx, &channel) {
            ChannelMenu { channel: channel.clone(), place: "head", align_end: true, onerror: move |err| error.set(Some(err)) }
        }
    };

    rsx! {
        document::Title { "{title} · {board} · SandHouse" }
        PaneHeader { actions,
            Icon { paths, size: 16 }
            span { class: "ch-crumb", "{shown}" }
        }
    }
}

/// For a channel that isn't on this board (any more): deleted, or a link
/// from another board. Also used by `VoiceChannel`.
#[component]
pub(super) fn MissingChannel() -> Element {
    let id = use_board().id();
    rsx! {
        document::Title { "No such channel · SandHouse" }
        PaneHeader { span { "No such channel" } }
        div { class: "bw-scroll",
            div { class: "ch-missing",
                h2 { "No such channel" }
                p { "It may have been deleted, or it belongs to another board." }
                Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
            }
        }
    }
}
