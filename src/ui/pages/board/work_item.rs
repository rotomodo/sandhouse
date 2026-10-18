//! `/boards/<id>/items/<number>`: one work item, Plane's peek overview as a
//! whole pane. Its title and description on the left, written in place
//! (the description is Markdown, shown rendered until you edit it), and its
//! properties down the right: state, priority, who's on it, when it's due,
//! and who added it when. On phones the properties go underneath.
//!
//! Every change saves the whole item straight away (`update_work_item`)
//! and says so quietly in the header; a failed save puts things back as
//! they were last saved and says why. "Move to trash" sends it to the
//! board's trash; opened from there, it says so, with Restore and Delete
//! for good, and can't be changed until it's put back. Viewers read it
//! only; the trash is for editors and up.

use chrono::NaiveDate;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    pages_space::when_edited,
    space::{SpaceIcon, space_route},
    use_board,
    work_items::{AssigneeSelect, PrioritySelect, StateSelect, is_overdue, today},
};
use crate::{
    api,
    models::{
        board::Permission,
        work_item::{WorkItem, WorkItemInput},
    },
    ui::{
        Route,
        components::{
            Avatar, Markdown, ago,
            icon::{self, Icon},
        },
        error_text,
    },
};

/// A clock face: when it was added and changed.
const CLOCK: &[&str] = &["M10 17a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z", "M10 6.5V10l2.5 1.5"];
/// Rising bars: priority.
const BARS: &[&str] = &["M4.5 15.5v-3", "M10 15.5v-6.5", "M15.5 15.5v-10"];

#[component]
pub fn WorkItemPage(id: Uuid, number: i32) -> Element {
    // Rendered on the server, so a shared link arrives filled in. `None`
    // is a number with no item behind it.
    let loaded = use_server_future(use_reactive!(|id, number| async move {
        match api::work_items::get_work_item(id, number).await {
            Ok(item) => Ok(Some(item)),
            Err(err) if err.status == StatusCode::NOT_FOUND => Ok(None),
            Err(err) => Err(error_text(&err)),
        }
    }))?;

    match &*loaded.read() {
        None => rsx! {
            ItemHeader { number, space: None }
            div { class: "bw-scroll", p { class: "feed-note", "Loading…" } }
        },
        Some(Ok(None)) => rsx! {
            document::Title { "No such work item · SandHouse" }
            ItemHeader { number, space: None }
            div { class: "bw-scroll",
                div { class: "wi-empty",
                    span { class: "wi-empty-icon", Icon { paths: icon::WORK_ITEMS, size: 28 } }
                    h2 { "No such work item" }
                    p { "There's no #{number} on this board. It may have been deleted for good." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id },
                        "Back to the board"
                    }
                }
            }
        },
        Some(Err(err)) => rsx! {
            ItemHeader { number, space: None }
            div { class: "bw-scroll", p { class: "feed-note feed-error", "Couldn't load #{number}: {err}" } }
        },
        // Keyed, so moving to another item starts fresh.
        Some(Ok(Some(item))) => rsx! {
            ItemView { key: "{id}-{number}", item: item.clone() }
        },
    }
}

/// "<todo board> › #n", and whatever actions there are.
#[component]
fn ItemHeader(number: i32, space: Option<Uuid>, actions: Option<Element>) -> Element {
    let ctx = use_board();
    let space = space.and_then(|space| ctx.space(space));
    rsx! {
        PaneHeader { actions,
            match space {
                Some(space) => rsx! {
                    SpaceIcon { space: space.clone(), size: 16 }
                    Link { to: space_route(&space), "{space.title}" }
                },
                None => rsx! {
                    Icon { paths: icon::WORK_ITEMS, size: 16 }
                    span { "Work items" }
                },
            }
            Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
            span { class: "wi-crumb-current", "#{number}" }
        }
    }
}

/// How the last save went, for the header.
#[derive(Clone, PartialEq)]
enum SaveStatus {
    Idle,
    Saving,
    Saved,
    Failed(String),
}

/// The open item, as shown and as last saved, and the saving of changes to
/// it.
#[derive(Clone, Copy, PartialEq)]
struct Editor {
    board: Uuid,
    number: i32,
    /// Whether you may change it (`Permission::Edit`); viewers read only.
    can_edit: bool,
    /// As shown: changes land here first.
    item: Signal<WorkItem>,
    /// As last saved, to go back to if a save fails.
    saved: Signal<WorkItem>,
    /// Bumped by every save, so only the latest one's answer is shown.
    seq: Signal<u64>,
    status: Signal<SaveStatus>,
}

