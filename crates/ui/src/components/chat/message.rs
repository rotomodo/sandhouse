//! One message and what's done to it: its text (Markdown, its @mentions
//! marked out), pictures and files, reactions, pins, edits, and its
//! replies' line. Hovering a message (holding it, on a touch screen) shows
//! its bar: a smile to react with (the picker), pin, make a work item,
//! reply, and report, or edit and delete your own; on a touch screen, copy
//! its text too, and holding it again while its bar shows selects its text
//! as the system does. Under the message, each
//! emoji says how many gave it, and clicking one adds yours or takes it
//! back. Each change shows at once, and goes back if the
//! server says no.

use chrono::{FixedOffset, Utc};
use dioxus::{core::Task, prelude::*};
use uuid::Uuid;

use super::{ChatCtx, REACTION_PICKER, TO_ITEM, day_label};
use crate::{
    Route,
    components::{
        Avatar, DownloadLink, EditBox, ErrorLine, IconButton, ReportButton, capitalized,
        icon::{self, Icon},
        markdown::{Mentionable, to_chat_html},
        share::copy_text,
    },
    error_text,
    haptics::{self, Haptic},
    shell::use_me,
};
use models::{
    channel::{ChannelFile, ChannelMessage, Reaction, ThreadSummary},
    safety::ReportTarget,
};

/// The most room a picture takes in a message, in pixels: wide, tall.
const IMAGE_BOX: (f64, f64) = (360.0, 280.0);

/// How long a finger rests on a message before its bar shows, in
/// milliseconds: about iOS's own long press.
const HOLD_MS: u32 = 450;

/// How long Copy text shows its tick, in milliseconds.
const COPIED_MS: u32 = 1_500;

