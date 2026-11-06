//! `/boards/<id>/c/<channel>`: a text channel, Discord style. Messages run
//! oldest at the top, in runs by author: the first of a run shows their
//! photo, name and time, the rest are compact lines with the time on hover.
//! A line marks each new day, and the box to write in is pinned along the
//! bottom. While it's open it fetches the latest messages again whenever the
//! gateway says the channel has changed (every few seconds while it can't),
//! and drops any their authors deleted.
//!
//! Times are in the browser's time zone once the page is live; the server
//! doesn't know it, so its render (and the first one in the browser, which
//! must match) use UTC.
//!
//! The box to write in is `channel_composer`, the thread's too. Pictures
//! show in the message; other files are links to download. Mentions of the
//! board's people are marked out, and a message mentioning you stands out.
//!
//! Threads, as in Slack: any message can be replied to in a thread
//! (`channel_thread`), a pane beside the channel; under a message with
//! replies, who replied last and how many. A message with replies that its
//! author deletes stays, emptied, for its thread.
//!
//! Anyone can pin a message from its bar; the pin in the header lists the
//! channel's pinned messages (`channel_pins`). Your first unread message
//! gets a "New" line above it, and the box says who else is typing
//! (`channel_typing`).
//!
//! Reactions, as in Slack and Discord: hovering a message (tapping it, on a
//! touch screen) shows a bar with a few emoji to react with in one click and
//! a picker for the rest; under the message, each emoji says how many gave
//! it, and clicking one adds yours or takes it back. They show at once, and
//! go back if the server says no.
//!
//! Also home to what the voice channel page (`voice.rs`) shares with it: the
//! header with the channel's ⋯ menu, and the page for a channel that isn't
//! there.

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Offset, TimeDelta, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    channel_composer::{Composer, eval_with},
    channel_dialog::{channel_title, member_name},
    channel_menu::{self, ChannelMenu},
    channel_pins::{PinsButton, PinsDialog},
    channel_thread::ThreadPane,
    channel_to_item::{TO_ITEM, ToWorkItemDialog, can_make_items},
    channel_typing::TypingLine,
    use_board,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Avatar, DownloadLink, EmojiPicker, ErrorLine, LoadError, Loading, PopoverDialog, capitalized,
        icon::{self, Icon},
        markdown::{Mentionable, to_chat_html},
        popover,
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::use_me,
};
use api::{self, channels::PAGE_SIZE};
use models::{
    channel::{Channel, ChannelFile, ChannelKind, ChannelMessage, Reaction, ThreadSummary},
    gateway::Topic,
};

/// How often an open channel checks for new messages while the gateway
/// isn't saying, in milliseconds.
pub(super) const POLL_MS: u32 = 3_000;

/// Messages from one person at most this far apart run together under one
/// name.
const RUN_GAP: TimeDelta = TimeDelta::minutes(7);

/// The most room a picture takes in a message, in pixels: wide, tall.
const IMAGE_BOX: (f64, f64) = (360.0, 280.0);

/// What a message's bar offers to react with in one click.
const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "😂"];

/// What the reaction picker suggests before you search.
const REACTION_CHOICES: &[&str] = &[
    "👍", "❤️", "😂", "🎉", "😮", "😢", "🙏", "👀", "✅", "🔥", "💯", "🚀", "👏", "🙌", "🤔", "😍", "😅", "🥳", "😎",
    "💪", "👌", "🤝", "💡", "⭐", "👎", "❌", "⚠️", "🎯", "☕", "🍕", "🤯", "😴",
];

/// The reaction picker: one for the channel, for whichever message opened it.
const REACTION_PICKER: &str = "ch-react";

/// What scrolls the messages: the list itself on wide screens, the whole
/// page on phones (see `channel.css`). Each script below starts with it.
macro_rules! scroller_js {
    ($body:literal) => {
        concat!(
            "const list = document.querySelector('.ch-messages');",
            "const el = list && (getComputedStyle(list).overflowY === 'auto' ? list : document.scrollingElement);",
            $body
        )
    };
}

/// Down to the newest message, once it's on screen.
const SCROLL_TO_END: &str = scroller_js!("if (el) requestAnimationFrame(() => { el.scrollTop = el.scrollHeight; });");

/// The same, but only for a reader already at (or near) the end: someone
/// else's new message shouldn't pull you out of older ones.
const FOLLOW_END: &str = scroller_js!(
    "if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 240)
        requestAnimationFrame(() => { el.scrollTop = el.scrollHeight; });"
);

/// Notes how far from the end the reader is, before older messages go in
/// above; `KEEP_PLACE` puts them back there once they have.
const NOTE_PLACE: &str = scroller_js!("if (el) list.dataset.fromEnd = el.scrollHeight - el.scrollTop;");

const KEEP_PLACE: &str = scroller_js!(
    "if (el && list.dataset.fromEnd !== undefined) requestAnimationFrame(() => {
        el.scrollTop = el.scrollHeight - Number(list.dataset.fromEnd);
        delete list.dataset.fromEnd;
    });"
);

/// Brings the message whose element id is sent into view.
const JUMP_TO: &str =
    "document.getElementById(await dioxus.recv())?.scrollIntoView({ block: 'center', behavior: 'smooth' });";