impl Editor {
    /// Changes the item and saves the whole of it. Returns whether it was
    /// sent: not if nothing changed, or the change doesn't pass the checks.
    fn save(mut self, change: impl FnOnce(&mut WorkItem)) -> bool {
        if !self.can_edit {
            return false;
        }
        if self.item.peek().trashed_at.is_some() {
            self.status.set(SaveStatus::Failed("it's in the trash; restore it to change it".into()));
            return false;
        }
        let mut next = self.item.peek().clone();
        change(&mut next);
        if next == *self.item.peek() {
            return false;
        }
        let input = WorkItemInput::from_item(&next).trimmed();
        if let Err(err) = input.validate() {
            self.status.set(SaveStatus::Failed(err));
            return false;
        }
        self.item.set(next);
        let mine = *self.seq.peek() + 1;
        self.seq.set(mine);
        self.status.set(SaveStatus::Saving);
        spawn(async move {
            let result = api::work_items::update_work_item(self.board, self.number, input).await;
            let latest = *self.seq.peek() == mine;
            match result {
                Ok(item) => {
                    self.saved.set(item.clone());
                    if latest {
                        self.item.set(item);
                        self.status.set(SaveStatus::Saved);
                    }
                }
                Err(err) => {
                    if latest {
                        let saved = self.saved.peek().clone();
                        self.item.set(saved);
                        self.status.set(SaveStatus::Failed(error_text(&err)));
                    }
                }
            }
        });
        true
    }
}

#[component]
fn ItemView(item: WorkItem) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let number = item.number;
    let editor = Editor {
        board,
        number,
        can_edit: ctx.can(Permission::Edit),
        item: use_signal(|| item.clone()),
        saved: use_signal(|| item.clone()),
        seq: use_signal(|| 0),
        status: use_signal(|| SaveStatus::Idle),
    };
    let mut status = editor.status;
    let mut busy = use_signal(|| false);
    let space = item.space_id;
    let can_delete = ctx.can(Permission::Delete);

    let trash = move |_| {
        busy.set(true);
        spawn(async move {
            match api::work_items::trash_work_item(board, number).await {
                Ok(()) => {
                    navigator().push(Route::SpacePage { id: board, space, layout: String::new() });
                }
                Err(err) => {
                    status.set(SaveStatus::Failed(error_text(&err)));
                    busy.set(false);
                }
            }
        });
    };

    let current = editor.item.read().clone();
    let note = match status() {
        SaveStatus::Idle | SaveStatus::Failed(_) => "",
        SaveStatus::Saving => "Saving…",
        SaveStatus::Saved => "Saved",
    };
    let actions = match current.trashed_at {
        None => rsx! {
            span { class: "wi-saved", role: "status", "{note}" }
            if can_delete {
                button {
                    class: "button button-ghost button-small wi-delete",
                    r#type: "button",
                    disabled: busy(),
                    onclick: trash,
                    Icon { paths: icon::TRASH, size: 16 }
                    "Move to trash"
                }
            }
        },
        Some(_) => rsx! {},
    };
    let title = if current.title.is_empty() { format!("#{number}") } else { format!("#{number} {}", current.title) };

    rsx! {
        document::Title { "{title} · Work items · SandHouse" }
        ItemHeader { number, space: Some(space), actions }
        if let Some(at) = current.trashed_at {
            TrashedBanner { editor, when: when_edited(&ago(at)), can_delete }
        }
        div { class: "bw-scroll wi-detail",
            div { class: "wi-detail-main",
                span { class: "wi-detail-id", "#{number}" }
                if let SaveStatus::Failed(err) = status() {
                    p { class: "wi-error wi-detail-error", role: "alert",
                        span { "Couldn't save that: {err}" }
                        button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                            onclick: move |_| status.set(SaveStatus::Idle),
                            Icon { paths: icon::CLOSE, size: 14 }
                        }
                    }
                }
                TitleField { editor, saved_title: current.title.clone() }
                Description { editor, source: current.description.clone() }
            }
            Properties { editor, item: current }
        }
    }
}

