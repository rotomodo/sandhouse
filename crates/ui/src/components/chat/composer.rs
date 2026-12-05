//! The box messages are written in, along the bottom of a chat and of a
//! thread (`thread`): text, files and @mentions.
//!
//! Files go up as they're attached (the paper clip, or dropped on the box),
//! each on its own, and the message takes the ones that made it. Typing `@`
//! suggests who to mention (`mention`). Enter sends (the keyboard's
//! return, on a phone), Shift+Enter starts a new line, and Up in an empty
//! box edits your last message (`onup`), as in Slack and Discord. A smile
//! opens an emoji picker (`COMPOSE_EMOJI`), except in iOS, whose keyboard
//! has emoji.
//!
//! Two can be on the page at once (the chat's and a thread's), so each
//! has its own element ids (`input`), which scripts get through `send`.

use dioxus::{html::FileData, prelude::*};
use uuid::Uuid;

use super::{
    COMPOSE_EMOJI, EmojiFor, eval_with,
    mention::{self, MentionList, Typed},
    typing, use_chat,
};
use crate::{
    components::{
        ErrorLine, Mutation, capitalized, fit_to_text,
        icon::{self, Icon},
        take_dropped_files, take_picked_files,
    },
    error_text,
};
use models::channel::{ChannelFile, ChannelMessage};

/// Focuses the element whose id is sent, once it's drawn.
const FOCUS: &str = "const id = await dioxus.recv();
requestAnimationFrame(() => document.getElementById(id)?.focus());";

/// Enter in the box whose id is sent: said back (`"enter"`) in place of
/// a new line, which Shift+Enter still makes. A script, not `onkeydown`:
/// only one can stop the line as the key goes down (the apps hear events
/// after the fact), and iOS's keyboard sends its return as an input, with
/// no Enter key to see (`beforeinput`). The Linux app's WebKitGTK can let
/// the line in past both, so a line break that made it is taken back out
/// before Dioxus hears it (`input`, which Dioxus hears at the root, after
/// the box). An IME's Enter, choosing what it composed, is left to it.
const ENTER: &str = r#"const id = await dioxus.recv();
let box = document.getElementById(id);
while (!box) {
    await new Promise((done) => requestAnimationFrame(done));
    box = document.getElementById(id);
}
const lineBreak = (event) => event.inputType === "insertParagraph" || event.inputType === "insertLineBreak"
    || (!event.inputType?.startsWith("insertFrom") && /^(\r\n|\n|\r)$/.test(event.data ?? ""));
let shift = false;
// The text as the last key went down, to tell a lone new line by.
let before = null;
box.addEventListener("keydown", (event) => {
    shift = event.shiftKey;
    before = box.value;
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229) {
        event.preventDefault();
        dioxus.send("enter");
    }
});
box.addEventListener("keyup", (event) => { shift = event.shiftKey; });
box.addEventListener("beforeinput", (event) => {
    if (lineBreak(event) && !shift && !event.isComposing) {
        event.preventDefault();
        dioxus.send("enter");
    }
});
box.addEventListener("input", (event) => {
    const was = before;
    before = null;
    if (shift || event.isComposing) return;
    const at = box.selectionStart;
    if (box.value[at - 1] !== "\n") return;
    const without = box.value.slice(0, at - 1) + box.value.slice(at);
    if (!lineBreak(event) && without !== was) return;
    box.value = without;
    box.setSelectionRange(at - 1, at - 1);
    event.stopPropagation();
    dioxus.send("enter");
});
await new Promise(() => {});"#;

/// Puts the text sent second where the cursor is in the box whose id is
/// sent first, as if typed (so `oninput` hears it).
const INSERT: &str = r#"const id = await dioxus.recv();
const text = await dioxus.recv();
const box = document.getElementById(id);
if (box) {
    box.focus();
    box.setRangeText(text, box.selectionStart, box.selectionEnd, "end");
    box.dispatchEvent(new Event("input", { bubbles: true }));
}"#;

/// Puts `text` where the cursor is in the message box `input` (its id).
pub(super) fn insert_text(input: &str, text: &str) {
    let eval = document::eval(INSERT);
    let _ = eval.send(input);
    let _ = eval.send(text);
}

/// Empties the file picker whose id is sent, so picking the same file again
/// still counts.
const CLEAR_FILES: &str = "const el = document.getElementById(await dioxus.recv()); if (el) el.value = '';";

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

/// The files attached to the message being written in `channel`: each
/// goes up as it's attached, and is discarded on the server if it's taken
/// off. Too many says so through `composing`.
#[derive(Clone, Copy)]
struct Attachments {
    list: Signal<Vec<Attached>>,
    next_key: Signal<u64>,
    channel: Uuid,
    composing: Mutation,
}