/// Focuses the edit box whose id is sent, in view, with the cursor at the
/// end.
const FOCUS_EDIT: &str = "const id = await dioxus.recv();
requestAnimationFrame(() => {
    const el = document.getElementById(id);
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
    el.scrollIntoView({ block: 'nearest' });
});";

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
    // A channel seen before shows at once, from the cache (its latest
    // page), and `ChannelView` fetches it again. When you'd last read it
    // comes first: fetching the messages marks it read.
    let loaded = use_cached(
        (id, channel),
        |(_, channel)| CacheKey::Channel(*channel),
        |_| true,
        |(id, channel)| async move {
            let Some(me) = api::current_user().await.map_err(|err| err.to_string())? else {
                return Err("Sign in to read this channel.".to_owned());
            };
            let read_at = api::channels::channel_read_at(id, channel).await.map_err(|err| error_text(&err))?;
            let messages =
                api::channels::list_channel_messages(id, channel, None, None).await.map_err(|err| error_text(&err))?;
            Ok::<_, String>((me.id, messages, read_at))
        },
    )?;
    let stale = loaded.stale;

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Text) else {
        return rsx! { MissingChannel {} };
    };

    match &loaded.result {
        // Keyed, so moving to another channel starts fresh.
        Some(Ok((me, messages, read_at))) => keyed(rsx! {
            ChannelView { key: "{channel}", channel: found, me: *me, newest_first: messages.clone(), read_at: *read_at, stale, thread }
        }),
        Some(Err(err)) => rsx! {
            ChannelHead { channel: found.clone() }
            div { class: "bw-scroll",
                LoadError { what: format!("load {}", if found.is_chat { "this chat".to_owned() } else { format!("#{}", found.name) }), err }
            }
        },
        None => rsx! {
            ChannelHead { channel: found }
            div { class: "bw-scroll", Loading {} }
        },
    }
}

/// The messages one list shows (the channel's, or a thread's) and what can
/// be done to them, each change showing at once and put back if the server
/// says no. `Copy`, for rows and closures to hold.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MessageList {
    /// Oldest first, as shown.
    pub list: Signal<Vec<ChannelMessage>>,
    /// Deleted here, so a fetch that set off before can't bring one back.
    pub gone: Signal<Vec<Uuid>>,
    /// The message of yours being edited in place.
    pub editing: Signal<Option<Uuid>>,
    /// Where what went wrong shows.
    pub error: Signal<Option<String>>,
    pub board: Uuid,
    pub channel: Uuid,
    pub me: Uuid,
}

impl MessageList {
    /// Puts `message` at the end, unless a fetch brought it in already.
    pub fn add(self, message: ChannelMessage) {
        let mut list = self.list;
        if !list.peek().iter().any(|seen| seen.id == message.id) {
            list.write().push(message);
        }
    }

    fn update(self, message: Uuid, change: impl FnOnce(&mut ChannelMessage)) {
        let mut list = self.list;
        if let Some(found) = list.write().iter_mut().find(|seen| seen.id == message) {
            change(found);
        }
    }

    fn failed(self, err: String) {
        let mut error = self.error;
        error.set(Some(capitalized(&err)));
    }

    /// Adds your `emoji` to `message` (`on`), or takes it back.
    pub fn react(self, message: Uuid, emoji: String, on: bool) {
        let me = self.me;
        if on {
            let room = self.list.peek().iter().find(|seen| seen.id == message).map(|seen| seen.check_reaction(&emoji));
            if let Some(Err(err)) = room {
                return self.failed(err);
            }
        }
        self.update(message, |found| found.set_reaction(&emoji, me, on));
        spawn(async move {
            let (board, channel) = (self.board, self.channel);
            let done = if on {
                api::channels::add_channel_reaction(board, channel, message, emoji.clone()).await
            } else {
                api::channels::remove_channel_reaction(board, channel, message, emoji.clone()).await
            };
            if let Err(err) = done {
                self.update(message, |found| found.set_reaction(&emoji, me, !on));
                self.failed(error_text(&err));
            }
        });
    }

    /// Pins `message` to the channel (`on`), or takes it off.
    pub fn pin(self, message: Uuid, on: bool) {
        let me = self.me;
        let before =
            self.list.peek().iter().find(|seen| seen.id == message).map(|seen| (seen.pinned_at, seen.pinned_by));
        self.update(message, |found| {
            found.pinned_at = on.then(Utc::now);
            found.pinned_by = on.then_some(me);
        });
        spawn(async move {
            if let Err(err) = api::channels::pin_channel_message(self.board, self.channel, message, on).await {
                if let Some((at, by)) = before {
                    self.update(message, |found| {
                        found.pinned_at = at;
                        found.pinned_by = by;
                    });
                }
                self.failed(error_text(&err));
            }
        });
    }

    /// Whether you gave `emoji` to `message`.
    pub fn reacted(self, message: Uuid, emoji: &str) -> bool {
        self.list.peek().iter().find(|seen| seen.id == message).is_some_and(|seen| reacted(seen, emoji, self.me))
    }

    /// Makes `body` the text of `message`, one of yours.
    pub fn save_edit(self, message: Uuid, body: String) {
        let mut editing = self.editing;
        editing.set(None);
        let before = self.list.peek().iter().find(|seen| seen.id == message).cloned();
        let Some(before) = before.filter(|before| before.body != body) else {
            return;
        };
        if let Err(err) = ChannelMessage::validate(&body, before.files.len()) {
            return self.failed(err);
        }
        self.update(message, |found| {
            found.body = body.clone();
            found.edited_at = Some(Utc::now());
        });
        spawn(async move {
            if let Err(err) = api::channels::edit_channel_message(self.board, self.channel, message, body).await {
                self.update(message, |found| *found = before);
                self.failed(error_text(&err));
            }
        });
    }

    /// Edits your last message here, if there is one.
    pub fn edit_last(self) {
        let me = self.me;
        let last = self.list.peek().iter().rev().find(|seen| seen.author.id == me && !seen.deleted).map(|seen| seen.id);
        if last.is_some() {
            let mut editing = self.editing;
            editing.set(last);
        }
    }

