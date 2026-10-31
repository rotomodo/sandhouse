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
//! Also home to what the voice channel page (`voice.rs`) shares with it: the
//! header with the owner's Delete channel, and the page for a channel that
//! isn't there.

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Offset, TimeDelta, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    channel_dialog::{self, PeopleFor, channel_title},
    use_board,
};
use api::{self, channels::PAGE_SIZE};
use models::{
    board::Permission,
    channel::{Channel, ChannelKind, ChannelMessage},
    gateway::Topic,
};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine, LoadError, Loading, Mutation,
        icon::{self, Icon},
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::use_me,
    voice::use_voice,
};

/// How often an open channel checks for new messages while the gateway
/// isn't saying, in milliseconds.
const POLL_MS: u32 = 3_000;

/// Messages from one person at most this far apart run together under one
/// name.
const RUN_GAP: TimeDelta = TimeDelta::minutes(7);

/// A paper plane: send.
const SEND: &[&str] = &["M16.5 3.5 3.5 8.5l5.5 2.5 2.5 5.5Z", "M16.5 3.5 9 11"];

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

/// Grows the message box with what's in it, for browsers without CSS's
/// `field-sizing: content`.
const GROW_INPUT: &str = "const el = document.getElementById('ch-input');
if (el && !CSS.supports('field-sizing', 'content')) {
    el.style.height = 'auto';
    el.style.height = Math.min(el.scrollHeight + 2, 200) + 'px';
}";

#[component]
pub fn TextChannel(id: Uuid, channel: Uuid) -> Element {
    let ctx = use_board();
    let loaded = use_server_future(use_reactive!(|id, channel| async move {
        let Some(me) = api::current_user().await.map_err(|err| err.to_string())? else {
            return Err("Sign in to read this channel.".to_owned());
        };
        let messages = api::channels::list_channel_messages(id, channel, None, None)
            .await
            .map_err(|err| error_text(&err))?;
        Ok::<_, String>((channel, me.id, messages))
    }))?;

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Text) else {
        return rsx! { MissingChannel {} };
    };

    match &*loaded.read() {
        // Keyed, so moving to another channel starts fresh. Until the new
        // channel's messages are in, the last one's are still here.
        Some(Ok((of, me, messages))) if *of == channel => keyed(rsx! {
            ChannelView { key: "{channel}", channel: found, me: *me, newest_first: messages.clone() }
        }),
        Some(Err(err)) => rsx! {
            ChannelHead { channel: found.clone() }
            div { class: "bw-scroll",
                LoadError { what: format!("load {}", if found.is_chat { "this chat".to_owned() } else { format!("#{}", found.name) }), err }
            }
        },
        _ => rsx! {
            ChannelHead { channel: found }
            div { class: "bw-scroll", Loading {} }
        },
    }
}