/// The messages one list shows (the chat's, or a thread's) and what can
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
    pub chat: ChatCtx,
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

    /// What `read` says of `message`, if it's here; without subscribing.
    fn peek_at<R>(self, message: Uuid, read: impl FnOnce(&ChannelMessage) -> R) -> Option<R> {
        self.list.peek().iter().find(|seen| seen.id == message).map(read)
    }

    /// Changes `message` here at once (`apply`), then sends `call`; if the
    /// server says no, `undo` puts it back and the error shows.
    fn optimistic(
        self,
        message: Uuid,
        apply: impl FnOnce(&mut ChannelMessage),
        undo: impl FnOnce(&mut ChannelMessage) + 'static,
        call: impl Future<Output = Result<(), HttpError>> + 'static,
    ) {
        self.update(message, apply);
        spawn(async move {
            if let Err(err) = call.await {
                self.update(message, undo);
                self.failed(error_text(&err));
            }
        });
    }

    fn me(self) -> Uuid {
        self.chat.me
    }

    pub(super) fn failed(self, err: String) {
        let mut error = self.error;
        error.set(Some(capitalized(&err)));
    }

    /// Adds your `emoji` to `message` (`on`), or takes it back.
    pub fn react(self, message: Uuid, emoji: String, on: bool) {
        let me = self.me();
        if on && let Some(Err(err)) = self.peek_at(message, |seen| seen.check_reaction(&emoji)) {
            return self.failed(err.0);
        }
        let (channel, sent, undone) = (self.chat.channel, emoji.clone(), emoji.clone());
        let call = async move {
            if on {
                api::chats::add_chat_reaction(channel, message, sent).await
            } else {
                api::chats::remove_chat_reaction(channel, message, sent).await
            }
        };
        self.optimistic(
            message,
            |found| found.set_reaction(&emoji, me, on),
            move |found| found.set_reaction(&undone, me, !on),
            call,
        );
    }

    /// Pins `message` to the chat (`on`), or takes it off.
    pub fn pin(self, message: Uuid, on: bool) {
        let me = self.me();
        let before = self.peek_at(message, |seen| (seen.pinned_at, seen.pinned_by));
        self.optimistic(
            message,
            |found| {
                found.pinned_at = on.then(Utc::now);
                found.pinned_by = on.then_some(me);
            },
            move |found| {
                if let Some((at, by)) = before {
                    found.pinned_at = at;
                    found.pinned_by = by;
                }
            },
            api::chats::pin_chat_message(self.chat.channel, message, on),
        );
    }

    /// Whether you gave `emoji` to `message`.
    pub fn reacted(self, message: Uuid, emoji: &str) -> bool {
        self.peek_at(message, |seen| reacted(seen, emoji, self.me())).unwrap_or(false)
    }

    /// Makes `body` the text of `message`, one of yours.
    pub fn save_edit(self, message: Uuid, body: String) {
        let mut editing = self.editing;
        editing.set(None);
        let Some(before) = self.peek_at(message, ChannelMessage::clone).filter(|before| before.body != body) else {
            return;
        };
        if let Err(err) = ChannelMessage::validate(&body, before.files.len()) {
            return self.failed(err.0);
        }
        self.optimistic(
            message,
            |found| {
                found.body = body.clone();
                found.edited_at = Some(Utc::now());
            },
            move |found| *found = before,
            api::chats::edit_chat_message(self.chat.channel, message, body.clone()),
        );
    }

    /// Edits your last message here, if there is one.
    pub fn edit_last(self) {
        let me = self.me();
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

/// Whether `message` is someone else's, and not deleted: one you could
/// report.
fn author_is_other(message: &ChannelMessage, me: Uuid) -> bool {
    message.author.id != me && !message.deleted
}

/// Whether `user` gave `emoji` to `message`.
fn reacted(message: &ChannelMessage, emoji: &str, user: Uuid) -> bool {
    message.reactions.iter().any(|reaction| reaction.emoji == emoji && reaction.users.contains(&user))
}

/// One message in `list`, with a line above it when it's the first of a
/// day. The first of a run (`head`) shows who wrote it; the rest are
/// compact. Its bar (`MessageTools`) shows on hover, or while it's
/// `active` on a touch screen, where holding it is `onhold`. In a chat that's still a message request, only your
/// own edit and delete. `onpick` hears that the reaction picker was opened
/// for it. `new` puts the "New" line above it. With `onthread`, it can be
/// replied to in a thread, and its replies, if it has any, show under it
/// (`thread_open` while they're open beside the chat); a thread's own rows
/// have none. Where others' messages can be reported (`ChatCtx::reportable`),
/// theirs has Report on its bar, which opens the form under it. `fresh`
/// slides it in: it came in while the chat was open.
#[component]
pub(super) fn MessageRow(
    message: ChannelMessage,
    head: bool,
    day: Option<String>,
    offset: FixedOffset,
    list: MessageList,
    active: bool,
    onpick: EventHandler<Uuid>,
    onhold: EventHandler<Uuid>,
    onitem: Option<EventHandler<ChannelMessage>>,
    onthread: Option<EventHandler<Uuid>>,
    #[props(default)] thread_open: bool,
    #[props(default)] new: bool,
    #[props(default)] fresh: bool,
) -> Element {
    let chat = list.chat;
    let can_act = (chat.can_act)();
    // The report form under it, opened from its bar.
    let mut reporting = use_signal(|| false);
    let at = message.created_at.with_timezone(&offset);
    let time = at.format("%H:%M").to_string();
    let full = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let stamp = message.created_at.to_rfc3339();
    let author = message.author.clone();
    let name = author.display_name().to_owned();
    let me = chat.me;
    let editing = list.editing.read().is_some_and(|editing| editing == message.id);
    let edited = message.edited_at.map(|at| at.with_timezone(&offset).format("%A, %B %-d, %Y at %H:%M").to_string());
    let id = message.id;
    let mut editing_signal = list.editing;
    let onitem = onitem.filter(|_| !message.deleted);
    // A finger down on it: its bar shows if it stays a while, unmoved.
    let mut holding = use_signal(|| None::<Task>);
    let mut let_go = move || {
        if let Some(task) = holding.take() {
            task.cancel();
        }
    };

    // Its people's usernames, for its mentions; one of yours lights it up.
    let names = chat.usernames();
    let my_name = use_me().and_then(|me| me.username);
    let mentions_me = my_name.as_deref().is_some_and(|mine| {
        ChannelMessage::mentioned(&message.body).iter().any(|name| name.eq_ignore_ascii_case(mine))
    });
    let people = Mentionable { names: &names, me: my_name.as_deref() };
    let mut class = String::from("ch-msg");
    let pinned = message.pinned_at.is_some();
    let pinned_by = message.pinned_by.and_then(|by| if by == me { Some("you".to_owned()) } else { chat.name_of(by) });
    // Yours rises from the box; someone else's comes in from the side.
    let sent = fresh && author.id == me;
    for (on, name) in [
        (head, " ch-msg-head"),
        (active, " ch-msg-on"),
        (mentions_me, " ch-msg-me"),
        (pinned, " ch-msg-pinned"),
        (sent, " ch-msg-sent"),
        (fresh && !sent, " ch-msg-arrived"),
    ] {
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
                max: ChannelMessage::MAX_BODY,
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
                    ReactionChip { key: "{reaction.emoji}", reaction, message: id, list }
                }
                if can_act {
                IconButton {
                    class: "ch-reaction ch-reaction-add",
                    label: "Add a reaction",
                    icon: icon::SMILE,
                    "popovertarget": REACTION_PICKER,
                    onclick: move |_| onpick.call(id),
                }
                }
            }
        }
        if let (Some(summary), Some(onthread)) = (message.thread.clone(), onthread) {
            ThreadLink { summary, offset, open: thread_open, onclick: move |_| onthread.call(id) }
        }
        if reporting() {
            div { class: "ch-msg-report",
                ReportButton { kind: ReportTarget::Message, target: id, open: true, oncancel: move |_| reporting.set(false) }
            }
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
            // Rows in the chat (not a thread's) can be jumped to.
            id: if onthread.is_some() { format!("ch-msg-{id}") },
            // A tap elsewhere closes the bar (the chat's own click); one on
            // the message whose bar is showing, on its bar say, doesn't.
            onclick: move |evt| {
                if active {
                    evt.stop_propagation();
                }
            },
            onpointerdown: move |evt| {
                // Its bar showing already: holding it now is the system's,
                // to select its text (`.ch-msg-on .ch-msg-body`).
                if evt.pointer_type() != "touch" || active {
                    return;
                }
                let_go();
                holding.set(Some(spawn(async move {
                    crate::sleep(HOLD_MS).await;
                    holding.set(None);
                    haptics::play(Haptic::Medium);
                    onhold.call(id);
                })));
            },
            onpointerup: move |_| let_go(),
            // The finger moved off to scroll: the browser took it.
            onpointercancel: move |_| let_go(),
            // A long press's own menu (Android's) while one is being held:
            // the bar instead. A right click keeps the browser's.
            oncontextmenu: move |evt| {
                if holding.peek().is_some() {
                    evt.prevent_default();
                    let_go();
                    onhold.call(id);
                }
            },
            if head && message.from_app {
                // An app (a webhook) has no profile to go to.
                span { class: "ch-msg-avatar", "aria-hidden": "true",
                    Avatar { user_id: author.id, url: author.avatar_url.clone(), size: 36 }
                }
                div { class: "ch-msg-main",
                    div { class: "ch-msg-meta",
                        span { class: "ch-msg-name ch-msg-app", "{name}" }
                        AppBadge {}
                        time { class: "ch-msg-time", datetime: "{stamp}", title: "{full}", "{time}" }
                    }
                    {content}
                }
            } else if head {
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
            MessageTools { message: message.clone(), list, reporting, onpick, onitem, onthread }
        }
    }
}