    /// `message` was deleted: gone, or with replies, left in its place
    /// emptied, as the server does.
    pub fn deleted(self, message: Uuid) {
        let (mut list, mut gone) = (self.list, self.gone);
        let keeps = list.peek().iter().any(|seen| seen.id == message && seen.thread.is_some());
        if keeps {
            self.update(message, |found| {
                found.body.clear();
                found.files.clear();
                found.reactions.clear();
                found.edited_at = None;
                found.deleted = true;
            });
        } else {
            gone.write().push(message);
            list.write().retain(|seen| seen.id != message);
        }
    }
}

/// `stale`: shown from the cache, so fetched again at once. `read_at`: when
/// you'd last read it, for the "New" line (from the cache, asked again).
/// `thread`: one to open beside it from the start (a link to it).
#[component]
fn ChannelView(
    channel: Channel,
    me: Uuid,
    newest_first: Vec<ChannelMessage>,
    read_at: Option<DateTime<Utc>>,
    stale: bool,
    thread: Option<Uuid>,
) -> Element {
    let ctx = use_board();
    let (board, id) = (super::board_of(&channel), channel.id);
    let offset = use_local_offset();
    // Oldest first, as shown.
    let mut messages = use_signal(|| newest_first.iter().rev().cloned().collect::<Vec<_>>());
    let mut has_older = use_signal(|| newest_first.len() as i64 == PAGE_SIZE);
    let mut loading_older = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let gone = use_signal(Vec::<Uuid>::new);
    let editing = use_signal(|| None::<Uuid>);
    let list = MessageList { list: messages, gone, editing, error, board, channel: id, me };
    // The message the reaction picker is open for, and the list it's in.
    let mut picking = use_signal(|| None::<(Uuid, MessageList)>);
    // The message last tapped, whose bar a touch screen shows.
    let mut active = use_signal(|| None::<Uuid>);
    // The message the work item dialog is open for, and how many times
    // it's been opened.
    let mut to_item = use_signal(|| (0u64, None::<ChannelMessage>));
    let make_item = move |message: ChannelMessage| {
        to_item.with_mut(|(opened, shown)| {
            *opened += 1;
            *shown = Some(message);
        });
    };
    // The thread open beside the channel; a link to another opens that.
    let mut open_thread = use_signal(|| thread);
    use_effect(use_reactive!(|thread| {
        if thread.is_some() {
            open_thread.set(thread);
        }
    }));

    // Down to the newest message on open and when you send one; someone
    // else's only if you're already at the end. Older ones added above keep
    // your place instead. Memos, so each effect only runs when its end of
    // the list changes.
    let newest = use_memo(move || messages.read().last().map(|message| (message.id, message.author.id == me)));
    let oldest = use_memo(move || messages.read().first().map(|message| message.id));
    let mut opened = use_signal(|| false);
    use_effect(move || {
        let mine = newest().is_some_and(|(_, mine)| mine);
        if mine || !*opened.peek() {
            opened.set(true);
            document::eval(SCROLL_TO_END);
        } else {
            document::eval(FOLLOW_END);
        }
    });
    use_effect(move || {
        let _ = oldest();
        document::eval(KEEP_PLACE);
    });

    // A line above the first message from someone else since you last read
    // it, until you write.
    let mut new_since = use_signal(|| if stale { None } else { read_at });

    // Shown from the cache: straight away, then when the gateway says.
    let news = use_topic(Topic::Channel(id));
    use_future(move || async move {
        if stale {
            new_since.set(api::channels::channel_read_at(board, id).await.ok().flatten());
        }
        let mut now = stale;
        loop {
            if !std::mem::take(&mut now) {
                news.changed(POLL_MS).await;
            }
            let Ok(mut latest) = api::channels::list_channel_messages(board, id, None, None).await else {
                continue;
            };
            latest.retain(|message| !gone.peek().contains(&message.id));
            // A whole page, none of it shown: more came in while this was
            // away (from the cache) than a page holds. Start again from
            // it, rather than leave a gap.
            let apart = latest.len() as i64 == PAGE_SIZE
                && !latest.iter().any(|fresh| messages.peek().iter().any(|seen| seen.id == fresh.id));
            if apart {
                messages.set(latest.into_iter().rev().collect());
                has_older.set(true);
            } else {
                let merged = merge_latest(&messages.peek(), latest);
                if let Some(merged) = merged {
                    messages.set(merged);
                }
            }
        }
    });
    // What's shown is what's kept, so coming back shows the latest: only
    // the newest page, as the first load has it, not the scrollback.
    let cache = use_cache();
    use_effect(move || {
        let newest_first: Vec<ChannelMessage> =
            messages.read().iter().rev().take(PAGE_SIZE as usize).cloned().collect();
        cache.update::<(Uuid, Vec<ChannelMessage>, Option<DateTime<Utc>>)>(&CacheKey::Channel(id), |kept| {
            kept.1 = newest_first;
        });
    });

    let load_older = move |_| {
        let Some((before, before_id)) = messages.read().first().map(|message| (message.created_at, message.id)) else {
            return;
        };
        loading_older.set(true);
        spawn(async move {
            match api::channels::list_channel_messages(board, id, Some(before), Some(before_id)).await {
                Ok(page) => {
                    has_older.set(page.len() as i64 == PAGE_SIZE);
                    let older: Vec<ChannelMessage> = {
                        let shown = messages.peek();
                        page.into_iter()
                            .rev()
                            .filter(|message| !shown.iter().any(|seen| seen.id == message.id))
                            .collect()
                    };
                    if !older.is_empty() {
                        document::eval(NOTE_PLACE);
                        messages.write().splice(0..0, older);
                    }
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            loading_older.set(false);
        });
    };

    // The picker adds one you haven't given and takes back one you have,
    // as clicking it under the message would.
    let picked = move |emoji: Option<String>| {
        popover::hide(REACTION_PICKER);
        let (Some(emoji), Some((message, list))) = (emoji, picking.take()) else {
            return;
        };
        let mine = list.reacted(message, &emoji);
        list.react(message, emoji, !mine);
    };
    // From the pinned messages: a reply opens its thread; a message is
    // brought into view, if it's loaded.
    let pins_opened = use_signal(|| 0u64);
    let jump = move |message: ChannelMessage| {
        if let Some(thread) = message.thread_id {
            open_thread.set(Some(thread));
        } else if messages.peek().iter().any(|seen| seen.id == message.id) {
            active.set(Some(message.id));
            eval_with(JUMP_TO, format!("ch-msg-{}", message.id));
        } else {
            error.set(Some("That message is further back: show earlier messages to reach it.".to_owned()));
        }
    };
    // Closing a thread opened by its link goes back to the channel's.
    let route = use_route::<Route>();
    let close_thread = move |_| {
        open_thread.set(None);
        if matches!(route, Route::ChannelThread { .. }) {
            navigator().replace(Route::TextChannel { id: board, channel: id });
        }
    };

    let offset = offset();
    let today = Utc::now().with_timezone(&offset).date_naive();
    // A channel by its #name; a chat by who's in it.
    let name = if channel.is_chat { channel_title(ctx, Some(me), &channel) } else { format!("#{}", channel.name) };
    let shown = messages.read();
    let first_new = new_since()
        .and_then(|since| shown.iter().position(|message| message.created_at > since && message.author.id != me));

    rsx! {
        ChannelHead { channel: channel.clone(), pins: rsx! { PinsButton { opened: pins_opened } } }
        PinsDialog { board, channel: id, opened: pins_opened, offset, onjump: jump }
        div { class: if open_thread().is_some() { "ch-wrap ch-wrap-thread" } else { "ch-wrap" },
            div { class: "ch",
                div { class: "ch-messages", role: "log", "aria-label": "Messages in {name}",
                    div { class: "ch-list",
                        if has_older() {
                            button {
                                class: "button button-ghost button-small ch-older",
                                r#type: "button",
                                disabled: loading_older(),
                                onclick: load_older,
                                if loading_older() { "Loading…" } else { "Show earlier messages" }
                            }
                        } else {
                            div { class: "ch-start",
                                span { class: "ch-start-icon", Icon { paths: icon::HASH, size: 32 } }
                                h2 { "Welcome to {name}" }
                                p {
                                    if shown.is_empty() {
                                        "This is the start of the channel. Say something to get it going."
                                    } else {
                                        "This is the start of the channel."
                                    }
                                }
                            }
                        }
                        for (i, message) in shown.iter().enumerate() {
                            MessageRow {
                                key: "{message.id}",
                                new: first_new == Some(i),
                                message: message.clone(),
                                head: starts_run(i.checked_sub(1).map(|prev| &shown[prev]), message, offset),
                                day: starts_day(i.checked_sub(1).map(|prev| &shown[prev]), message, offset)
                                    .then(|| day_label(message.created_at.with_timezone(&offset).date_naive(), today)),
                                offset,
                                list,
                                active: active() == Some(message.id),
                                onpick: move |message| picking.set(Some((message, list))),
                                onselect: move |message| active.set(Some(message)),
                                onitem: make_item,
                                onthread: move |message| open_thread.set(Some(message)),
                                thread_open: open_thread() == Some(message.id),
                            }
                        }
                    }
                }
                TypingLine { board, channel: id }
                Composer {
                    channel: channel.clone(),
                    me,
                    thread: None,
                    input: "ch-input",
                    placeholder: "Message {name}",
                    error,
                    onsent: move |message| {
                        new_since.set(None);
                        list.add(message);
                    },
                    onup: move |_| list.edit_last(),
                    typing: true,
                }
            }
            if let Some(root) = open_thread() {
                ThreadPane {
                    key: "{root}",
                    channel: channel.clone(),
                    me,
                    root,
                    offset,
                    onpick: move |pick| picking.set(Some(pick)),
                    onitem: make_item,
                    onclose: close_thread,
                }
            }
            ToWorkItemDialog { channel: channel.clone(), opened: to_item().0, message: to_item().1 }
            PopoverDialog { id: REACTION_PICKER, class: "space-dialog", title: "Add a reaction",
                div { class: "form space-form",
                    EmojiPicker { current: None, reset: String::new(), suggested: REACTION_CHOICES, onpick: picked }
                }
            }
        }
    }
}

/// A message's text as HTML (`to_chat_html`, marking out mentions of
/// `people`), and if it was `edited` (when, for its tooltip), saying so at
/// the end of its last paragraph.
pub(super) fn body_html(body: &str, edited: Option<&str>, people: Mentionable<'_>) -> String {
    let html = to_chat_html(body, people);
    let Some(edited) = edited else {
        return html;
    };
    let label = format!(r#"<span class="ch-msg-edited" title="Edited {edited}"> (edited)</span>"#);
    match html.trim_end().strip_suffix("</p>") {
        Some(open) => format!("{open}{label}</p>"),
        None => format!("{html}{label}"),
    }
}

/// Whether `user` gave `emoji` to `message`.
fn reacted(message: &ChannelMessage, emoji: &str, user: Uuid) -> bool {
    message.reactions.iter().any(|reaction| reaction.emoji == emoji && reaction.users.contains(&user))
}

/// One message in `list`, with a line above it when it's the first of a
/// day. The first of a run (`head`) shows who wrote it; the rest are
/// compact. Its bar (reactions, pinning it, making a work item of it (`onitem`),
/// replying in a thread, and edit and delete for your own) shows on hover, or while it's `active` on a touch screen,
/// where tapping it is `onselect`. `onpick` hears that the reaction picker
/// was opened for it. `new` puts the "New" line above it. With `onthread`,
/// it can be replied to in a thread,
/// and its replies, if it has any, show under it (`thread_open` while
/// they're open beside the channel); a thread's own rows have none.
#[component]
pub(super) fn MessageRow(
    message: ChannelMessage,
    head: bool,
    day: Option<String>,
    offset: FixedOffset,
    list: MessageList,
    active: bool,
    onpick: EventHandler<Uuid>,
    onselect: EventHandler<Uuid>,
    onitem: EventHandler<ChannelMessage>,
    onthread: Option<EventHandler<Uuid>>,
    #[props(default)] thread_open: bool,
    #[props(default)] new: bool,
) -> Element {
    let ctx = use_board();
    let mut deleting = use_signal(|| false);
    let at = message.created_at.with_timezone(&offset);
    let time = at.format("%H:%M").to_string();
    let full = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let stamp = message.created_at.to_rfc3339();
    let author = message.author.clone();
    let name = author.display_name().to_owned();
    let me = list.me;
    let mine = author.id == me && !message.deleted;
    let editing = list.editing.read().is_some_and(|editing| editing == message.id);
    let edited = message.edited_at.map(|at| at.with_timezone(&offset).format("%A, %B %-d, %Y at %H:%M").to_string());
    let (board, channel, id) = (list.board, list.channel, message.id);

    let delete = move |_| {
        deleting.set(true);
        spawn(async move {
            match api::channels::delete_channel_message(board, channel, id).await {
                Ok(()) => list.deleted(id),
                Err(err) => {
                    list.failed(error_text(&err));
                    deleting.set(false);
                }
            }
        });
    };
    let mut editing_signal = list.editing;
    let can_item = !message.deleted && can_make_items(ctx);

    // Usernames on the board, for its mentions; one of yours lights it up.
    let names: Vec<String> = ctx.board.read().members.iter().filter_map(|member| member.username.clone()).collect();
    let my_name = use_me().and_then(|me| me.username);
    let mentions_me = my_name.as_deref().is_some_and(|mine| {
        ChannelMessage::mentioned(&message.body).iter().any(|name| name.eq_ignore_ascii_case(mine))
    });
    let people = Mentionable { names: &names, me: my_name.as_deref() };
    let mut class = String::from("ch-msg");
    let pinned = message.pinned_at.is_some();
    let pinned_by =
        message.pinned_by.and_then(|by| if by == me { Some("you".to_owned()) } else { member_name(ctx, by) });
    for (on, name) in
        [(head, " ch-msg-head"), (active, " ch-msg-on"), (mentions_me, " ch-msg-me"), (pinned, " ch-msg-pinned")]
    {
        if on {
            class.push_str(name);
        }
    }
    let content = rsx! {
        if pinned {
            p { class: "ch-msg-pin",
                Icon { paths: icon::PIN, size: 12 }
                if let Some(by) = pinned_by.as_deref() { "Pinned by {by}" } else { "Pinned" }
            }
        }
        if message.deleted {
            p { class: "ch-msg-deleted", "This message was deleted." }
        } else if editing {
            EditBox {
                id,
                body: message.body.clone(),
                oncancel: move |_| editing_signal.set(None),
                onsave: move |body| list.save_edit(id, body),
            }
        } else if !message.body.is_empty() {
            div { class: "ch-msg-body markdown", dangerous_inner_html: body_html(&message.body, edited.as_deref(), people) }
        }
        MessageFiles { files: message.files.clone() }
        if !message.reactions.is_empty() {
            div { class: "ch-reactions",
                for reaction in message.reactions.clone() {
                    ReactionChip { key: "{reaction.emoji}", reaction, me, message: id, list }
                }
                button {
                    class: "ch-reaction ch-reaction-add",
                    r#type: "button",
                    title: "Add a reaction",
                    "aria-label": "Add a reaction",
                    "popovertarget": REACTION_PICKER,
                    onclick: move |_| onpick.call(id),
                    Icon { paths: icon::SMILE, size: 16 }
                }
            }
        }
        if let (Some(summary), Some(onthread)) = (message.thread.clone(), onthread) {
            ThreadLink { summary, offset, open: thread_open, onclick: move |_| onthread.call(id) }
        }
    };

    rsx! {
        if let Some(day) = day {
            div { class: "ch-day", role: "separator", "aria-label": "{day}",
                span { "{day}" }
            }
        }
        if new {
            div { class: "ch-new", role: "separator", "aria-label": "New messages",
                span { "New" }
            }
        }
        div {
            class,
            // Rows in the channel (not a thread's) can be jumped to.
            id: if onthread.is_some() { format!("ch-msg-{id}") },
            onclick: move |_| onselect.call(id),
            if head {
                // The name is the link for keyboards and screen readers.
                Link { class: "ch-msg-avatar", to: Route::Profile { handle: author.handle() }, tabindex: "-1", "aria-hidden": "true",
                    Avatar { user_id: author.id, url: author.avatar_url.clone(), size: 36 }
                }
                div { class: "ch-msg-main",
                    div { class: "ch-msg-meta",
                        Link { class: "ch-msg-name", to: Route::Profile { handle: author.handle() }, "{name}" }
                        time { class: "ch-msg-time", datetime: "{stamp}", title: "{full}", "{time}" }
                    }
                    {content}
                }
            } else {
                time { class: "ch-msg-gutter", datetime: "{stamp}", title: "{full}", "{time}" }
                div { class: "ch-msg-main", {content} }
            }
            if !message.deleted || onthread.is_some() {
                div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Message actions",
                    if !message.deleted {
                        for emoji in QUICK_REACTIONS {
                            button {
                                key: "{emoji}",
                                class: "ch-tool ch-tool-emoji",
                                r#type: "button",
                                title: "React with {emoji}",
                                "aria-label": "React with {emoji}",
                                "aria-pressed": reacted(&message, emoji, me),
                                onclick: {
                                    let on = !reacted(&message, emoji, me);
                                    move |_| list.react(id, (*emoji).to_owned(), on)
                                },
                                "{emoji}"
                            }
                        }
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Add a reaction",
                            "aria-label": "Add a reaction",
                            "popovertarget": REACTION_PICKER,
                            onclick: move |_| onpick.call(id),
                            Icon { paths: icon::SMILE, size: 18 }
                        }
                    }
                    if !message.deleted {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: if pinned { "Unpin message" } else { "Pin message" },
                            "aria-label": if pinned { "Unpin message" } else { "Pin message" },
                            "aria-pressed": pinned,
                            onclick: move |_| list.pin(id, !pinned),
                            Icon { paths: icon::PIN, size: 16 }
                        }
                    }
                    if can_item {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Make a work item",
                            "aria-label": "Make a work item",
                            "popovertarget": TO_ITEM,
                            onclick: {
                                let message = message.clone();
                                move |_| onitem.call(message.clone())
                            },
                            Icon { paths: icon::WORK_ITEMS, size: 16 }
                        }
                    }
                    if let Some(onthread) = onthread {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Reply in thread",
                            "aria-label": "Reply in thread",
                            onclick: move |_| onthread.call(id),
                            Icon { paths: icon::CHAT, size: 16 }
                        }
                    }
                    if mine {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Edit message",
                            "aria-label": "Edit message",
                            onclick: move |_| editing_signal.set(Some(id)),
                            Icon { paths: icon::PENCIL, size: 16 }
                        }
                        button {
                            class: "ch-tool ch-tool-delete",
                            r#type: "button",
                            title: "Delete message",
                            "aria-label": "Delete message",
                            disabled: deleting(),
                            onclick: delete,
                            Icon { paths: icon::TRASH, size: 16 }
                        }
                    }
                }
            }
        }
    }
}

