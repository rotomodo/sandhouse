//! A chat, wherever it is: a board's text channel or chat
//! (`pages::board::channel`), or a direct chat between two people
//! (`pages::messages`). Discord style: messages run oldest at the top, in
//! runs by author (the first of a run shows their photo, name and time,
//! the rest are compact lines with the time on hover), a line marks each
//! new day, and the box to write in is pinned along the bottom. While it's
//! open it fetches the latest messages again whenever the gateway says the
//! chat has changed (every few seconds while it can't), and drops any their
//! authors deleted.
//!
//! The page around it says what's only its own (a board channel's header
//! and work items, a direct chat's message request) and gives it a
//! `ChatCtx`: who's in it, and what you may do there. Everything else is
//! here, the same for both:
//!
//! - the messages and what's done to them (`message`): Markdown text with
//!   @mentions marked out, pictures and files, reactions, pins, edits;
//! - the box (`composer`), with files and @mention suggestions
//!   (`mention`), and who else is typing (`typing`);
//! - threads, as in Slack (`thread`): any message can be replied to in a
//!   pane beside the chat; under a message with replies, who replied last
//!   and how many;
//! - its pinned messages (`pins`), searching it (`search`), both listed
//!   alike (`listed`), and a "New" line above your first unread message;
//! - messages that come in while it's open (`Arrivals`) slide in: yours
//!   up from the box, others' in from the side.
//!
//! Times are in the browser's time zone once the page is live; the server
//! doesn't know it, so its render (and the first one in the browser, which
//! must match) use UTC.

mod composer;
mod listed;
mod mention;
mod message;
mod pins;
mod search;
mod thread;
mod typing;

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Offset, TimeDelta, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route,
    cache::{Key as CacheKey, use_cache},
    components::{EmojiPicker, PopoverDialog, popover},
    error_text,
    gateway::use_topic,
};
use api::chats::{chat_messages, open_chat};
use models::{
    channel::{ChannelMessage, ChannelThread, ChatOpen},
    gateway::Topic,
    user::PublicUser,
};

use composer::{Composer, insert_text};
use message::{MessageList, MessageRow};
pub(crate) use pins::PinsButton;
use pins::PinsDialog;
pub(crate) use search::SearchButton;
use search::SearchDialog;
use thread::ThreadPane;
use typing::TypingLine;

/// Messages per page, as the server sends them.
pub(crate) const PAGE_SIZE: i64 = api::channels::PAGE_SIZE;

/// How often an open chat checks for new messages while the gateway isn't
/// saying, in milliseconds.
const POLL_MS: u32 = 3_000;

/// Messages from one person at most this far apart run together under one
/// name.
const RUN_GAP: TimeDelta = TimeDelta::minutes(7);

/// The emoji picker for the message boxes (`composer`), one for the chat's
/// and the open thread's. Not in iOS, whose keyboard has its own.
const COMPOSE_EMOJI: &str = "ch-compose-emoji";

/// Which message box (its id) the emoji picker puts its emoji in: the
/// one whose button opened it.
#[derive(Clone, Copy)]
struct EmojiFor(Signal<Option<&'static str>>);

/// What the reaction picker suggests before you search.
const REACTION_CHOICES: &[&str] = &[
    "👍", "❤️", "😂", "🎉", "😮", "😢", "🙏", "👀", "✅", "🔥", "💯", "🚀", "👏", "🙌", "🤔", "😍", "😅", "🥳", "😎",
    "💪", "👌", "🤝", "💡", "⭐", "👎", "❌", "⚠️", "🎯", "☕", "🍕", "🤯", "😴",
];

/// The reaction picker: one for the chat, for whichever message opened it.
const REACTION_PICKER: &str = "ch-react";

/// The id of the dialog making a work item of a message: the page's own
/// (a board's), which a message's bar opens when there's `onitem`.
pub(crate) const TO_ITEM: &str = "ch-to-item";

/// What scrolls the messages: the list itself (see `channel.css`), or the
/// window should the list not be holding them in. Each script below starts
/// with it.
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

/// Keeps a reader who was at the end there when the screen changes shape
/// (a phone turned): the messages wrap afresh and the list grows or
/// shrinks, but the scroll position stays where it was, and WebKit doesn't
/// correct it. Installed once per page; finds the list afresh each time.
const STAY_AT_END: &str = "if (!window.__chStayAtEnd) {
    window.__chStayAtEnd = true;
    const scroller = () => {
        const list = document.querySelector('.ch-messages');
        return list && (getComputedStyle(list).overflowY === 'auto' ? list : document.scrollingElement);
    };
    let atEnd = true;
    addEventListener('scroll', () => {
        const el = scroller();
        if (el) atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 240;
    }, { capture: true, passive: true });
    addEventListener('resize', () => {
        const el = scroller();
        if (el && atEnd) requestAnimationFrame(() => { el.scrollTop = el.scrollHeight; });
    });
}";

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