/// Beside an app's name: it's not a person.
#[component]
pub(super) fn AppBadge() -> Element {
    rsx! { span { class: "ch-app-badge", title: "Posted by an app through a webhook", "App" } }
}

/// A message's bar: the reaction picker, pinning it, making a work item
/// of it, replying in a thread, reporting it (opening `reporting`'s form),
/// and edit and delete for your own. Nothing, when none of those are open
/// to you.
#[component]
fn MessageTools(
    message: ChannelMessage,
    list: MessageList,
    reporting: Signal<bool>,
    onpick: EventHandler<Uuid>,
    onitem: Option<EventHandler<ChannelMessage>>,
    onthread: Option<EventHandler<Uuid>>,
) -> Element {
    let chat = list.chat;
    let can_act = (chat.can_act)();
    let me = chat.me;
    let mine = message.author.id == me && !message.deleted;
    let reportable = chat.reportable && author_is_other(&message, me);
    let pinned = message.pinned_at.is_some();
    let (channel, id) = (chat.channel, message.id);
    let mut reporting = reporting;
    let mut editing = list.editing;
    let mut deleting = use_signal(|| false);
    // Copied just now: the button shows a tick for a moment.
    let mut copied = use_signal(|| false);
    let body = message.body.clone();
    let copy = move |_: MouseEvent| {
        let body = body.clone();
        spawn(async move {
            if copy_text(&body).await {
                haptics::play(Haptic::Light);
                copied.set(true);
                crate::sleep(COPIED_MS).await;
                copied.set(false);
            } else {
                list.failed("Couldn't copy the message".to_owned());
            }
        });
    };
    let delete = move |_: MouseEvent| {
        deleting.set(true);
        spawn(async move {
            match api::chats::delete_chat_message(channel, id).await {
                Ok(()) => list.deleted(id),
                Err(err) => {
                    list.failed(error_text(&err));
                    deleting.set(false);
                }
            }
        });
    };

    let copyable = !message.deleted && !message.body.is_empty();
    rsx! {
        if (can_act && (!message.deleted || onthread.is_some())) || mine || reportable || copyable {
            div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Message actions",
                // Touch screens only (channel.css): elsewhere the text is
                // there to select.
                if copyable {
                    IconButton {
                        class: "ch-tool ch-tool-copy",
                        label: if copied() { "Copied" } else { "Copy text" },
                        icon: if copied() { icon::CHECK } else { icon::COPY },
                        onclick: copy,
                    }
                }
                if can_act && !message.deleted {
                    IconButton {
                        class: "ch-tool",
                        label: "Add a reaction",
                        icon: icon::SMILE,
                        size: 18,
                        "popovertarget": REACTION_PICKER,
                        onclick: move |_| onpick.call(id),
                    }
                    IconButton {
                        class: "ch-tool",
                        label: if pinned { "Unpin message" } else { "Pin message" },
                        icon: icon::PIN,
                        "aria-pressed": pinned,
                        onclick: move |_| list.pin(id, !pinned),
                    }
                }
                if let Some(onitem) = onitem {
                    IconButton {
                        class: "ch-tool",
                        label: "Make a work item",
                        icon: icon::WORK_ITEMS,
                        "popovertarget": TO_ITEM,
                        onclick: {
                            let message = message.clone();
                            move |_| onitem.call(message.clone())
                        },
                    }
                }
                if let Some(onthread) = onthread.filter(|_| can_act) {
                    IconButton {
                        class: "ch-tool",
                        label: "Reply in thread",
                        icon: icon::CHAT,
                        onclick: move |_| onthread.call(id),
                    }
                }
                if reportable {
                    IconButton {
                        class: "ch-tool",
                        label: "Report message",
                        icon: icon::FLAG,
                        "aria-pressed": reporting(),
                        onclick: move |_| reporting.set(true),
                    }
                }
                if mine {
                    IconButton {
                        class: "ch-tool",
                        label: "Edit message",
                        icon: icon::PENCIL,
                        onclick: move |_| editing.set(Some(id)),
                    }
                    IconButton {
                        class: "ch-tool ch-tool-delete",
                        label: "Delete message",
                        icon: icon::TRASH,
                        disabled: deleting(),
                        onclick: delete,
                    }
                }
            }
        }
    }
}