/// Under a message with replies: who replied last, how many, and when the
/// last came; opens the thread beside the channel.
#[component]
fn ThreadLink(summary: ThreadSummary, offset: FixedOffset, open: bool, onclick: EventHandler<()>) -> Element {
    let count = if summary.count == 1 { "1 reply".to_owned() } else { format!("{} replies", summary.count) };
    let at = summary.last_at.with_timezone(&offset);
    let last = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let today = Utc::now().with_timezone(&offset).date_naive();
    let day = match day_label(at.date_naive(), today) {
        named if named == "Today" || named == "Yesterday" => named.to_lowercase(),
        date => format!("on {date}"),
    };
    let when = format!("{day} at {}", at.format("%H:%M"));
    rsx! {
        button {
            class: if open { "ch-thread-link ch-thread-link-on" } else { "ch-thread-link" },
            r#type: "button",
            "aria-expanded": open,
            onclick: move |evt| {
                evt.stop_propagation();
                onclick.call(());
            },
            span { class: "ch-thread-faces",
                for person in summary.people.clone() {
                    Avatar { key: "{person.id}", user_id: person.id, url: person.avatar_url.clone(), size: 20 }
                }
            }
            span { class: "ch-thread-count", "{count}" }
            span { class: "ch-thread-last", title: "{last}", "Last reply {when}" }
        }
    }
}

