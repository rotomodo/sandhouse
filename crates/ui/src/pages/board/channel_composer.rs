//! The box messages are written in, along the bottom of a text channel and
//! of a thread (`channel_thread`): text, files and @mentions.
//!
//! Files go up as they're attached (the paper clip, or dropped on the box),
//! each on its own, and the message takes the ones that made it. Typing `@`
//! suggests who to mention (`mention_suggest`). Enter sends, Shift+Enter
//! starts a new line, and Up in an empty box edits your last message
//! (`onup`), as in Slack and Discord.
//!
//! Two can be on the page at once (the channel's and a thread's), so each
//! has its own element ids (`input`), which scripts get through `send`.

use dioxus::{
    html::{FileData, HasFileData},
    prelude::*,
};
use uuid::Uuid;

use super::{
    channel_typing,
    mention_suggest::{self, MentionList, Typed},
    use_board,
};
use crate::{
    components::{
        ErrorLine, Mutation, capitalized,
        icon::{self, Icon},
    },
    error_text,
};
use models::channel::{Channel, ChannelFile, ChannelMessage};

/// A paper plane: send.
const SEND: &[&str] = &["M16.5 3.5 3.5 8.5l5.5 2.5 2.5 5.5Z", "M16.5 3.5 9 11"];

/// Grows the box (its id, sent) with what's in it, for browsers without
/// CSS's `field-sizing: content`.
const GROW_INPUT: &str = "const el = document.getElementById(await dioxus.recv());
if (el && !CSS.supports('field-sizing', 'content')) {
    el.style.height = 'auto';
    el.style.height = Math.min(el.scrollHeight + 2, 200) + 'px';
}";

/// Focuses the element whose id is sent, once it's drawn.
const FOCUS: &str = "const id = await dioxus.recv();
requestAnimationFrame(() => document.getElementById(id)?.focus());";

/// Opens the file picker whose id is sent.
const PICK_FILES: &str = "document.getElementById(await dioxus.recv())?.click();";

/// Empties the file picker whose id is sent, so picking the same file again
/// still counts.
const CLEAR_FILES: &str = "const el = document.getElementById(await dioxus.recv()); if (el) el.value = '';";

/// Runs `script`, sending it `value`.
pub(super) fn eval_with(script: &str, value: impl serde::Serialize) {
    let eval = document::eval(script);
    let _ = eval.send(value);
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

/// The box: for `channel`, or with `thread`, a reply under that message.
/// `input` is its box's id (the file picker's adds `-file`); `error` is
/// where it says what went wrong; `onsent` hears each message sent. With
/// `typing`, others see when you're writing (`channel_typing`).
#[component]
pub(super) fn Composer(
    channel: Channel,
    me: Uuid,
    thread: Option<Uuid>,
    input: &'static str,
    placeholder: String,
    error: Signal<Option<String>>,
    onsent: EventHandler<ChannelMessage>,
    onup: EventHandler<()>,
    #[props(default)] typing: bool,
) -> Element {
    let ctx = use_board();
    let (board, id) = (channel.board_id, channel.id);
    let file_input = format!("{input}-file");
    let mut draft = use_signal(String::new);
    let mut attached = use_signal(Vec::<Attached>::new);
    let mut next_key = use_signal(|| 0u64);
    let sending = use_signal(|| false);
    let mut refocus = use_signal(|| false);
    // Before the wasm loads, a submit would reload the page.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    // The @name being typed, and which suggestion is picked.
    let mut typed = use_signal(|| None::<Typed>);
    let mut chosen = use_signal(|| 0usize);
    // When the box last said you're typing, in milliseconds.
    let pinged = use_signal(|| 0i64);

    use_effect(move || {
        let _ = draft.read();
        eval_with(GROW_INPUT, input);
    });
    // Sending disables the box, which drops focus; give it back.
    use_effect(move || {
        if !sending() && *refocus.peek() {
            refocus.set(false);
            eval_with(FOCUS, input);
        }
    });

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
                let error = Some(format!("Too big: files can be up to {mb} MB"));
                attached.write().push(Attached { key, name, file: None, error });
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
        let files: Vec<Uuid> =
            attached.read().iter().filter_map(|seen| seen.file.as_ref().map(|file| file.id)).collect();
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
            match thread {
                Some(thread) => api::channels::send_channel_reply(board, id, thread, body, files).await,
                None if files.is_empty() => api::channels::send_channel_message(board, id, body).await,
                None => api::channels::send_channel_message_with_files(board, id, body, files).await,
            }
        };
        composing.run(call, move |message| {
            crate::haptics::play(crate::haptics::Haptic::Light);
            draft.set(String::new());
            attached.set(Vec::new());
            onsent.call(message);
            // The server stopped it; the next keystroke says so again.
            let mut pinged = pinged;
            pinged.set(0);
        });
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
            mention_suggest::put_caret(input, caret);
        }
    };

    let list = attached.read().clone();
    let uploading = list.iter().any(Attached::uploading);
    let empty = draft.read().trim().is_empty() && !list.iter().any(|seen| seen.file.is_some());

    rsx! {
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
                    onclick: {
                        let file_input = file_input.clone();
                        move |_| eval_with(PICK_FILES, &file_input)
                    },
                    Icon { paths: icon::PAPERCLIP, size: 18 }
                }
                input {
                    id: "{file_input}",
                    r#type: "file",
                    multiple: true,
                    hidden: true,
                    tabindex: "-1",
                    onchange: {
                        let file_input = file_input.clone();
                        move |evt: FormEvent| {
                            attach(evt.files());
                            eval_with(CLEAR_FILES, &file_input);
                        }
                    },
                }
                textarea {
                    id: input,
                    class: "ch-input",
                    rows: "1",
                    placeholder: "{placeholder}",
                    disabled: sending(),
                    maxlength: "{ChannelMessage::MAX_BODY}",
                    "aria-label": "{placeholder}",
                    value: "{draft}",
                    oninput: move |evt| {
                        if typing && !evt.value().trim().is_empty() {
                            channel_typing::ping(board, id, pinged);
                        }
                        draft.set(evt.value());
                        spawn(async move {
                            let caret = mention_suggest::caret(input).await;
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
                            onup.call(());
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
    }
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
