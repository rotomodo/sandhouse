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
//! Files go up as they're attached (the paper clip, or dropped on the box),
//! each on its own, and the message takes the ones that made it. Pictures
//! show in the message; other files are links to download.
//!
//! Typing `@` suggests who to mention (`mention_suggest`); mentions of the
//! board's people are marked out, and a message mentioning you stands out.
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
use dioxus::{
    html::{FileData, HasFileData},
    prelude::*,
};
use uuid::Uuid;

use super::{
    PaneHeader,
    channel_dialog::{channel_title, member_name},
    channel_menu::{self, ChannelMenu},
    mention_suggest::{self, MentionList, Typed},
    use_board,
};
use api::{self, channels::PAGE_SIZE};
use models::{
    channel::{Channel, ChannelFile, ChannelKind, ChannelMessage, Reaction},
    gateway::Topic,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Avatar, EmojiPicker, ErrorLine, LoadError, Loading, Mutation, PopoverDialog, capitalized,
        icon::{self, Icon},
        markdown::{Mentionable, to_chat_html},
        popover,
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::use_me,
};

/// How often an open channel checks for new messages while the gateway
/// isn't saying, in milliseconds.
const POLL_MS: u32 = 3_000;

/// Messages from one person at most this far apart run together under one
/// name.
const RUN_GAP: TimeDelta = TimeDelta::minutes(7);

/// The most room a picture takes in a message, in pixels: wide, tall.
const IMAGE_BOX: (f64, f64) = (360.0, 280.0);

/// What a message's bar offers to react with in one click.
const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "😂"];

/// What the reaction picker suggests before you search.
const REACTION_CHOICES: &[&str] = &[
    "👍", "❤️", "😂", "🎉", "😮", "😢", "🙏", "👀", "✅", "🔥", "💯", "🚀", "👏", "🙌", "🤔", "😍",
    "😅", "🥳", "😎", "💪", "👌", "🤝", "💡", "⭐", "👎", "❌", "⚠️", "🎯", "☕", "🍕", "🤯", "😴",
];