impl Attachments {
    fn add(self, files: Vec<FileData>) {
        let Attachments { mut list, mut next_key, channel, composing } = self;
        for file in files {
            let name = file.name();
            let key = *next_key.peek();
            next_key.set(key + 1);
            let kept = list.peek().iter().filter(|seen| seen.error.is_none()).count();
            if kept >= ChannelMessage::MAX_FILES {
                composing.fail(format!("A message can carry at most {} files", ChannelMessage::MAX_FILES));
                break;
            }
            if file.size() > ChannelFile::MAX_BYTES as u64 {
                let mb = ChannelFile::MAX_BYTES / (1024 * 1024);
                let error = Some(format!("Too big: files can be up to {mb} MB"));
                list.write().push(Attached { key, name, file: None, error });
                continue;
            }
            list.write().push(Attached { key, name: name.clone(), file: None, error: None });
            spawn(async move {
                let result = api::chats::upload_chat_file(channel, name, file.into()).await;
                let mut list = list.write();
                match (list.iter_mut().find(|seen| seen.key == key), result) {
                    (Some(entry), Ok(file)) => entry.file = Some(file),
                    (Some(entry), Err(err)) => entry.error = Some(capitalized(&error_text(&err))),
                    // Taken off while it went up: take it back.
                    (None, Ok(file)) => discard(channel, file.id),
                    (None, Err(_)) => {}
                }
            });
        }
    }

    fn remove(self, key: u64) {
        let mut list = self.list;
        let gone = {
            let mut list = list.write();
            list.iter().position(|seen| seen.key == key).map(|at| list.remove(at))
        };
        if let Some(file) = gone.and_then(|gone| gone.file) {
            discard(self.channel, file.id);
        }
    }
}

/// Takes back a file that went up for a message it won't be in.
fn discard(channel: Uuid, file: Uuid) {
    spawn(async move {
        let _ = api::chats::discard_chat_file(channel, file).await;
    });
}

