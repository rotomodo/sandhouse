//! A work item's comments, under its checklists, Linear style: a thread,
//! oldest first, each with its author, when, and (for its author) Edit and
//! Delete; editors can delete anyone's. A box at the end adds one (Ctrl or
//! ⌘ Enter sends); @mentioning someone tells them in their inbox, as it
//! does whoever's on the item. Comments are Markdown.
//!
//! Others' comments come in with the item's other changes
//! (`CommentsState::fetch`, called from `work_item.rs`).

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use super::use_board;
use crate::{
    Route,
    components::{
        Avatar, ErrorLine, Markdown, ago,
        icon::{self, Icon},
    },
    error_text,
    shell::use_me,
};
use models::{board::Permission, work_item::Comment};

/// An item's comments as shown. `Copy`, so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct CommentsState {
    board: Uuid,
    number: i32,
    /// The item page's, which saves run in: a comment's own buttons start
    /// them, and it may be gone before they're done.
    scope: ScopeId,
    /// `None` until they're in.
    list: Signal<Option<Vec<Comment>>>,
    saving: Signal<u32>,
    error: Signal<Option<String>>,
}

pub(super) fn use_comments(board: Uuid, number: i32) -> CommentsState {
    let state = CommentsState {
        board,
        number,
        scope: current_scope_id(),
        list: use_signal(|| None),
        saving: use_signal(|| 0),
        error: use_signal(|| None),
    };
    use_future(move || async move { state.fetch().await });
    state
}

impl CommentsState {
    /// Fetches them again, unless a change of ours is on its way.
    pub(super) async fn fetch(self) {
        let mut list = self.list;
        if let Ok(fresh) = api::work_items::list_comments(self.board, self.number).await
            && *self.saving.peek() == 0
            && list.peek().as_ref() != Some(&fresh)
        {
            list.set(Some(fresh));
        }
    }

    /// Sends a new one, and shows it once the server has it.
    async fn add(self, body: String) -> Result<(), String> {
        let body = body.trim().to_owned();
        Comment::validate_body(&body)?;
        let mut saving = self.saving;
        saving += 1;
        let added = api::work_items::add_comment(self.board, self.number, body).await;
        saving -= 1;
        let added = added.map_err(|err| error_text(&err))?;
        let mut list = self.list;
        list.write().get_or_insert_with(Vec::new).push(added);
        Ok(())
    }

    /// Saves a new text for one of yours.
    async fn edit(self, id: Uuid, body: String) -> Result<(), String> {
        let body = body.trim().to_owned();
        Comment::validate_body(&body)?;
        let mut saving = self.saving;
        saving += 1;
        let saved = api::work_items::edit_comment(self.board, self.number, id, body).await;
        saving -= 1;
        let saved = saved.map_err(|err| error_text(&err))?;
        let mut list = self.list;
        if let Some(slot) = list.write().iter_mut().flatten().find(|comment| comment.id == id) {
            *slot = saved;
        }
        Ok(())
    }

    /// Takes it away at once, and back if the delete fails.
    fn delete(self, id: Uuid) {
        let (mut list, mut saving, mut error) = (self.list, self.saving, self.error);
        if let Some(comments) = list.write().as_mut() {
            comments.retain(|comment| comment.id != id);
        }
        saving += 1;
        Runtime::current().in_scope(self.scope, || {
            spawn(async move {
                let result = api::work_items::delete_comment(self.board, self.number, id).await;
                saving -= 1;
                if let Err(err) = result {
                    error.set(Some(error_text(&err)));
                    self.fetch().await;
                }
            });
        });
    }
}

/// The thread and, for those who can comment, the box to add to it.
#[component]
pub(super) fn Comments(state: CommentsState, space: Uuid, editable: bool) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let can_delete_any = ctx.can_in(space, Permission::Delete);
    let list = state.list.read().clone();
    let mut error = state.error;
    let Some(list) = list else {
        return rsx! {};
    };
    if list.is_empty() && !editable {
        return rsx! {};
    }

    rsx! {
        section { class: "wi-comments", "aria-labelledby": "wi-comments-label",
            div { class: "wi-desc-head",
                h2 { id: "wi-comments-label", class: "wi-desc-label",
                    "Comments"
                    if !list.is_empty() {
                        span { class: "wi-subs-count", " {list.len()}" }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "wi-error wi-detail-error", role: "alert",
                    span { "Couldn't do that: {err}" }
                    button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                        onclick: move |_| error.set(None),
                        Icon { paths: icon::CLOSE, size: 14 }
                    }
                }
            }
            ol { class: "wi-comment-list",
                for comment in list {
                    CommentRow {
                        key: "{comment.id}",
                        state,
                        mine: comment.author.as_ref().map(|user| user.id) == me && me.is_some(),
                        can_delete: can_delete_any,
                        editable,
                        comment,
                    }
                }
            }
            if editable {
                Composer { state }
            }
        }
    }
}