#[component]
fn ChannelView(channel: Channel, me: Uuid, newest_first: Vec<ChannelMessage>) -> Element {
    let ctx = use_board();
    let (board, id) = (channel.board_id, channel.id);
    let offset = use_local_offset();
    // Oldest first, as shown.
    let mut messages = use_signal(|| newest_first.iter().rev().cloned().collect::<Vec<_>>());
    let mut has_older = use_signal(|| newest_first.len() as i64 == PAGE_SIZE);
    let mut loading_older = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let sending = use_signal(|| false);
    let mut refocus = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    // Before the wasm loads, a submit would reload the page.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    // Messages deleted here, so a check for new ones that set off before
    // the delete can't bring one back.
    let mut gone = use_signal(Vec::<Uuid>::new);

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

    use_effect(move || {
        let _ = draft.read();
        document::eval(GROW_INPUT);
    });
    // Sending disables the box, which drops focus; give it back.
    use_effect(move || {
        if !sending() && *refocus.peek() {
            refocus.set(false);
            document::eval("requestAnimationFrame(() => document.getElementById('ch-input')?.focus())");
        }
    });

    let news = use_topic(Topic::Channel(id));
    use_future(move || async move {
        loop {
            news.changed(POLL_MS).await;
            let Ok(mut latest) = api::channels::list_channel_messages(board, id, None, None).await else {
                continue;
            };
            latest.retain(|message| !gone.peek().contains(&message.id));
            let merged = merge_latest(&messages.peek(), latest);
            if let Some(merged) = merged {
                messages.set(merged);
            }
        }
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
                        page.into_iter().rev().filter(|message| !shown.iter().any(|seen| seen.id == message.id)).collect()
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

    let composing = Mutation { busy: sending, error };
    let mut send = move || {
        let body = draft.read().trim().to_owned();
        if body.is_empty() || sending() {
            return;
        }
        if let Err(err) = ChannelMessage::validate_body(&body) {
            composing.fail(err);
            return;
        }
        refocus.set(true);
        composing.run(api::channels::send_channel_message(board, id, body), move |message| {
            // A check for new ones may have brought it in already.
            if !messages.peek().iter().any(|seen| seen.id == message.id) {
                messages.write().push(message);
            }
            draft.set(String::new());
        });
    };

    let deleted = move |message: Uuid| {
        gone.write().push(message);
        messages.write().retain(|seen| seen.id != message);
    };
    let failed = move |err: String| error.set(Some(err));

    let offset = offset();
    let today = Utc::now().with_timezone(&offset).date_naive();
    // A channel by its #name; a chat by who's in it.
    let name = if channel.is_chat {
        channel_title(ctx, Some(me), &channel)
    } else {
        format!("#{}", channel.name)
    };
    let shown = messages.read();
    let empty = draft.read().trim().is_empty();

    rsx! {
        ChannelHead { channel: channel.clone() }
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
                            message: message.clone(),
                            head: starts_run(i.checked_sub(1).map(|prev| &shown[prev]), message, offset),
                            day: starts_day(i.checked_sub(1).map(|prev| &shown[prev]), message, offset)
                                .then(|| day_label(message.created_at.with_timezone(&offset).date_naive(), today)),
                            mine: message.author.id == me,
                            offset,
                            ondelete: deleted,
                            onerror: failed,
                        }
                    }
                }
            }

            form {
                class: "ch-composer",
                onsubmit: move |evt: FormEvent| {
                    evt.prevent_default();
                    send();
                },
                ErrorLine { error: error(), class: "form-error ch-error" }
                div { class: "ch-box",
                    textarea {
                        id: "ch-input",
                        class: "ch-input",
                        rows: "1",
                        placeholder: "Message {name}",
                        disabled: sending(),
                        maxlength: "{ChannelMessage::MAX_BODY}",
                        "aria-label": "Message {name}",
                        value: "{draft}",
                        oninput: move |evt| draft.set(evt.value()),
                        onkeydown: move |evt: KeyboardEvent| {
                            if evt.key() == Key::Enter && !evt.modifiers().contains(Modifiers::SHIFT) && !evt.is_composing() {
                                evt.prevent_default();
                                send();
                            }
                        },
                    }
                    button {
                        class: "ch-send",
                        r#type: "submit",
                        title: "Send",
                        "aria-label": "Send",
                        disabled: sending() || empty || !hydrated(),
                        Icon { paths: SEND, size: 18 }
                    }
                }
            }
        }
    }
}