/// Atop an item in the trash: when it went, and Restore or Delete for good
/// (which asks first).
#[component]
fn TrashedBanner(editor: Editor, when: String, can_delete: bool) -> Element {
    let Editor { board, number, .. } = editor;
    let mut status = editor.status;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::work_items::restore_work_item(board, number).await {
                Ok(()) => {
                    let (mut item, mut saved) = (editor.item, editor.saved);
                    item.write().trashed_at = None;
                    saved.write().trashed_at = None;
                    status.set(SaveStatus::Idle);
                }
                Err(err) => status.set(SaveStatus::Failed(error_text(&err))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::work_items::delete_work_item(board, number).await {
                Ok(()) => {
                    navigator().replace(Route::Trash { id: board });
                }
                Err(err) => {
                    status.set(SaveStatus::Failed(error_text(&err)));
                    busy.set(false);
                    confirming.set(false);
                }
            }
        });
    };

    rsx! {
        div { class: "wk-trashed-banner", role: "status",
            Icon { paths: icon::TRASH, size: 16 }
            span { class: "wk-trashed-text", "This work item was moved to the trash {when}." }
            if !can_delete {
            } else if confirming() {
                span { class: "wk-confirm", "Delete #{number} for good?" }
                button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                    if busy() { "Deleting…" } else { "Delete" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
            } else {
                button { class: "button button-primary button-small", r#type: "button", disabled: busy(), onclick: restore,
                    Icon { paths: icon::RESTORE, size: 14 }
                    "Restore"
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true),
                    "Delete for good"
                }
            }
        }
    }
}

/// Fits a textarea to its text: no inner scrollbar, however long it gets.
fn grow(id: &str) {
    document::eval(&format!(
        "requestAnimationFrame(() => {{
            const el = document.getElementById({id:?});
            if (el) {{ el.style.height = 'auto'; el.style.height = el.scrollHeight + 'px'; }}
        }})"
    ));
}

/// The title, big and borderless, written in place: saved on Enter or on
/// leaving it, put back on Esc.
#[component]
fn TitleField(editor: Editor, saved_title: String) -> Element {
    let mut draft = use_signal(|| saved_title.clone());
    let mut focused = use_signal(|| false);
    // Picks up the title as saved (or put back), unless you're typing.
    use_effect(use_reactive!(|saved_title| {
        if !*focused.peek() {
            draft.set(saved_title);
        }
        grow("wi-title");
    }));

    let mut commit = move || {
        let title = draft.read().trim().to_owned();
        if title.is_empty() {
            // Not an error worth showing: just keep what it was.
            draft.set(editor.item.peek().title.clone());
            grow("wi-title");
            return;
        }
        draft.set(title.clone());
        editor.save(|item| item.title = title);
    };

    rsx! {
        textarea {
            id: "wi-title",
            class: "wi-title",
            rows: "1",
            value: "{draft}",
            placeholder: "Title",
            maxlength: WorkItemInput::MAX_TITLE as i64,
            readonly: !editor.can_edit,
            "aria-label": "Title",
            oninput: move |event| {
                // No line breaks in a title, even pasted ones.
                draft.set(event.value().replace(['\r', '\n'], " "));
                grow("wi-title");
            },
            onfocus: move |_| focused.set(true),
            onblur: move |_| {
                focused.set(false);
                commit();
            },
            onkeydown: move |event| {
                match event.key() {
                    Key::Enter => {
                        event.prevent_default();
                        document::eval("document.getElementById('wi-title')?.blur()");
                    }
                    Key::Escape => {
                        draft.set(editor.item.peek().title.clone());
                        grow("wi-title");
                        document::eval("document.getElementById('wi-title')?.blur()");
                    }
                    _ => {}
                }
            },
        }
    }
}

/// The description: rendered Markdown, or a box to write it in after Edit.
#[component]
fn Description(editor: Editor, source: String) -> Element {
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);

    let mut start = move || {
        draft.set(editor.item.peek().description.clone());
        editing.set(true);
    };
    // Stays open if the save is refused (too long, say), so nothing's lost.
    let mut save = move || {
        let description = draft.read().clone();
        let unchanged = description == editor.item.peek().description;
        if unchanged || editor.save(|item| item.description = description) {
            editing.set(false);
        }
    };

    if editing() {
        return rsx! {
            div { class: "wi-desc wi-desc-editing",
                textarea {
                    id: "wi-desc-input",
                    class: "wi-desc-input",
                    rows: "8",
                    value: "{draft}",
                    placeholder: "Add a description… (Markdown works)",
                    maxlength: WorkItemInput::MAX_DESCRIPTION as i64,
                    "aria-label": "Description",
                    onmounted: move |event| async move {
                        grow("wi-desc-input");
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| {
                        draft.set(event.value());
                        grow("wi-desc-input");
                    },
                    onkeydown: move |event| {
                        let mods = event.modifiers();
                        if event.key() == Key::Enter && (mods.contains(Modifiers::CONTROL) || mods.contains(Modifiers::META)) {
                            event.prevent_default();
                            save();
                        } else if event.key() == Key::Escape {
                            editing.set(false);
                        }
                    },
                }
                div { class: "wi-desc-actions",
                    span { class: "wi-desc-hint", "Markdown works. Ctrl+Enter saves." }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| editing.set(false), "Cancel" }
                    button { class: "button button-primary button-small", r#type: "button", onclick: move |_| save(), "Save" }
                }
            }
        };
    }

    rsx! {
        div { class: "wi-desc",
            div { class: "wi-desc-head",
                h2 { class: "wi-desc-label", "Description" }
                if editor.can_edit {
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        "aria-label": "Edit the description",
                        onclick: move |_| start(),
                        Icon { paths: icon::PENCIL, size: 14 }
                        "Edit"
                    }
                }
            }
            Markdown { source, empty: if editor.can_edit { "Add a description…" } else { "No description." } }
        }
    }
}