/// The box a message of yours is edited in, in place of its text: Enter
/// saves (`onsave`, the trimmed text), Shift+Enter starts a new line, Esc
/// cancels.
#[component]
fn EditBox(id: Uuid, body: String, oncancel: EventHandler<()>, onsave: EventHandler<String>) -> Element {
    let mut text = use_signal(|| body.clone());
    let save = move || onsave.call(text.peek().trim().to_owned());
    // Its own id: the same message can be edited in the channel and its
    // thread at once.
    let input = format!("ch-edit-{id}");
    use_effect({
        let input = input.clone();
        move || eval_with(FOCUS_EDIT, &input)
    });
    rsx! {
        div { class: "ch-edit",
            textarea {
                id: "{input}",
                class: "ch-input ch-edit-input",
                rows: "1",
                maxlength: "{ChannelMessage::MAX_BODY}",
                "aria-label": "Edit message",
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
                onkeydown: move |evt: KeyboardEvent| {
                    if evt.key() == Key::Escape {
                        evt.prevent_default();
                        oncancel.call(());
                    } else if evt.key() == Key::Enter && !evt.modifiers().contains(Modifiers::SHIFT) && !evt.is_composing() {
                        evt.prevent_default();
                        save();
                    }
                },
            }
            p { class: "ch-edit-hint",
                "Esc to "
                button { class: "ch-edit-link", r#type: "button", onclick: move |_| oncancel.call(()), "cancel" }
                " · Enter to "
                button { class: "ch-edit-link", r#type: "button", onclick: move |_| save(), "save" }
            }
        }
    }
}

/// One emoji under a message: how many gave it, who (on hover), and whether
/// you did; clicking it adds yours or takes it back.
#[component]
fn ReactionChip(reaction: Reaction, me: Uuid, message: Uuid, list: MessageList) -> Element {
    let ctx = use_board();
    let mine = reaction.users.contains(&me);
    let who = reaction.who(Some(me), |id| member_name(ctx, id));
    let count = reaction.users.len();
    let emoji = reaction.emoji.clone();
    rsx! {
        button {
            class: if mine { "ch-reaction ch-reaction-mine" } else { "ch-reaction" },
            r#type: "button",
            title: "{who} reacted with {emoji}",
            "aria-label": "{emoji}, {count}: {who}",
            "aria-pressed": mine,
            onclick: move |_| list.react(message, emoji.clone(), !mine),
            span { class: "ch-reaction-emoji", "{reaction.emoji}" }
            span { class: "ch-reaction-count", "{count}" }
        }
    }
}

/// The files on a message: pictures shown (a click opens the full one),
/// the rest as links to download (`DownloadLink`, which the apps fetch
/// themselves).
#[component]
pub(super) fn MessageFiles(files: Vec<ChannelFile>) -> Element {
    let mut error = use_signal(|| None::<String>);
    if files.is_empty() {
        return rsx! {};
    }
    let onerror = move |err: String| error.set(Some(err));
    rsx! {
        div { class: "ch-files",
            for file in files {
                if file.is_image {
                    DownloadLink {
                        key: "{file.id}",
                        class: "ch-image",
                        href: file.url(),
                        name: file.name.clone(),
                        open: true,
                        title: file.name.clone(),
                        onerror,
                        img {
                            src: file.url(),
                            alt: "{file.name}",
                            loading: "lazy",
                            style: image_box(file.width, file.height),
                        }
                    }
                } else {
                    DownloadLink { key: "{file.id}", class: "ch-file", href: file.url(), name: file.name.clone(), onerror,
                        span { class: "ch-file-icon", Icon { paths: icon::FILE, size: 22 } }
                        span { class: "ch-file-text",
                            span { class: "ch-file-name", "{file.name}" }
                            span { class: "ch-file-size", "{file.size_label()}" }
                        }
                        span { class: "ch-file-get", Icon { paths: icon::DOWNLOAD, size: 16 } }
                    }
                }
            }
        }
        ErrorLine { error: error() }
    }
}

/// The room a picture takes in a message: its own size, shrunk to fit
/// `IMAGE_BOX`, so the list doesn't jump as it loads.
fn image_box(width: Option<i32>, height: Option<i32>) -> String {
    let (Some(width), Some(height)) = (width, height) else {
        return String::new();
    };
    if width <= 0 || height <= 0 {
        return String::new();
    }
    let (max_w, max_h) = IMAGE_BOX;
    let scale = (max_w / width as f64).min(max_h / height as f64).min(1.0);
    let shown = (width as f64 * scale).round().max(1.0);
    format!("width: {shown}px; aspect-ratio: {width} / {height};")
}

/// The bar on top of a channel: its name (a chat's people), how many are
/// in a members-only channel or chat, `pins` (a text channel's), and its ⋯
/// menu (`channel_menu`), if it has anything for you. Also used by
/// `VoiceChannel`.
#[component]
pub(super) fn ChannelHead(channel: Channel, pins: Option<Element>) -> Element {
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
                if count == 1 { "1 member" } else { "{count} members" }
            }
        }
        {pins}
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

/// The browser's offset from UTC, once the page is live; UTC until then.
pub(super) fn use_local_offset() -> Signal<FixedOffset> {
    let mut offset = use_signal(|| Utc.fix());
    use_effect(move || {
        spawn(async move {
            let minutes = document::eval("return -new Date().getTimezoneOffset();").join::<i32>().await;
            if let Some(fixed) = minutes.ok().and_then(|minutes| FixedOffset::east_opt(minutes * 60)) {
                offset.set(fixed);
            }
        });
    });
    offset
}

/// Whether `message` starts a run: a new author, a long enough gap, or a new
/// day.
pub(super) fn starts_run(prev: Option<&ChannelMessage>, message: &ChannelMessage, offset: FixedOffset) -> bool {
    prev.is_none_or(|prev| {
        prev.author.id != message.author.id
            || message.created_at - prev.created_at > RUN_GAP
            || starts_day(Some(prev), message, offset)
    })
}

fn starts_day(prev: Option<&ChannelMessage>, message: &ChannelMessage, offset: FixedOffset) -> bool {
    let day = |at: DateTime<Utc>| at.with_timezone(&offset).date_naive();
    prev.is_none_or(|prev| day(prev.created_at) != day(message.created_at))
}

/// The day `message` was sent on, as the line above it says it.
pub(super) fn day_label_of(message: &ChannelMessage, offset: FixedOffset, today: NaiveDate) -> String {
    day_label(message.created_at.with_timezone(&offset).date_naive(), today)
}

fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        "Today".to_owned()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_owned()
    } else if day.year() == today.year() {
        day.format("%A, %B %-d").to_string()
    } else {
        day.format("%B %-d, %Y").to_string()
    }
}