/// Puts the page before the oldest message shown above it, keeping your
/// place, and notes whether there's more before that.
async fn prepend_older(
    chat: Uuid,
    mut messages: Signal<Vec<ChannelMessage>>,
    mut has_older: Signal<bool>,
) -> Result<(), String> {
    let Some((before, before_id)) = messages.peek().first().map(|message| (message.created_at, message.id)) else {
        has_older.set(false);
        return Ok(());
    };
    let page = chat_messages(chat, Some(before), Some(before_id)).await.map_err(|err| error_text(&err))?;
    has_older.set(page.len() as i64 == PAGE_SIZE);
    let older: Vec<ChannelMessage> = {
        let shown = messages.peek();
        page.into_iter().rev().filter(|message| !shown.iter().any(|seen| seen.id == message.id)).collect()
    };
    if !older.is_empty() {
        document::eval(NOTE_PLACE);
        messages.write().splice(0..0, older);
    }
    Ok(())
}

/// What came into a list after it was first shown, sent here or by
/// someone else, so its row can slide in: not what the list opened with,
/// nor older pages loaded above it. `Copy`, for rows to hold.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Arrivals {
    /// The newest message's time when the list was first shown (`None`
    /// inside when it was empty); `None` until then.
    since: Signal<Option<Option<DateTime<Utc>>>>,
}

impl Arrivals {
    /// Whether `message` came in while the list was open.
    pub fn fresh(self, message: &ChannelMessage) -> bool {
        matches!(*self.since.read(), Some(since) if since.is_none_or(|since| message.created_at > since))
    }
}

/// Marks where `messages` stood once it's first shown, which is once
/// `ready` says so (a thread loads after its pane opens).
pub(super) fn use_arrivals(messages: Signal<Vec<ChannelMessage>>, ready: ReadSignal<bool>) -> Arrivals {
    let mut since = use_signal(|| None);
    use_effect(move || {
        if ready() && since.peek().is_none() {
            since.set(Some(messages.peek().last().map(|message| message.created_at)));
        }
    });
    Arrivals { since }
}

/// `message` held (touch screens): its bar shows, in place of any other's.
fn hold(mut active: Signal<Option<Uuid>>, message: Uuid) {
    active.set(Some(message));
}

/// Runs `script`, sending it `value`.
fn eval_with(script: &str, value: impl serde::Serialize) {
    let eval = document::eval(script);
    let _ = eval.send(value);
}

/// Where a chat is, for its links.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChatPlace {
    /// A board's channel or chat.
    Board(Uuid),
    /// A direct chat, on no board.
    Direct,
}

/// What the page around a chat tells it: which chat, who's in it and what
/// you may do there. Given as a context (`use_chat`); `Copy`, for rows and
/// closures to hold.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ChatCtx {
    pub channel: Uuid,
    pub place: ChatPlace,
    pub me: Uuid,
    /// Everyone it may name (in reactions, pins, who's typing): a board's
    /// members, or a direct chat's two people.
    pub people: Memo<Vec<PublicUser>>,
    /// Who an @mention reaches: its people (the whole board, for a channel
    /// the whole board sees).
    pub mentionable: Memo<Vec<PublicUser>>,
    /// Whether you may write a message now: not while your message request
    /// waits, in a direct chat.
    pub can_send: Memo<bool>,
    /// Whether you may do more than write: react, pin, attach files, reply
    /// in a thread, say you're typing. Not in a direct chat that's still a
    /// message request.
    pub can_act: Memo<bool>,
    /// Others' messages can be reported (in a direct chat).
    pub reportable: bool,
    /// How many times its pinned messages were opened (`PinsButton`), so
    /// each time fetches afresh.
    pub pins_opened: Signal<u64>,
}

impl ChatCtx {
    /// Someone's name, if they're among its `people`.
    pub fn name_of(self, id: Uuid) -> Option<String> {
        self.people.read().iter().find(|person| person.id == id).map(|person| person.display_name().to_owned())
    }

    /// Its people's usernames, for marking out their @mentions.
    pub fn usernames(self) -> Vec<String> {
        self.people.read().iter().filter_map(|person| person.username.clone()).collect()
    }

    /// The chat's page, or with `thread`, that thread open beside it.
    pub fn route(self, thread: Option<Uuid>) -> Route {
        let channel = self.channel;
        match (self.place, thread) {
            (ChatPlace::Board(id), None) => Route::TextChannel { id, channel },
            (ChatPlace::Board(id), Some(thread)) => Route::ChannelThread { id, channel, thread },
            (ChatPlace::Direct, None) => Route::Thread { id: channel },
            (ChatPlace::Direct, Some(thread)) => Route::DirectThread { id: channel, thread },
        }
    }
}