/// The properties panel: a label column and a control for each.
#[component]
fn Properties(editor: Editor, item: WorkItem) -> Element {
    let members = use_board().board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today());
    let due_value = item.due_on.map(|due| due.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let created = item.created_at.format("%b %-d, %Y, %H:%M UTC").to_string();
    let updated = item.updated_at.format("%b %-d, %Y, %H:%M UTC").to_string();

    rsx! {
        aside { class: "wi-props-panel", "aria-label": "Properties",
            h2 { class: "wi-props-title", "Properties" }
            // Viewers see them, but can't open them.
            dl { class: "wi-prop-list", "inert": if !editor.can_edit { "true" },
                PropRow { icon: icon::WORK_ITEMS, label: "State",
                    StateSelect { value: item.state, onchange: move |to| { editor.save(|item| item.state = to); } }
                }
                PropRow { icon: BARS, label: "Priority",
                    PrioritySelect { value: item.priority, onchange: move |to| { editor.save(|item| item.priority = to); } }
                }
                PropRow { icon: icon::PERSON, label: "Assignee",
                    AssigneeSelect { value: item.assignee.clone(), members,
                        onchange: move |to| { editor.save(|item| item.assignee = to); },
                    }
                }
                PropRow { icon: icon::CALENDAR, label: "Due date",
                    span { class: if overdue { "wi-due wi-due-overdue" } else { "wi-due" },
                        input {
                            class: "wi-due-input",
                            r#type: "date",
                            value: "{due_value}",
                            "aria-label": "Due date",
                            onchange: move |event| {
                                let due = parse_date(&event.value());
                                editor.save(|item| item.due_on = due);
                            },
                        }
                        if item.due_on.is_some() {
                            button {
                                class: "wi-icon-button",
                                r#type: "button",
                                title: "Clear the due date",
                                "aria-label": "Clear the due date",
                                onclick: move |_| { editor.save(|item| item.due_on = None); },
                                Icon { paths: icon::CLOSE, size: 14 }
                            }
                        }
                        if overdue {
                            span { class: "wi-due-note", "Overdue" }
                        }
                    }
                }
                PropRow { icon: icon::PERSON, label: "Created by",
                    if let Some(user) = &item.created_by {
                        Link { class: "wi-person", to: Route::Profile { handle: user.handle() },
                            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 20 }
                            span { "{user.display_name()}" }
                        }
                    } else {
                        span { class: "wi-prop-quiet", "A deleted account" }
                    }
                }
                PropRow { icon: CLOCK, label: "Created",
                    span { class: "wi-prop-quiet", title: "{created}", "{ago(item.created_at)}" }
                }
                PropRow { icon: CLOCK, label: "Updated",
                    span { class: "wi-prop-quiet", title: "{updated}", "{ago(item.updated_at)}" }
                }
            }
        }
    }
}

#[component]
fn PropRow(icon: &'static [&'static str], label: &'static str, children: Element) -> Element {
    rsx! {
        div { class: "wi-prop",
            dt { class: "wi-prop-label",
                Icon { paths: icon, size: 16 }
                "{label}"
            }
            dd { class: "wi-prop-value", {children} }
        }
    }
}

/// A date input's value: `YYYY-MM-DD`, or empty for none.
fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_inputs_parse() {
        assert_eq!(parse_date("2026-10-14"), NaiveDate::from_ymd_opt(2026, 10, 14));
        assert_eq!(parse_date(""), None);
        assert_eq!(parse_date("not a date"), None);
    }
}
