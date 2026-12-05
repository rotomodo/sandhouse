//! The chat's rows and boxes (channel.css), for anything written like a
//! message: a post's comments and a work item's use them as the chat does.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    Avatar, ErrorLine, ago,
    icon::{self, Icon},
};
use crate::Route;
use models::user::PublicUser;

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

/// Whether a key sends what's typed: Enter, but not Shift Enter (a new
/// line) or while an IME is composing.
fn sends(event: &KeyboardEvent) -> bool {
    event.key() == Key::Named(NamedKey::Enter) && !event.modifiers().contains(Modifiers::SHIFT) && !event.is_composing()
}

/// One comment as a chat message (`ch-msg`): its author's photo and name,
/// linked to their profile ("A deleted account" with none), when, its
/// body (the children), and `tools`, the bar that shows on hover, or on
/// a touch screen once it's tapped (`on`; tapping calls `on_tap`). The
/// bar's buttons should stop their click going on to the row's.
#[component]
pub fn CommentRow(
    author: Option<PublicUser>,
    created_at: DateTime<Utc>,
    #[props(default)] edited: bool,
    on: bool,
    on_tap: EventHandler<()>,
    tools: Option<Element>,
    children: Element,
) -> Element {
    let when = created_at.format("%b %-d, %Y, %H:%M UTC").to_string();
    rsx! {
        div {
            class: if on { "ch-msg ch-msg-head ch-msg-on" } else { "ch-msg ch-msg-head" },
            onclick: move |_| on_tap.call(()),
            match &author {
                Some(user) => rsx! {
                    Link { class: "ch-msg-avatar", to: Route::Profile { handle: user.handle() }, tabindex: "-1", "aria-hidden": "true",
                        Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 36 }
                    }
                },
                None => rsx! { span { class: "ch-msg-avatar", "aria-hidden": "true" } },
            }
            div { class: "ch-msg-main",
                div { class: "ch-msg-meta",
                    match &author {
                        Some(user) => rsx! {
                            Link { class: "ch-msg-name", to: Route::Profile { handle: user.handle() }, "{user.display_name()}" }
                        },
                        None => rsx! { span { class: "ch-msg-name wi-prop-quiet", "A deleted account" } },
                    }
                    time { class: "ch-msg-time", datetime: "{created_at.to_rfc3339()}", title: "{when}", "{ago(created_at)}" }
                    if edited {
                        span { class: "ch-msg-edited", "(edited)" }
                    }
                }
                {children}
            }
            if let Some(tools) = tools {
                div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Comment actions", {tools} }
            }
        }
    }
}

/// The box to write a comment in, with its send button: it grows with its
/// text; Enter sends (`on_send`), Shift Enter starts a new line. `draft`
/// is the text, for the caller to clear once it's sent.
#[component]
pub fn CommentBox(
    draft: Signal<String>,
    /// Its placeholder, and the box's label.
    #[props(default = "Add a comment…".to_owned())]
    placeholder: String,
    max: usize,
    busy: bool,
    error: Option<String>,
    #[props(default)] class: &'static str,
    on_send: EventHandler<()>,
) -> Element {
    let mut draft = draft;
    // Sending before the page is live would post the form.
    let hydrated = crate::components::use_hydrated();

    rsx! {
        form {
            class: "comment-box {class}",
            onsubmit: move |event: FormEvent| {
                event.prevent_default();
                on_send.call(());
            },
            ErrorLine { error, class: "form-error ch-error" }
            div { class: "ch-box",
                textarea {
                    class: "ch-input",
                    rows: "1",
                    placeholder: "{placeholder}",
                    "aria-label": "{placeholder}",
                    maxlength: max as i64,
                    disabled: busy,
                    value: "{draft}",
                    oninput: move |event| draft.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if sends(&event) {
                            event.prevent_default();
                            on_send.call(());
                        }
                    },
                }
                button {
                    class: "ch-send",
                    r#type: "submit",
                    title: "Send",
                    "aria-label": "Send",
                    disabled: !hydrated() || busy || draft.read().trim().is_empty(),
                    Icon { paths: icon::SEND, size: 20 }
                }
            }
        }
    }
}

/// The box a message or comment of yours is edited in, in place of its
/// text: Enter saves (`onsave`, the trimmed text), Shift Enter starts a new
/// line, Esc cancels. `id` is the message's, for the box's own.
#[component]
pub fn EditBox(
    id: Uuid,
    body: String,
    max: usize,
    #[props(default = "Edit message")] label: &'static str,
    #[props(default)] busy: bool,
    oncancel: EventHandler<()>,
    onsave: EventHandler<String>,
) -> Element {
    let mut text = use_signal(|| body.clone());
    let save = move || onsave.call(text.peek().trim().to_owned());
    // Its own id: the same message can be edited in the channel and its
    // thread at once.
    let input = format!("ch-edit-{id}");
    use_effect({
        let input = input.clone();
        move || {
            let _ = document::eval(FOCUS_EDIT).send(input.clone());
        }
    });
    rsx! {
        div { class: "ch-edit",
            textarea {
                id: "{input}",
                class: "ch-input ch-edit-input",
                rows: "1",
                maxlength: max as i64,
                disabled: busy,
                "aria-label": label,
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
                onkeydown: move |evt: KeyboardEvent| {
                    if evt.key() == Key::Named(NamedKey::Escape) {
                        evt.prevent_default();
                        oncancel.call(());
                    } else if sends(&evt) {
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
