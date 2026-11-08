//! One message and what's done to it: its text (Markdown, its @mentions
//! marked out), pictures and files, reactions, pins, edits, and its
//! replies' line. Reactions, as in Slack and Discord: hovering a message
//! (tapping it, on a touch screen) shows a bar with a few emoji to react
//! with in one click and a picker for the rest; under the message, each
//! emoji says how many gave it, and clicking one adds yours or takes it
//! back. Each change shows at once, and goes back if the server says no.

use chrono::{FixedOffset, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{ChatCtx, REACTION_PICKER, TO_ITEM, day_label, eval_with};
use crate::{
    Route,
    components::{
        Avatar, DownloadLink, ErrorLine, ReportButton, capitalized,
        icon::{self, Icon},
        markdown::{Mentionable, to_chat_html},
    },
    error_text,
    shell::use_me,
};
use models::{
    channel::{ChannelFile, ChannelMessage, Reaction, ThreadSummary},
    safety::ReportTarget,
};

/// The most room a picture takes in a message, in pixels: wide, tall.
const IMAGE_BOX: (f64, f64) = (360.0, 280.0);

/// What a message's bar offers to react with in one click.
const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "😂"];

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
        if on {
            let room = self.list.peek().iter().find(|seen| seen.id == message).map(|seen| seen.check_reaction(&emoji));
            if let Some(Err(err)) = room {
                return self.failed(err);
            }
        }
        self.update(message, |found| found.set_reaction(&emoji, me, on));
        spawn(async move {
            let channel = self.chat.channel;
            let done = if on {
                api::chats::add_chat_reaction(channel, message, emoji.clone()).await
            } else {
                api::chats::remove_chat_reaction(channel, message, emoji.clone()).await
            };
            if let Err(err) = done {
                self.update(message, |found| found.set_reaction(&emoji, me, !on));
                self.failed(error_text(&err));
            }
        });
    }

    /// Pins `message` to the chat (`on`), or takes it off.
    pub fn pin(self, message: Uuid, on: bool) {
        let me = self.me();
        let before =
            self.list.peek().iter().find(|seen| seen.id == message).map(|seen| (seen.pinned_at, seen.pinned_by));
        self.update(message, |found| {
            found.pinned_at = on.then(Utc::now);
            found.pinned_by = on.then_some(me);
        });
        spawn(async move {
            if let Err(err) = api::chats::pin_chat_message(self.chat.channel, message, on).await {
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
        self.list.peek().iter().find(|seen| seen.id == message).is_some_and(|seen| reacted(seen, emoji, self.me()))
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
            if let Err(err) = api::chats::edit_chat_message(self.chat.channel, message, body).await {
                self.update(message, |found| *found = before);
                self.failed(error_text(&err));
            }
        });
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
/// compact. Its bar (reactions, pinning it, making a work item of it
/// (`onitem`), replying in a thread, and edit and delete for your own)
/// shows on hover, or while it's `active` on a touch screen, where tapping
/// it is `onselect`. In a chat that's still a message request, only your
/// own edit and delete. `onpick` hears that the reaction picker was opened
/// for it. `new` puts the "New" line above it. With `onthread`, it can be
/// replied to in a thread, and its replies, if it has any, show under it
/// (`thread_open` while they're open beside the chat); a thread's own rows
/// have none. Where others' messages can be reported (`ChatCtx::reportable`),
/// theirs has Report on its bar, which opens the form under it.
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
    onitem: Option<EventHandler<ChannelMessage>>,
    onthread: Option<EventHandler<Uuid>>,
    #[props(default)] thread_open: bool,
    #[props(default)] new: bool,
) -> Element {
    let chat = list.chat;
    let can_act = (chat.can_act)();
    let mut deleting = use_signal(|| false);
    // The report form under it, opened from its bar.
    let mut reporting = use_signal(|| false);
    let reportable = chat.reportable && author_is_other(&message, chat.me);
    let at = message.created_at.with_timezone(&offset);
    let time = at.format("%H:%M").to_string();
    let full = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let stamp = message.created_at.to_rfc3339();
    let author = message.author.clone();
    let name = author.display_name().to_owned();
    let me = chat.me;
    let mine = author.id == me && !message.deleted;
    let editing = list.editing.read().is_some_and(|editing| editing == message.id);
    let edited = message.edited_at.map(|at| at.with_timezone(&offset).format("%A, %B %-d, %Y at %H:%M").to_string());
    let (channel, id) = (chat.channel, message.id);

    let delete = move |_| {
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
    let mut editing_signal = list.editing;
    let onitem = onitem.filter(|_| !message.deleted);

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
                    ReactionChip { key: "{reaction.emoji}", reaction, message: id, list }
                }
                if can_act {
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
            // Not on to the chat's own click, which closes the bar.
            onclick: move |evt| {
                evt.stop_propagation();
                onselect.call(id);
            },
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
            if (can_act && (!message.deleted || onthread.is_some())) || mine || reportable {
                div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Message actions",
                    if can_act && !message.deleted {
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
                    if can_act && !message.deleted {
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
                    if let Some(onitem) = onitem {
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
                    if let Some(onthread) = onthread.filter(|_| can_act) {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Reply in thread",
                            "aria-label": "Reply in thread",
                            onclick: move |_| onthread.call(id),
                            Icon { paths: icon::CHAT, size: 16 }
                        }
                    }
                    if reportable {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Report message",
                            "aria-label": "Report message",
                            "aria-pressed": reporting(),
                            onclick: move |_| reporting.set(true),
                            Icon { paths: icon::FLAG, size: 16 }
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
                span { class: "for-mouse", "Esc to " }
                button { class: "ch-edit-link", r#type: "button", onclick: move |_| oncancel.call(()), "cancel" }
                " · "
                span { class: "for-mouse", "Enter to " }
                button { class: "ch-edit-link", r#type: "button", onclick: move |_| save(), "save" }
            }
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