/// Under a message with replies: who replied last, how many, and when the
/// last came; opens the thread beside the chat.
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

/// One emoji under a message: how many gave it, who (on hover), and whether
/// you did; clicking it adds yours or takes it back.
#[component]
fn ReactionChip(reaction: Reaction, message: Uuid, list: MessageList) -> Element {
    let chat = list.chat;
    let me = chat.me;
    let mine = reaction.users.contains(&me);
    let who = reaction.who(Some(me), |id| chat.name_of(id));
    let can_act = (chat.can_act)();
    let count = reaction.users.len();
    let emoji = reaction.emoji.clone();
    rsx! {
        button {
            class: if mine { "ch-reaction ch-reaction-mine" } else { "ch-reaction" },
            r#type: "button",
            title: "{who} reacted with {emoji}",
            "aria-label": "{emoji}, {count}: {who}",
            "aria-pressed": mine,
            disabled: !can_act,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_to_fit_their_box() {
        assert_eq!(image_box(Some(720), Some(280)), "width: 360px; aspect-ratio: 720 / 280;");
        assert_eq!(image_box(Some(100), Some(560)), "width: 50px; aspect-ratio: 100 / 560;");
        assert_eq!(image_box(Some(64), Some(64)), "width: 64px; aspect-ratio: 64 / 64;");
        assert_eq!(image_box(None, Some(64)), "");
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
}