/// The chat the page gave (`ChatCtx`).
pub(crate) fn use_chat() -> ChatCtx {
    use_context()
}

/// The messages, the box, and a thread open beside them, under the page's
/// own header. `name` is what the chat is called ("#general", "Ana, Ben",
/// "maya"); `start` shows above its first message (told whether there are
/// any); `banner`, above the box
/// (a message request). With `onitem`, a message's bar offers making a work
/// item of it. `stale`: shown from the cache, so fetched again at once.
/// `read_at`: when you'd last read it, for the "New" line. `thread`: one to
/// open beside it from the start (a link to it); `opened_thread`, that
/// thread as it came with the messages, if it did.
#[component]
pub(crate) fn ChatView(
    name: String,
    placeholder: String,
    newest_first: Vec<ChannelMessage>,
    read_at: Option<DateTime<Utc>>,
    #[props(default)] stale: bool,
    thread: Option<Uuid>,
    #[props(default)] opened_thread: Option<ChannelThread>,
    start: Callback<bool, Element>,
    #[props(default)] banner: Option<Element>,
    #[props(default)] onitem: Option<EventHandler<ChannelMessage>>,
) -> Element {
    let chat = use_chat();
    let (id, me) = (chat.channel, chat.me);
    let offset = use_local_offset();
    // Oldest first, as shown.
    let messages = use_signal(|| newest_first.iter().rev().cloned().collect::<Vec<_>>());
    let has_older = use_signal(|| newest_first.len() as i64 == PAGE_SIZE);
    let mut loading_older = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let gone = use_signal(Vec::<Uuid>::new);
    let editing = use_signal(|| None::<Uuid>);
    let list = MessageList { list: messages, gone, editing, error, chat };
    // The message the reaction picker is open for, and the list it's in.
    let mut picking = use_signal(|| None::<(Uuid, MessageList)>);
    // The box the emoji picker is open for.
    let emoji_for = use_context_provider(|| EmojiFor(Signal::new(None)));
    // The message last tapped, whose bar a touch screen shows.
    let mut active = use_signal(|| None::<Uuid>);
    // The thread open beside the chat; a link to another opens that.
    let mut open_thread = use_signal(|| thread);
    // The thread as it came with the messages, for its pane to start on
    // (once: opened again, it fetches).
    let first_thread = use_hook(|| CopyValue::new(if stale { None } else { opened_thread }));
    use_effect(use_reactive!(|thread| {
        if thread.is_some() {
            open_thread.set(thread);
        }
    }));

    use_scroll_follow(messages, me);
    // Shown from the cache, what came while you were away is taken in by
    // the first fetch; only what comes after that slides in.
    let caught_up = use_signal(|| !stale);
    let arrivals = use_arrivals(messages, caught_up.into());
    // A line above the first message from someone else since you last read
    // it, until you write.
    let mut new_since = use_signal(|| if stale { None } else { read_at });
    use_kept_fresh(id, stale, messages, gone, has_older, new_since, caught_up);

    let load_older = move |_| {
        if *loading_older.peek() {
            return;
        }
        loading_older.set(true);
        spawn(async move {
            if let Err(err) = prepend_older(id, messages, has_older).await {
                error.set(Some(err));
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
    // An emoji for a message box goes where its cursor was.
    let put_emoji = move |emoji: Option<String>| {
        popover::hide(COMPOSE_EMOJI);
        let mut target = emoji_for.0;
        if let (Some(emoji), Some(input)) = (emoji, target.take()) {
            insert_text(input, &emoji);
        }
    };
    // From the pinned messages or a search: a reply opens its thread; a
    // message is brought into view, the pages before what's shown loaded
    // until it's among them.
    let jump = move |message: ChannelMessage| {
        if let Some(thread) = message.thread_id {
            open_thread.set(Some(thread));
            return;
        }
        let shown = move || messages.peek().iter().any(|seen| seen.id == message.id);
        let mut go = move || {
            active.set(Some(message.id));
            eval_with(JUMP_TO, format!("ch-msg-{}", message.id));
        };
        if shown() {
            go();
            return;
        }
        if *loading_older.peek() {
            return;
        }
        loading_older.set(true);
        spawn(async move {
            while !shown() && *has_older.peek() {
                if let Err(err) = prepend_older(id, messages, has_older).await {
                    error.set(Some(err));
                    break;
                }
            }
            loading_older.set(false);
            if shown() {
                go();
            } else if error.peek().is_none() {
                error.set(Some("That message is gone.".to_owned()));
            }
        });
    };
    // Closing a thread opened by its link goes back to the chat's own.
    let route = use_route::<Route>();
    let close_thread = move |_| {
        open_thread.set(None);
        if matches!(route, Route::ChannelThread { .. } | Route::DirectThread { .. }) {
            navigator().replace(chat.route(None));
        }
    };

    let offset = offset();
    let today = Utc::now().with_timezone(&offset).date_naive();
    let can_act = (chat.can_act)();
    let shown = messages.read();
    let first_new = new_since()
        .and_then(|since| shown.iter().position(|message| message.created_at > since && message.author.id != me));

    rsx! {
        PinsDialog { offset, onjump: jump }
        SearchDialog { offset, onjump: jump }
        div { class: if open_thread().is_some() { "ch-wrap ch-wrap-thread" } else { "ch-wrap" },
            // A tap anywhere in the chat but on a message closes the bar.
            div { class: "ch", onclick: move |_| active.set(None),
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
                                {start(shown.is_empty())}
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
                                onhold: move |message| hold(active, message),
                                onitem,
                                onthread: can_act.then_some(EventHandler::new(move |message| open_thread.set(Some(message)))),
                                thread_open: open_thread() == Some(message.id),
                                fresh: arrivals.fresh(message),
                            }
                        }
                    }
                }
                {banner}
                TypingLine {}
                Composer {
                    thread: None,
                    input: "ch-input",
                    placeholder,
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
                    name: name.clone(),
                    root,
                    first: first_thread,
                    offset,
                    onpick: move |pick| picking.set(Some(pick)),
                    onitem,
                    onclose: close_thread,
                }
            }
            PopoverDialog { id: REACTION_PICKER, class: "space-dialog", title: "Add a reaction",
                div { class: "form space-form",
                    EmojiPicker { current: None, reset: String::new(), suggested: REACTION_CHOICES, onpick: picked }
                }
            }
            if !cfg!(target_os = "ios") {
                PopoverDialog { id: COMPOSE_EMOJI, class: "space-dialog", title: "Add an emoji",
                    div { class: "form space-form",
                        EmojiPicker { current: None, reset: String::new(), suggested: REACTION_CHOICES, onpick: put_emoji }
                    }
                }
            }
        }
    }
}

