//! A work item's comments, under its checklists, dressed as the chat is
//! (channel.css): a thread, oldest first, each a message row with its
//! photo, name and when, and a bar on hover (a tap, on touch screens) to
//! edit your own or delete it; editors can delete anyone's. The chat's box
//! at the end adds one (Enter sends, Shift Enter for a new line);
//! @mentioning someone tells them in their inbox, as it does whoever's on
//! the item. Comments are Markdown.
//!
//! They come with the item's page (`ItemPage`), and others' with the
//! item's other changes after (`CommentsState::took`, from `work_item.rs`).

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use super::use_board;
use crate::{
    Route,
    components::{
        Avatar, CommentBox, EditBox, Markdown, ago,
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
    list: Signal<Vec<Comment>>,
    saving: Signal<u32>,
    error: Signal<Option<String>>,
}

/// `comments`: as they came with the item's page.
pub(super) fn use_comments(board: Uuid, number: i32, comments: Vec<Comment>) -> CommentsState {
    CommentsState {
        board,
        number,
        scope: current_scope_id(),
        list: use_signal(|| comments),
        saving: use_signal(|| 0),
        error: use_signal(|| None),
    }
}

impl CommentsState {
    /// Fetches them again, after one of ours went wrong.
    async fn fetch(self) {
        if let Ok(fresh) = api::work_items::list_comments(self.board, self.number).await {
            self.took(fresh);
        }
    }

    /// As shown now (and re-run on changes).
    pub(super) fn shown(self) -> Vec<Comment> {
        self.list.read().clone()
    }

    /// Shows them as fetched, unless a change of ours is on its way.
    pub(super) fn took(self, fresh: Vec<Comment>) {
        let mut list = self.list;
        if *self.saving.peek() == 0 && *list.peek() != fresh {
            list.set(fresh);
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
        list.write().push(added);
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
        if let Some(slot) = list.write().iter_mut().find(|comment| comment.id == id) {
            *slot = saved;
        }
        Ok(())
    }

    /// Takes it away at once, and back if the delete fails.
    fn delete(self, id: Uuid) {
        let (mut list, mut saving, mut error) = (self.list, self.saving, self.error);
        list.write().retain(|comment| comment.id != id);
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
    // The comment last tapped, whose bar a touch screen shows.
    let mut active = use_signal(|| None::<Uuid>);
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
            if !list.is_empty() {
                div { class: "wi-comment-list", role: "log", "aria-labelledby": "wi-comments-label",
                    for comment in list {
                        CommentRow {
                            key: "{comment.id}",
                            state,
                            mine: me.is_some() && comment.author.as_ref().map(|user| user.id) == me,
                            can_delete: can_delete_any,
                            editable,
                            on: active() == Some(comment.id),
                            on_tap: move |id: Uuid| active.set((active() != Some(id)).then_some(id)),
                            comment,
                        }
                    }
                }
            }
            if editable {
                Composer { state }
            }
        }
    }
}

/// One comment, as a chat message: who and when, its text, and its bar,
/// with Edit for its author and Delete where they may.
#[component]
fn CommentRow(
    state: CommentsState,
    comment: Comment,
    mine: bool,
    can_delete: bool,
    editable: bool,
    /// Tapped, so a touch screen shows its bar.
    on: bool,
    on_tap: EventHandler<Uuid>,
) -> Element {
    let id = comment.id;
    let mut editing = use_signal(|| false);
    let mut saving = use_signal(|| false);
    let when = comment.created_at.format("%b %-d, %Y, %H:%M UTC").to_string();
    let save = move |body: String| {
        if saving() {
            return;
        }
        saving.set(true);
        let mut error = state.error;
        spawn(async move {
            match state.edit(id, body).await {
                Ok(()) => editing.set(false),
                Err(err) => error.set(Some(err)),
            }
            saving.set(false);
        });
    };
    let tools = editable && !editing() && (mine || can_delete);

    rsx! {
        div {
            class: if on { "ch-msg ch-msg-head ch-msg-on" } else { "ch-msg ch-msg-head" },
            onclick: move |_| on_tap.call(id),
            match &comment.author {
                Some(user) => rsx! {
                    Link { class: "ch-msg-avatar", to: Route::Profile { handle: user.handle() }, tabindex: "-1", "aria-hidden": "true",
                        Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 36 }
                    }
                },
                None => rsx! { span { class: "ch-msg-avatar", "aria-hidden": "true" } },
            }
            div { class: "ch-msg-main",
                div { class: "ch-msg-meta",
                    match &comment.author {
                        Some(user) => rsx! {
                            Link { class: "ch-msg-name", to: Route::Profile { handle: user.handle() }, "{user.display_name()}" }
                        },
                        None => rsx! { span { class: "ch-msg-name wi-prop-quiet", "A deleted account" } },
                    }
                    time { class: "ch-msg-time", datetime: "{comment.created_at.to_rfc3339()}", title: "{when}", "{ago(comment.created_at)}" }
                    if comment.edited_at.is_some() {
                        span { class: "ch-msg-edited", "(edited)" }
                    }
                }
                if editing() {
                    EditBox {
                        id,
                        body: comment.body.clone(),
                        max: Comment::MAX_BODY,
                        label: "Edit comment",
                        busy: saving(),
                        oncancel: move |_| editing.set(false),
                        onsave: save,
                    }
                } else {
                    div { class: "ch-msg-body wi-comment-body", Markdown { source: comment.body.clone() } }
                }
            }
            if tools {
                div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Comment actions",
                    if mine {
                        button {
                            class: "ch-tool",
                            r#type: "button",
                            title: "Edit comment",
                            "aria-label": "Edit comment",
                            onclick: move |event| {
                                event.stop_propagation();
                                editing.set(true);
                            },
                            Icon { paths: icon::PENCIL, size: 16 }
                        }
                    }
                    button {
                        class: "ch-tool ch-tool-delete",
                        r#type: "button",
                        title: "Delete comment",
                        "aria-label": "Delete comment",
                        onclick: move |event| {
                            event.stop_propagation();
                            state.delete(id);
                        },
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
        }
    }
}

/// The chat's box, for a new comment on the item.
#[component]
fn Composer(state: CommentsState) -> Element {
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let send = move |_| {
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
        CommentBox {
            draft,
            placeholder: "Leave a comment…",
            max: Comment::MAX_BODY,
            busy: busy(),
            error: error(),
            class: "wi-comment-new",
            on_send: send,
        }
    }
}