/// One message, with a line above it when it's the first of a day. The
/// first of a run (`head`) shows who wrote it; the rest are compact.
#[component]
fn MessageRow(
    message: ChannelMessage,
    head: bool,
    day: Option<String>,
    mine: bool,
    offset: FixedOffset,
    ondelete: EventHandler<Uuid>,
    onerror: EventHandler<String>,
) -> Element {
    let mut deleting = use_signal(|| false);
    let at = message.created_at.with_timezone(&offset);
    let time = at.format("%H:%M").to_string();
    let full = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let stamp = message.created_at.to_rfc3339();
    let author = message.author.clone();
    let name = author.display_name().to_owned();
    let (board, channel, id) = (use_board().id(), message.channel_id, message.id);

    let delete = move |_| {
        deleting.set(true);
        spawn(async move {
            match api::channels::delete_channel_message(board, channel, id).await {
                Ok(()) => ondelete.call(id),
                Err(err) => {
                    onerror.call(error_text(&err));
                    deleting.set(false);
                }
            }
        });
    };

    rsx! {
        if let Some(day) = day {
            div { class: "ch-day", role: "separator", "aria-label": "{day}",
                span { "{day}" }
            }
        }
        div { class: if head { "ch-msg ch-msg-head" } else { "ch-msg" },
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
                    p { class: "ch-msg-body", "{message.body}" }
                }
            } else {
                time { class: "ch-msg-gutter", datetime: "{stamp}", title: "{full}", "{time}" }
                div { class: "ch-msg-main",
                    p { class: "ch-msg-body", "{message.body}" }
                }
            }
            if mine {
                button {
                    class: "ch-msg-delete",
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

/// The bar on top of a channel: its name (a chat's people), and what you
/// may do: for a private channel, choose its members (with the permission
/// adding channels takes) or leave; for a chat, add people or leave; and
/// for the board's owner, Delete channel. Also used by `VoiceChannel`.
#[component]
pub(super) fn ChannelHead(channel: Channel) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let board = ctx.board.read().name.clone();
    let shown = channel_title(ctx, me, &channel);
    let (paths, title) = match channel.kind {
        _ if channel.is_chat => (icon::PEOPLE, shown.clone()),
        ChannelKind::Text => (if channel.members.is_some() { icon::LOCK } else { icon::HASH }, format!("#{shown}")),
        ChannelKind::Voice => (icon::SPEAKER, shown.clone()),
    };
    let can_manage = ctx.can(Permission::Channels);
    let count = channel.members.as_ref().map(Vec::len);
    let (board_id, id) = (channel.board_id, channel.id);
    let mut error = use_signal(|| None::<String>);
    let leave = move |_| {
        spawn(async move {
            match api::channels::leave_channel(board_id, id).await {
                Ok(()) => {
                    ctx.fetch_nav().await;
                    navigator().push(Route::BoardPage { id: board_id });
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
        });
    };
    let actions = rsx! {
        ErrorLine { error: error(), class: "ch-delete-error", inline: true }
        if let Some(count) = count {
            if channel.is_chat {
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    title: "Add people to this chat",
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::AddToChat(channel.clone()))
                    },
                    Icon { paths: icon::PLUS, size: 14 }
                    span { class: "ch-delete-label", "Add people" }
                }
            } else if can_manage {
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    title: "Choose who's in this channel",
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::Members(channel.clone()))
                    },
                    Icon { paths: icon::PEOPLE, size: 14 }
                    span { class: "ch-delete-label", if count == 1 { "1 member" } else { "{count} members" } }
                }
            } else {
                span { class: "ch-members", Icon { paths: icon::PEOPLE, size: 14 } if count == 1 { "1 member" } else { "{count} members" } }
            }
            button { class: "button button-ghost button-small", r#type: "button", onclick: leave, title: "Leave",
                span { class: "ch-delete-label", "Leave" }
            }
        }
        if can_manage && !channel.is_chat {
            DeleteChannel { channel: channel.clone() }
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

/// The owner's Delete channel. It asks first, in place, since it takes the
/// channel's messages with it.
#[component]
fn DeleteChannel(channel: Channel) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let mut confirming = use_signal(|| false);
    let mut asked = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let (board, id) = (channel.board_id, channel.id);
    let label = match channel.kind {
        ChannelKind::Text => format!("#{}", channel.name),
        ChannelKind::Voice => channel.name.clone(),
    };

    let delete = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::channels::delete_channel(board, id).await {
                Ok(()) => {
                    if voice.is_in(id) {
                        voice.leave();
                    }
                    // The side panel drops it, then we leave; both before
                    // this page re-renders as "No such channel".
                    ctx.fetch_nav().await;
                    navigator().push(Route::BoardPage { id: board });
                }
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        div { class: "ch-delete-wrap",
            ErrorLine { error: error(), class: "ch-delete-error", inline: true }
            if confirming() {
                span { class: "ch-delete-ask", "Delete {label}?" }
                button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                    if busy() { "Deleting…" } else { "Delete" }
                }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    disabled: busy(),
                    // The button that was clicked has gone; pick the safe one.
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    onclick: move |_| {
                        confirming.set(false);
                        error.set(None);
                    },
                    "Cancel"
                }
            } else {
                button {
                    class: "button button-ghost button-small ch-delete",
                    r#type: "button",
                    title: "Delete channel",
                    "aria-label": "Delete channel",
                    onclick: move |_| {
                        confirming.set(true);
                        asked.set(true);
                    },
                    // Back from Cancel: focus where it was.
                    onmounted: move |event| async move {
                        if *asked.peek() {
                            let _ = event.set_focus(true).await;
                        }
                    },
                    Icon { paths: icon::TRASH, size: 14 }
                    span { class: "ch-delete-label", "Delete channel" }
                }
            }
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
fn use_local_offset() -> Signal<FixedOffset> {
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
/// into what's shown (oldest first): adds what's new, and drops what was
/// deleted from the span the page covers. `None` if nothing changed.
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
    let gone =
        |message: &ChannelMessage| (whole || message.created_at > from) && message.created_at <= to && !in_latest(message);

    let new: Vec<&ChannelMessage> =
        latest.iter().filter(|fresh| !shown.iter().any(|seen| seen.id == fresh.id)).collect();
    if new.is_empty() && !shown.iter().any(gone) {
        return None;
    }
    let mut merged: Vec<ChannelMessage> = shown.iter().filter(|message| !gone(message)).cloned().collect();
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