/// Folds the newest page (`latest`, newest first, as the server sends it)
/// into what's shown (oldest first): adds what's new, takes the page's
/// version of what changed (its reactions), and drops what was deleted from
/// the span the page covers. `None` if nothing changed.
fn merge_latest(shown: &[ChannelMessage], latest: Vec<ChannelMessage>) -> Option<Vec<ChannelMessage>> {
    let (Some(newest), Some(oldest)) = (latest.first(), latest.last()) else {
        return None;
    };
    // A short page is the whole channel. A full one may not hold every
    // message at its oldest timestamp, so that one's left alone. Anything
    // after its newest is yours, sent while it was on its way.
    let whole = (latest.len() as i64) < PAGE_SIZE;
    let (from, to) = (oldest.created_at, newest.created_at);
    let in_latest = |message: &ChannelMessage| latest.iter().any(|fresh| fresh.id == message.id);
    let gone = |message: &ChannelMessage| {
        (whole || message.created_at > from) && message.created_at <= to && !in_latest(message)
    };

    let fresh_of = |message: &ChannelMessage| latest.iter().find(|fresh| fresh.id == message.id);
    let new: Vec<&ChannelMessage> =
        latest.iter().filter(|fresh| !shown.iter().any(|seen| seen.id == fresh.id)).collect();
    let changed = shown.iter().any(|seen| fresh_of(seen).is_some_and(|fresh| fresh != seen));
    if new.is_empty() && !changed && !shown.iter().any(gone) {
        return None;
    }
    let mut merged: Vec<ChannelMessage> = shown
        .iter()
        .filter(|message| !gone(message))
        .map(|message| fresh_of(message).unwrap_or(message).clone())
        .collect();
    merged.extend(new.into_iter().cloned());
    merged.sort_by_key(|message| message.created_at);
    Some(merged)
}