/// The box: for the chat (`use_chat`), or with `thread`, a reply under
/// that message. `input` is its box's id (the file picker's adds `-file`);
/// `error` is where it says what went wrong; `onsent` hears each message
/// sent. With `typing`, others see when you're writing (`typing`). Shut
/// while you can't write (`ChatCtx::can_send`), and only text while you
/// can't do more (`ChatCtx::can_act`: a message request).
#[component]
pub(super) fn Composer(
    thread: Option<Uuid>,
    input: &'static str,
    placeholder: String,
    error: Signal<Option<String>>,
    onsent: EventHandler<ChannelMessage>,
    onup: EventHandler<()>,
    #[props(default)] typing: bool,
) -> Element {
    let chat = use_chat();
    let (id, me) = (chat.channel, chat.me);
    let can_send = (chat.can_send)();
    let can_act = (chat.can_act)();
    let file_input = format!("{input}-file");
    let mut draft = use_signal(String::new);
    let sending = use_signal(|| false);
    let composing = Mutation { busy: sending, error };
    let attachments = Attachments { list: use_signal(Vec::new), next_key: use_signal(|| 0), channel: id, composing };
    let mut attached = attachments.list;
    let mut refocus = use_signal(|| false);
    // Before the wasm loads, a submit would reload the page.
    let hydrated = crate::components::use_hydrated();
    // The @name being typed, and which suggestion is picked.
    let mut typed = use_signal(|| None::<Typed>);
    let mut chosen = use_signal(|| 0usize);
    // When the box last said you're typing, in milliseconds.
    let pinged = use_signal(|| 0i64);

    use_effect(move || {
        let _ = draft.read();
        fit_to_text(input);
    });
    // Sending disables the box, which drops focus; give it back.
    use_effect(move || {
        if !sending() && *refocus.peek() {
            refocus.set(false);
            eval_with(FOCUS, input);
        }
    });

    // Each file goes up as it's attached; sending waits for them.
    let attach = move |files: Vec<FileData>| attachments.add(files);
    let remove = move |key: u64| attachments.remove(key);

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
            composing.fail(capitalized(&err.0));
            return;
        }
        refocus.set(true);
        composing.run(api::chats::send_chat_message(id, body, files, thread), move |message| {
            crate::haptics::play(crate::haptics::Haptic::Light);
            draft.set(String::new());
            attached.set(Vec::new());
            onsent.call(message);
            // The server stopped it; the next keystroke says so again.
            let mut pinged = pinged;
            pinged.set(0);
        });
    };

    // Who can be mentioned: the chat's people.
    let people = chat.mentionable.read();
    let suggested = typed().map(|at| mention::candidates(&people, &at.query, me)).unwrap_or_default();
    drop(people);
    let picked_now = chosen().min(suggested.len().saturating_sub(1));
    // The @name being typed made `username`'s.
    let mut put_name = move |username: &str| {
        let Some(at) = typed.take() else {
            return;
        };
        let (text, caret) = mention::complete(&draft.peek(), &at, username);
        draft.set(text);
        mention::put_caret(input, caret);
    };
    let mut mention = {
        let suggested = suggested.clone();
        move |i: usize| {
            if let Some(username) = suggested.get(i).and_then(|person| person.username.as_deref()) {
                put_name(username);
            }
        }
    };
    // Enter (`ENTER`): the name picked, while names are offered; else send.
    let mut enter = move || {
        let offered = typed
            .peek()
            .as_ref()
            .map(|at| mention::candidates(&chat.mentionable.peek(), &at.query, me))
            .unwrap_or_default();
        let picked = (*chosen.peek()).min(offered.len().saturating_sub(1));
        match offered.get(picked).and_then(|person| person.username.as_deref()) {
            Some(username) => put_name(username),
            None => send(),
        }
    };
    use_future(move || async move {
        let mut keys = document::eval(ENTER);
        let _ = keys.send(input);
        while keys.recv::<String>().await.is_ok() {
            enter();
        }
    });
    // The emoji picker, put in this box.
    let emoji_for = try_use_context::<EmojiFor>().filter(|_| !cfg!(target_os = "ios"));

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
                if can_act {
                    take_dropped_files(&evt, attach);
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
                // The input itself takes the tap (a label around it), as
                // the iOS app's picker opens only for one: not for a
                // script's `click()` after it.
                if can_act {
                    label { class: "ch-attach", title: "Attach files",
                        Icon { paths: icon::PAPERCLIP, size: 20 }
                        input {
                            id: "{file_input}",
                            class: "visually-hidden",
                            r#type: "file",
                            multiple: true,
                            "aria-label": "Attach files",
                            disabled: sending() || !hydrated(),
                            onchange: {
                                let file_input = file_input.clone();
                                move |evt: FormEvent| {
                                    take_picked_files(&evt, attach);
                                    eval_with(CLEAR_FILES, &file_input);
                                }
                            },
                        }
                    }
                }
                textarea {
                    id: input,
                    class: "ch-input",
                    rows: "1",
                    placeholder: "{placeholder}",
                    disabled: sending() || !can_send,
                    maxlength: "{ChannelMessage::MAX_BODY}",
                    "aria-label": "{placeholder}",
                    value: "{draft}",
                    oninput: move |evt| {
                        if typing && can_act && !evt.value().trim().is_empty() {
                            typing::ping(id, pinged);
                        }
                        draft.set(evt.value());
                        spawn(async move {
                            let caret = mention::caret(input).await;
                            let found = mention::typed(&draft.peek(), caret);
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
                        if choosing && evt.key() == Key::Named(NamedKey::ArrowDown) {
                            evt.prevent_default();
                            chosen.set((picked_now + 1) % suggested.len());
                        } else if choosing && evt.key() == Key::Named(NamedKey::ArrowUp) {
                            evt.prevent_default();
                            chosen.set((picked_now + suggested.len() - 1) % suggested.len());
                        } else if choosing && plain && evt.key() == Key::Named(NamedKey::Tab) {
                            evt.prevent_default();
                            mention(picked_now);
                        } else if choosing && evt.key() == Key::Named(NamedKey::Escape) {
                            evt.prevent_default();
                            typed.set(None);
                        } else if evt.key() == Key::Named(NamedKey::ArrowUp) && draft.read().is_empty() && attached.read().is_empty() {
                            evt.prevent_default();
                            onup.call(());
                        }
                    },
                }
                if let Some(EmojiFor(mut target)) = emoji_for {
                    button {
                        class: "ch-attach ch-emoji",
                        r#type: "button",
                        title: "Add an emoji",
                        "aria-label": "Add an emoji",
                        disabled: sending() || !can_send || !hydrated(),
                        "popovertarget": COMPOSE_EMOJI,
                        onclick: move |_| target.set(Some(input)),
                        Icon { paths: icon::SMILE, size: 20 }
                    }
                }
                button {
                    class: "ch-send",
                    r#type: "submit",
                    title: "Send",
                    "aria-label": "Send",
                    disabled: sending() || empty || uploading || !hydrated() || !can_send,
                    Icon { paths: icon::SEND, size: 20 }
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