/// The reaction picker: one for the channel, for whichever message opened it.
const REACTION_PICKER: &str = "ch-react";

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
    // A channel seen before shows at once, from the cache (its latest
    // page), and `ChannelView` fetches it again.
    let loaded = use_cached(
        (id, channel),
        |(_, channel)| CacheKey::Channel(*channel),
        |_| true,
        |(id, channel)| async move {
            let Some(me) = api::current_user().await.map_err(|err| err.to_string())? else {
                return Err("Sign in to read this channel.".to_owned());
            };
            let messages = api::channels::list_channel_messages(id, channel, None, None)
                .await
                .map_err(|err| error_text(&err))?;
            Ok::<_, String>((me.id, messages))
        },
    )?;
    let stale = loaded.stale;

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Text) else {
        return rsx! { MissingChannel {} };
    };

    match &loaded.result {
        // Keyed, so moving to another channel starts fresh.
        Some(Ok((me, messages))) => keyed(rsx! {
            ChannelView { key: "{channel}", channel: found, me: *me, newest_first: messages.clone(), stale }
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

/// A file attached to the message being written: going up (`file` and
/// `error` both `None`), up, or refused.
#[derive(Clone, PartialEq)]
struct Attached {
    /// Tells it apart from the others while it goes up.
    key: u64,
    name: String,
    file: Option<ChannelFile>,
    error: Option<String>,
}

impl Attached {
    fn uploading(&self) -> bool {
        self.file.is_none() && self.error.is_none()
    }
}

/// `stale`: shown from the cache, so fetched again at once.
#[component]
fn ChannelView(channel: Channel, me: Uuid, newest_first: Vec<ChannelMessage>, stale: bool) -> Element {
    let ctx = use_board();
    let (board, id) = (channel.board_id, channel.id);
    let offset = use_local_offset();
    // Oldest first, as shown.
    let mut messages = use_signal(|| newest_first.iter().rev().cloned().collect::<Vec<_>>());
    let mut has_older = use_signal(|| newest_first.len() as i64 == PAGE_SIZE);
    let mut loading_older = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut attached = use_signal(Vec::<Attached>::new);
    let mut next_key = use_signal(|| 0u64);
    let sending = use_signal(|| false);
    let mut refocus = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    // Before the wasm loads, a submit would reload the page.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    // Messages deleted here, so a check for new ones that set off before
    // the delete can't bring one back.
    let mut gone = use_signal(Vec::<Uuid>::new);
    // The message the reaction picker is open for.
    let mut picking = use_signal(|| None::<Uuid>);
    // The message last tapped, whose bar a touch screen shows.
    let mut active = use_signal(|| None::<Uuid>);
    // The message of yours being edited in place.
    let mut editing = use_signal(|| None::<Uuid>);
    // The @name being typed, and which suggestion is picked.
    let mut typed = use_signal(|| None::<Typed>);
    let mut chosen = use_signal(|| 0usize);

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

    // Shown from the cache: straight away, then when the gateway says.
    let news = use_topic(Topic::Channel(id));
    use_future(move || async move {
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
        let newest_first: Vec<ChannelMessage> = messages.read().iter().rev().take(PAGE_SIZE as usize).cloned().collect();
        cache.update::<(Uuid, Vec<ChannelMessage>)>(&CacheKey::Channel(id), |kept| kept.1 = newest_first);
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

    // Each file goes up as it's attached; sending waits for them.
    let mut attach = move |files: Vec<FileData>| {
        for file in files {
            let name = file.name();
            let key = *next_key.peek();
            next_key.set(key + 1);
            let kept = attached.peek().iter().filter(|seen| seen.error.is_none()).count();
            if kept >= ChannelMessage::MAX_FILES {
                composing.fail(format!("A message can carry at most {} files", ChannelMessage::MAX_FILES));
                break;
            }
            if file.size() > ChannelFile::MAX_BYTES as u64 {
                let mb = ChannelFile::MAX_BYTES / (1024 * 1024);
                attached.write().push(Attached { key, name, file: None, error: Some(format!("Too big: files can be up to {mb} MB")) });
                continue;
            }
            attached.write().push(Attached { key, name: name.clone(), file: None, error: None });
            spawn(async move {
                let result = api::channels::upload_channel_file(board, id, name, file.into()).await;
                let mut list = attached.write();
                match (list.iter_mut().find(|seen| seen.key == key), result) {
                    (Some(entry), Ok(file)) => entry.file = Some(file),
                    (Some(entry), Err(err)) => entry.error = Some(capitalized(&error_text(&err))),
                    // Taken off while it went up: take it back.
                    (None, Ok(file)) => {
                        spawn(async move {
                            let _ = api::channels::discard_channel_file(board, id, file.id).await;
                        });
                    }
                    (None, Err(_)) => {}
                }
            });
        }
    };
    let remove = move |key: u64| {
        let gone = {
            let mut list = attached.write();
            list.iter().position(|seen| seen.key == key).map(|at| list.remove(at))
        };
        if let Some(file) = gone.and_then(|gone| gone.file) {
            spawn(async move {
                let _ = api::channels::discard_channel_file(board, id, file.id).await;
            });
        }
    };

    let mut send = move || {
        let body = draft.read().trim().to_owned();
        let files: Vec<Uuid> = attached.read().iter().filter_map(|seen| seen.file.as_ref().map(|file| file.id)).collect();
        if (body.is_empty() && files.is_empty()) || sending() {
            return;
        }
        if attached.read().iter().any(Attached::uploading) {
            composing.fail("Wait for the files to finish uploading".to_owned());
            return;
        }
        if let Err(err) = ChannelMessage::validate(&body, files.len()) {
            composing.fail(capitalized(&err));
            return;
        }
        refocus.set(true);
        let call = async move {
            if files.is_empty() {
                api::channels::send_channel_message(board, id, body).await
            } else {
                api::channels::send_channel_message_with_files(board, id, body, files).await
            }
        };
        composing.run(call, move |message| {
            crate::haptics::play(crate::haptics::Haptic::Light);
            // A check for new ones may have brought it in already.
            if !messages.peek().iter().any(|seen| seen.id == message.id) {
                messages.write().push(message);
            }
            draft.set(String::new());
            attached.set(Vec::new());
        });
    };

    // Shown straight away; put back if the server says no.
    let mut set_reaction = move |message: Uuid, emoji: &str, on: bool| {
        if let Some(found) = messages.write().iter_mut().find(|seen| seen.id == message) {
            found.set_reaction(emoji, me, on);
        }
    };
    let mut react = move |(message, emoji, on): (Uuid, String, bool)| {
        if on {
            let room = messages.peek().iter().find(|seen| seen.id == message).map(|seen| seen.check_reaction(&emoji));
            if let Some(Err(err)) = room {
                error.set(Some(capitalized(&err)));
                return;
            }
        }
        set_reaction(message, &emoji, on);
        spawn(async move {
            let done = if on {
                api::channels::add_channel_reaction(board, id, message, emoji.clone()).await
            } else {
                api::channels::remove_channel_reaction(board, id, message, emoji.clone()).await
            };
            if let Err(err) = done {
                set_reaction(message, &emoji, !on);
                error.set(Some(capitalized(&error_text(&err))));
            }
        });
    };
    // The picker adds one you haven't given and takes back one you have,
    // as clicking it under the message would.
    let picked = move |emoji: Option<String>| {
        popover::hide(REACTION_PICKER);
        let (Some(emoji), Some(message)) = (emoji, picking.take()) else {
            return;
        };
        let mine = messages.peek().iter().find(|seen| seen.id == message).is_some_and(|seen| reacted(seen, &emoji, me));
        react((message, emoji, !mine));
    };

    // An edit shows at once; put back if the server says no.
    let save_edit = move |(message, body): (Uuid, String)| {
        editing.set(None);
        let before = messages.peek().iter().find(|seen| seen.id == message).cloned();
        let Some(before) = before.filter(|before| before.body != body) else {
            return;
        };
        if let Err(err) = ChannelMessage::validate(&body, before.files.len()) {
            error.set(Some(capitalized(&err)));
            return;
        }
        if let Some(found) = messages.write().iter_mut().find(|seen| seen.id == message) {
            found.body = body.clone();
            found.edited_at = Some(Utc::now());
        }
        spawn(async move {
            if let Err(err) = api::channels::edit_channel_message(board, id, message, body).await {
                if let Some(found) = messages.write().iter_mut().find(|seen| seen.id == message) {
                    *found = before;
                }
                error.set(Some(capitalized(&error_text(&err))));
            }
        });
    };
    // Up in an empty box edits your last message, as in Slack and Discord.
    let mut edit_last = move || {
        let last = messages.peek().iter().rev().find(|seen| seen.author.id == me).map(|seen| seen.id);
        if last.is_some() {
            editing.set(last);
        }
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
    // Who can be mentioned: the channel's people (everyone on the board,
    // for a channel the whole board sees).
    let people: Vec<_> = ctx
        .board
        .read()
        .members
        .iter()
        .filter(|member| channel.members.as_ref().is_none_or(|members| members.contains(&member.id)))
        .cloned()
        .collect();
    let suggested = typed().map(|at| mention_suggest::candidates(&people, &at.query, me)).unwrap_or_default();
    let picked_now = chosen().min(suggested.len().saturating_sub(1));
    let mut mention = {
        let suggested = suggested.clone();
        move |i: usize| {
            let (Some(at), Some(person)) = (typed.take(), suggested.get(i)) else {
                return;
            };
            let Some(username) = person.username.as_deref() else {
                return;
            };
            let (text, caret) = mention_suggest::complete(&draft.peek(), &at, username);
            draft.set(text);
            mention_suggest::put_caret(caret);
        }
    };

    let shown = messages.read();
    let list = attached.read().clone();
    let uploading = list.iter().any(Attached::uploading);
    let empty = draft.read().trim().is_empty() && !list.iter().any(|seen| seen.file.is_some());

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
                            me,
                            offset,
                            active: active() == Some(message.id),
                            ondelete: deleted,
                            onerror: failed,
                            onreact: react,
                            onpick: move |message| picking.set(Some(message)),
                            onselect: move |message| active.set(Some(message)),
                            editing: editing() == Some(message.id),
                            onedit: move |message| editing.set(message),
                            onsave: save_edit,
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
                // Files dropped anywhere on the box are attached.
                ondragover: move |evt: DragEvent| evt.prevent_default(),
                ondrop: move |evt: DragEvent| {
                    let files = evt.files();
                    if !files.is_empty() {
                        evt.prevent_default();
                        attach(files);
                    }
                },
                ErrorLine { error: error(), class: "form-error ch-error" }
                if !suggested.is_empty() {
                    MentionList {
                        people: suggested.clone(),
                        picked: picked_now,
                        onpick: {
                            let mut mention = mention.clone();
                            move |i| mention(i)
                        },
                    }
                }
                if !list.is_empty() {
                    ul { class: "ch-attached", "aria-label": "Attached files",
                        for item in list {
                            AttachedChip { key: "{item.key}", item: item.clone(), onremove: remove }
                        }
                    }
                }
                div { class: "ch-box",
                    button {
                        class: "ch-attach",
                        r#type: "button",
                        title: "Attach files",
                        "aria-label": "Attach files",
                        disabled: sending() || !hydrated(),
                        onclick: move |_| {
                            document::eval("document.getElementById('ch-file')?.click()");
                        },
                        Icon { paths: icon::PAPERCLIP, size: 18 }
                    }
                    input {
                        id: "ch-file",
                        r#type: "file",
                        multiple: true,
                        hidden: true,
                        tabindex: "-1",
                        onchange: move |evt: FormEvent| {
                            attach(evt.files());
                            // So picking the same file again still counts.
                            document::eval("const el = document.getElementById('ch-file'); if (el) el.value = '';");
                        },
                    }
                    textarea {
                        id: "ch-input",
                        class: "ch-input",
                        rows: "1",
                        placeholder: "Message {name}",
                        disabled: sending(),
                        maxlength: "{ChannelMessage::MAX_BODY}",
                        "aria-label": "Message {name}",
                        value: "{draft}",
                        oninput: move |evt| {
                            draft.set(evt.value());
                            spawn(async move {
                                let caret = document::eval(mention_suggest::CARET).join::<i64>().await.unwrap_or(-1);
                                let found = mention_suggest::typed(&draft.peek(), caret);
                                if *typed.peek() != found {
                                    typed.set(found);
                                    chosen.set(0);
                                }
                            });
                        },
                        onblur: move |_| typed.set(None),
                        onkeydown: move |evt: KeyboardEvent| {
                            let choosing = !suggested.is_empty();
                            let plain = !evt.modifiers().contains(Modifiers::SHIFT) && !evt.is_composing();
                            if choosing && evt.key() == Key::ArrowDown {
                                evt.prevent_default();
                                chosen.set((picked_now + 1) % suggested.len());
                            } else if choosing && evt.key() == Key::ArrowUp {
                                evt.prevent_default();
                                chosen.set((picked_now + suggested.len() - 1) % suggested.len());
                            } else if choosing && plain && (evt.key() == Key::Enter || evt.key() == Key::Tab) {
                                evt.prevent_default();
                                mention(picked_now);
                            } else if choosing && evt.key() == Key::Escape {
                                evt.prevent_default();
                                typed.set(None);
                            } else if evt.key() == Key::Enter && plain {
                                evt.prevent_default();
                                send();
                            } else if evt.key() == Key::ArrowUp && draft.read().is_empty() && attached.read().is_empty() {
                                evt.prevent_default();
                                edit_last();
                            }
                        },
                    }
                    button {
                        class: "ch-send",
                        r#type: "submit",
                        title: "Send",
                        "aria-label": "Send",
                        disabled: sending() || empty || uploading || !hydrated(),
                        Icon { paths: SEND, size: 18 }
                    }
                }
            }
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
fn body_html(body: &str, edited: Option<&str>, people: Mentionable<'_>) -> String {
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

/// One message, with a line above it when it's the first of a day. The
/// first of a run (`head`) shows who wrote it; the rest are compact. Its bar
/// (reactions, and delete for your own) shows on hover, or while it's
/// `active` on a touch screen, where tapping it is `onselect`. `onreact`
/// hears an emoji to add (`true`) or take back; `onpick`, that the picker
/// was opened for it. While `editing`, your own shows a box in place of its
/// text: `onsave` hears the new text, `onedit` starts (`Some`) and stops
/// editing.
#[component]
fn MessageRow(
    message: ChannelMessage,
    head: bool,
    day: Option<String>,
    me: Uuid,
    offset: FixedOffset,
    active: bool,
    ondelete: EventHandler<Uuid>,
    onerror: EventHandler<String>,
    onreact: EventHandler<(Uuid, String, bool)>,
    onpick: EventHandler<Uuid>,
    onselect: EventHandler<Uuid>,
    editing: bool,
    onedit: EventHandler<Option<Uuid>>,
    onsave: EventHandler<(Uuid, String)>,
) -> Element {
    let ctx = use_board();
    let mut deleting = use_signal(|| false);
    let at = message.created_at.with_timezone(&offset);
    let time = at.format("%H:%M").to_string();
    let full = at.format("%A, %B %-d, %Y at %H:%M").to_string();
    let stamp = message.created_at.to_rfc3339();
    let author = message.author.clone();
    let name = author.display_name().to_owned();
    let mine = author.id == me;
    let edited = message.edited_at.map(|at| at.with_timezone(&offset).format("%A, %B %-d, %Y at %H:%M").to_string());
    let (board, channel, id) = (ctx.id(), message.channel_id, message.id);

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

    // Usernames on the board, for its mentions; one of yours lights it up.
    let names: Vec<String> = ctx.board.read().members.iter().filter_map(|member| member.username.clone()).collect();
    let my_name = use_me().and_then(|me| me.username);
    let mentions_me = my_name.as_deref().is_some_and(|mine| {
        ChannelMessage::mentioned(&message.body).iter().any(|name| name.eq_ignore_ascii_case(mine))
    });
    let people = Mentionable { names: &names, me: my_name.as_deref() };
    let mut class = String::from("ch-msg");
    for (on, name) in [(head, " ch-msg-head"), (active, " ch-msg-on"), (mentions_me, " ch-msg-me")] {
        if on {
            class.push_str(name);
        }
    }
    let content = rsx! {
        if !message.body.is_empty() {
            if editing {
                EditBox { body: message.body.clone(), oncancel: move |_| onedit.call(None), onsave: move |body| onsave.call((id, body)) }
            } else {
                div { class: "ch-msg-body markdown", dangerous_inner_html: body_html(&message.body, edited.as_deref(), people) }
            }
        }
        MessageFiles { files: message.files.clone() }
        if !message.reactions.is_empty() {
            div { class: "ch-reactions",
                for reaction in message.reactions.clone() {
                    ReactionChip { key: "{reaction.emoji}", reaction, me, message: id, onreact }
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
    };

    rsx! {
        if let Some(day) = day {
            div { class: "ch-day", role: "separator", "aria-label": "{day}",
                span { "{day}" }
            }
        }
        div { class, onclick: move |_| onselect.call(id),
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
            div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Message actions",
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
                            move |_| onreact.call((id, (*emoji).to_owned(), on))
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
                if mine {
                    button {
                        class: "ch-tool",
                        r#type: "button",
                        title: "Edit message",
                        "aria-label": "Edit message",
                        onclick: move |_| onedit.call(Some(id)),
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

/// The box a message of yours is edited in, in place of its text: Enter
/// saves (`onsave`, the trimmed text), Shift+Enter starts a new line, Esc
/// cancels.
#[component]
fn EditBox(body: String, oncancel: EventHandler<()>, onsave: EventHandler<String>) -> Element {
    let mut text = use_signal(|| body.clone());
    let save = move || onsave.call(text.peek().trim().to_owned());
    use_effect(|| {
        // In view, focused, with the cursor at the end.
        document::eval(
            "requestAnimationFrame(() => {
                const el = document.getElementById('ch-edit');
                if (!el) return;
                el.focus();
                el.setSelectionRange(el.value.length, el.value.length);
                el.scrollIntoView({ block: 'nearest' });
            })",
        );
    });
    rsx! {
        div { class: "ch-edit",
            textarea {
                id: "ch-edit",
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
fn ReactionChip(reaction: Reaction, me: Uuid, message: Uuid, onreact: EventHandler<(Uuid, String, bool)>) -> Element {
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
            onclick: move |_| onreact.call((message, emoji.clone(), !mine)),
            span { class: "ch-reaction-emoji", "{reaction.emoji}" }
            span { class: "ch-reaction-count", "{count}" }
        }
    }
}

/// The files on a message: pictures shown (a click opens the full one),
/// the rest as links to download.
#[component]
fn MessageFiles(files: Vec<ChannelFile>) -> Element {
    if files.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "ch-files",
            for file in files {
                if file.is_image {
                    a {
                        key: "{file.id}",
                        class: "ch-image",
                        href: file.url(),
                        target: "_blank",
                        rel: "noopener",
                        title: "{file.name}",
                        img {
                            src: file.url(),
                            alt: "{file.name}",
                            loading: "lazy",
                            style: image_box(file.width, file.height),
                        }
                    }
                } else {
                    a { key: "{file.id}", class: "ch-file", href: file.url(), download: "{file.name}",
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

/// A file attached to the message being written, above the box: its name,
/// whether it's still going up (or why it couldn't), and × to take it off.
#[component]
fn AttachedChip(item: Attached, onremove: EventHandler<u64>) -> Element {
    let state = match (&item.file, &item.error) {
        (_, Some(err)) => err.clone(),
        (Some(file), None) => file.size_label(),
        (None, None) => "Uploading…".to_owned(),
    };
    let class = match (&item.file, &item.error) {
        (_, Some(_)) => "ch-chip ch-chip-failed",
        (None, None) => "ch-chip ch-chip-busy",
        _ => "ch-chip",
    };
    let key = item.key;
    rsx! {
        li { class,
            match &item.file {
                Some(file) if file.is_image => rsx! { img { class: "ch-chip-thumb", src: file.url(), alt: "" } },
                _ => rsx! { span { class: "ch-chip-icon", Icon { paths: icon::FILE, size: 18 } } },
            }
            span { class: "ch-chip-text",
                span { class: "ch-chip-name", "{item.name}" }
                span { class: "ch-chip-state", role: if item.error.is_some() { "alert" }, "{state}" }
            }
            button {
                class: "ch-chip-remove",
                r#type: "button",
                title: "Remove",
                "aria-label": "Remove {item.name}",
                onclick: move |_| onremove.call(key),
                Icon { paths: icon::CLOSE, size: 14 }
            }
        }
    }
}

/// The bar on top of a channel: its name (a chat's people), how many are
/// in a members-only channel or chat, and its ⋯ menu (`channel_menu`),
/// if it has anything for you. Also used by `VoiceChannel`.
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
    let gone =
        |message: &ChannelMessage| (whole || message.created_at > from) && message.created_at <= to && !in_latest(message);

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