#[cfg(test)]
mod tests {
    use models::user::PublicUser;

    use super::*;

    fn message(id: u128, author: u128, minute: i64) -> ChannelMessage {
        ChannelMessage {
            id: Uuid::from_u128(id),
            channel_id: Uuid::nil(),
            author: PublicUser { id: Uuid::from_u128(author), username: None, avatar_url: None },
            body: String::new(),
            created_at: DateTime::from_timestamp(1_760_000_000 + minute * 60, 0).unwrap(),
            files: Vec::new(),
            reactions: Vec::new(),
            edited_at: None,
            thread_id: None,
            thread: None,
            deleted: false,
            pinned_at: None,
            pinned_by: None,
        }
    }

    fn ids(messages: &[ChannelMessage]) -> Vec<u128> {
        messages.iter().map(|message| message.id.as_u128()).collect()
    }

    #[test]
    fn runs_break_on_author_gap_and_day() {
        let utc = Utc.fix();
        let first = message(1, 1, 0);
        assert!(starts_run(None, &first, utc));
        assert!(!starts_run(Some(&first), &message(2, 1, 7), utc));
        assert!(starts_run(Some(&first), &message(2, 1, 8), utc));
        assert!(starts_run(Some(&first), &message(2, 2, 1), utc));
        // 1_760_000_000 is 08:53 UTC; 16:00 later is the next day there.
        assert!(starts_day(Some(&first), &message(2, 1, 16 * 60), utc));
        assert!(!starts_day(Some(&first), &message(2, 1, 60), utc));
    }