/// Keeps a chat's list scrolled: down to the newest message on open and
/// when you send one; someone else's only if you're already at the end.
/// Older ones added above keep your place instead.
fn use_scroll_follow(messages: Signal<Vec<ChannelMessage>>, me: Uuid) {
    // Memos, so each effect only runs when its end of the list changes.
    let newest = use_memo(move || messages.read().last().map(|message| (message.id, message.author.id == me)));
    let oldest = use_memo(move || messages.read().first().map(|message| message.id));
    let mut opened = use_signal(|| false);
    use_hook(|| document::eval(STAY_AT_END));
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
}

/// Fetches chat `id` again when the gateway says it changed (at once when
/// it was shown `stale`, from the cache, then setting `caught_up`), taking
/// in what's new but what was deleted here (`gone`), and keeps its newest
/// page in the cache.
fn use_kept_fresh(
    id: Uuid,
    stale: bool,
    mut messages: Signal<Vec<ChannelMessage>>,
    gone: Signal<Vec<Uuid>>,
    mut has_older: Signal<bool>,
    mut new_since: Signal<Option<DateTime<Utc>>>,
    mut caught_up: Signal<bool>,
) {
    // Shown from the cache: straight away, then when the gateway says.
    // Each fetch is the chat as it opens, so it's read; the first after
    // the cache also says where the "New" line goes.
    let news = use_topic(Topic::Channel(id));
    use_future(move || async move {
        let mut now = stale;
        loop {
            let first = std::mem::take(&mut now);
            if !first {
                news.changed(POLL_MS).await;
            }
            let Ok(ChatOpen { read_at, messages: mut latest, .. }) = open_chat(id, None).await else {
                continue;
            };
            if first {
                new_since.set(read_at);
            }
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
            // With the same render as what it took in, so none of that
            // counts as arriving.
            if !*caught_up.peek() {
                caught_up.set(true);
            }
        }
    });
    // What's shown is what's kept, so coming back shows the latest: only
    // the newest page, as the first load has it, not the scrollback, and
    // no thread (its pane fetches its own).
    let cache = use_cache();
    use_effect(move || {
        let newest_first: Vec<ChannelMessage> =
            messages.read().iter().rev().take(PAGE_SIZE as usize).cloned().collect();
        cache.update::<ChatOpen>(&CacheKey::Channel(id), |kept| {
            kept.messages = newest_first;
            kept.thread = None;
        });
    });
}

/// The browser's offset from UTC, once the page is live; UTC until then.
pub(crate) fn use_local_offset() -> Signal<FixedOffset> {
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
fn starts_run(prev: Option<&ChannelMessage>, message: &ChannelMessage, offset: FixedOffset) -> bool {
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
fn day_label_of(message: &ChannelMessage, offset: FixedOffset, today: NaiveDate) -> String {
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
    // A short page is the whole chat. A full one may not hold every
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
            from_app: false,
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