/// One comment: who and when, its text, and Edit and Delete where they
/// may.
#[component]
fn CommentRow(state: CommentsState, comment: Comment, mine: bool, can_delete: bool, editable: bool) -> Element {
    let id = comment.id;
    let mut editing = use_signal(|| false);
    let mut asking = use_signal(|| false);
    let when = comment.created_at.format("%b %-d, %Y, %H:%M UTC").to_string();

    rsx! {
        li { class: "wi-comment",
            div { class: "wi-comment-head",
                match &comment.author {
                    Some(user) => rsx! {
                        Link { class: "wi-person", to: Route::Profile { handle: user.handle() },
                            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 20 }
                            span { class: "wi-comment-author", "{user.display_name()}" }
                        }
                    },
                    None => rsx! { span { class: "wi-prop-quiet", "A deleted account" } },
                }
                span { class: "wi-comment-when", title: "{when}", "{ago(comment.created_at)}" }
                if comment.edited_at.is_some() {
                    span { class: "wi-comment-when", "(edited)" }
                }
                if editable && !editing() {
                    span { class: "wi-comment-actions",
                        if mine {
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| editing.set(true), "Edit" }
                        }
                        if mine || can_delete {
                            if asking() {
                                button { class: "button button-danger button-small", r#type: "button", onclick: move |_| state.delete(id), "Delete" }
                                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| asking.set(false), "Cancel" }
                            } else {
                                button { class: "button button-ghost button-small wi-delete", r#type: "button", onclick: move |_| asking.set(true), "Delete" }
                            }
                        }
                    }
                }
            }
            if editing() {
                EditComment { state, id, body: comment.body.clone(), on_done: move |_| editing.set(false) }
            } else {
                div { class: "wi-comment-body", Markdown { source: comment.body.clone() } }
            }
        }
    }
}

/// What's typed into a comment box, and sending it with Ctrl or ⌘ Enter.
fn sends(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    event.key() == Key::Enter && (modifiers.ctrl() || modifiers.meta())
}

/// The box for a new comment.
#[component]
fn Composer(state: CommentsState) -> Element {
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut send = move || {
        if busy() || draft.read().trim().is_empty() {
            return;
        }
        let body = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match state.add(body).await {
                Ok(()) => {
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };

    rsx! {
        form {
            class: "wi-comment-new",
            onsubmit: move |event| {
                event.prevent_default();
                send();
            },
            textarea {
                class: "input wi-comment-input",
                rows: "3",
                value: "{draft}",
                placeholder: "Leave a comment. @name tells them.",
                maxlength: Comment::MAX_BODY as i64,
                "aria-label": "New comment",
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    if sends(&event) {
                        event.prevent_default();
                        send();
                    }
                },
            }
            div { class: "wi-comment-send",
                ErrorLine { error: error(), class: "wi-quick-error" }
                button {
                    class: "button button-primary button-small",
                    r#type: "submit",
                    disabled: busy() || draft.read().trim().is_empty(),
                    title: "Comment (Ctrl Enter)",
                    if busy() { "Sending…" } else { "Comment" }
                }
            }
        }
    }
}

/// A comment of yours being changed: Save, or Cancel (Esc).
#[component]
fn EditComment(state: CommentsState, id: Uuid, body: String, on_done: EventHandler<()>) -> Element {
    let mut draft = use_signal(|| body.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut save = move || {
        if busy() {
            return;
        }
        let body = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match state.edit(id, body).await {
                Ok(()) => on_done.call(()),
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };

    rsx! {
        form {
            class: "wi-comment-new",
            onsubmit: move |event| {
                event.prevent_default();
                save();
            },
            textarea {
                class: "input wi-comment-input",
                rows: "3",
                value: "{draft}",
                maxlength: Comment::MAX_BODY as i64,
                "aria-label": "Comment",
                onmounted: move |event| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    if sends(&event) {
                        event.prevent_default();
                        save();
                    } else if event.key() == Key::Escape {
                        on_done.call(());
                    }
                },
            }
            div { class: "wi-comment-send",
                ErrorLine { error: error(), class: "wi-quick-error" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                    if busy() { "Saving…" } else { "Save" }
                }
            }
        }
    }
}