    #[test]
    fn pictures_shrink_to_fit_their_box() {
        assert_eq!(image_box(Some(720), Some(280)), "width: 360px; aspect-ratio: 720 / 280;");
        assert_eq!(image_box(Some(100), Some(560)), "width: 50px; aspect-ratio: 100 / 560;");
        assert_eq!(image_box(Some(64), Some(64)), "width: 64px; aspect-ratio: 64 / 64;");
        assert_eq!(image_box(None, Some(64)), "");
    }

    #[test]
    fn days_are_named_relative_to_today() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 13).unwrap();
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(NaiveDate::from_ymd_opt(2026, 10, 12).unwrap(), today), "Yesterday");
        assert_eq!(day_label(NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(), today), "Thursday, October 1");
        assert_eq!(day_label(NaiveDate::from_ymd_opt(2025, 10, 1).unwrap(), today), "October 1, 2025");
    }

    #[test]
    fn merging_adds_new_and_drops_deleted() {
        let shown = vec![message(1, 1, 0), message(2, 1, 1), message(3, 2, 2)];
        // 2 was deleted; 4 is new.
        let latest = vec![message(4, 2, 3), message(3, 2, 2), message(1, 1, 0)];
        assert_eq!(ids(&merge_latest(&shown, latest).unwrap()), [1, 3, 4]);
        let same = vec![message(3, 2, 2), message(2, 1, 1), message(1, 1, 0)];
        assert!(merge_latest(&shown, same).is_none());
    }

    #[test]
    fn edited_messages_say_so_where_their_text_ends() {
        let none = Mentionable::default();
        assert_eq!(body_html("hi", None, none), "<p>hi</p>\n");
        let label = r#"<span class="ch-msg-edited" title="Edited Monday"> (edited)</span>"#;
        let edited = body_html("one\n\ntwo", Some("Monday"), none);
        assert!(edited.ends_with(&format!("two{label}</p>")), "{edited}");
        let list = body_html("- a", Some("Monday"), none);
        assert!(list.ends_with(&format!("</ul>\n{label}")), "{list}");
    }

    #[test]
    fn merging_takes_new_reactions() {
        let shown = vec![message(1, 1, 0), message(2, 1, 1)];
        let mut liked = message(2, 1, 1);
        liked.set_reaction("👍", Uuid::from_u128(3), true);
        let merged = merge_latest(&shown, vec![liked.clone(), message(1, 1, 0)]).unwrap();
        assert_eq!(merged[1], liked);
        assert!(merge_latest(&merged, vec![liked, message(1, 1, 0)]).is_none());
    }

    #[test]
    fn merging_keeps_what_the_page_doesnt_cover() {
        // 5 was sent after the page left the server.
        let shown = vec![message(1, 1, 0), message(5, 1, 9)];
        let latest = vec![message(1, 1, 0)];
        assert!(merge_latest(&shown, latest).is_none());
        // A full page says nothing about what's before it.
        let mut shown: Vec<ChannelMessage> = (0..=PAGE_SIZE as u128).map(|i| message(i, 1, i as i64)).collect();
        let latest: Vec<ChannelMessage> = (1..=PAGE_SIZE as u128).rev().map(|i| message(i, 1, i as i64)).collect();
        assert!(merge_latest(&shown, latest.clone()).is_none());
        shown.remove(10);
        assert!(merge_latest(&shown, latest).is_some());
    }
}
