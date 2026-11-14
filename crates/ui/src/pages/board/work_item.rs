//! `/boards/<id>/items/<number>`: one work item, Plane's peek overview as a
//! whole pane. Its title and description on the left, written in place
//! (the description is Markdown, styled as it's typed, in the editor
//! pages use, `components::editor`), with its checklists under them
//! (`subitems.rs`) and then its comments (`item_comments.rs`), and its
//! properties down the right: state, priority, who's on it, labels, when
//! it's due, its cycle, and who added it when. On phones the properties go
//! underneath. Linear's keys open the menus: `S` state, `P` priority, `A`
//! assignee, `L` labels; `M` goes to the comment box.
//!
//! What people write (its title, description and checklists) is the item's
//! body, a document on the device (`WORK_ITEM`, `device_docs`): written
//! there, offline too, and sent with the board's next push. The
//! description is edited together, as pages are (`SharedText`). The rest
//! is its row's: each field saves on its own as it's changed
//! (`change_work_item`), so it never touches the others, and a failed save
//! puts just that one back and says why. Others' changes come in as
//! they're made (the board's pulls for the body; the gateway's
//! `Topic::WorkItem`, or every few seconds without it, for the row).
//! "Move to trash" sends it to the board's trash; opened from there, it
//! says so, with Restore and Delete for good, and can't be changed until
//! it's put back. Viewers read it only; the trash is for editors and up.

use chrono::NaiveDate;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    item_comments::{Comments, use_comments},
    pages_space::when_edited,
    shared_text::{Hooks, SharedText, use_shared_text},
    space::{SpaceIcon, space_route},
    subitems::{SubItems, use_subitems},
    use_board,
    work_items::{AssigneeSelect, CycleSelect, LabelSelect, PrioritySelect, StateSelect, is_overdue, today},
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Avatar, EmptyState, LoadError, Loading, TrashedBanner, ago,
        editor::LiveEditor,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        open_menu,
        pictures::{PictureTarget, use_pictures},
        use_mutation, use_shortcuts,
    },
    device_docs::use_doc,
    error_text,
    gateway::use_topic,
    keyed,
};
use models::{
    board::Permission,
    collab::DocOf,
    gateway::Topic,
    item::{ItemKind, ItemRef},
    user::PublicUser,
    work_item::{ItemPage, Label, WORK_ITEM, WorkItem, WorkItemBody, WorkItemChange, WorkItemInput},
};

/// How often the row's fields, comments and cycles are fetched while the
/// gateway isn't telling.
const CHECK_MS: u32 = 4_000;

/// A clock face: when it was added and changed.
const CLOCK: &[&str] = &["M10 17a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z", "M10 6.5V10l2.5 1.5"];
/// Rising bars: priority.
const BARS: &[&str] = &["M4.5 15.5v-3", "M10 15.5v-6.5", "M15.5 15.5v-10"];

#[component]
pub fn WorkItemPage(id: Uuid, number: i32) -> Element {
    // Rendered on the server, so a shared link arrives filled in; an item
    // seen before shows at once, from the cache, and `ItemView` fetches it
    // again. The item, its comments and its todo board's menus in one
    // request (`ItemPage`). `None` is a number with no item behind it, not
    // kept.
    let loaded = use_cached(
        (id, number),
        |(id, number)| CacheKey::WorkItem(*id, *number),
        |found: &Option<ItemPage>| found.is_some(),
        |(id, number)| async move {
            match api::work_items::open_work_item(id, number).await {
                Ok(page) => Ok(Some(page)),
                Err(err) if err.status == StatusCode::NOT_FOUND => Ok(None),
                Err(err) => Err(error_text(&err)),
            }
        },
    )?;
    let stale = loaded.stale;

    match &loaded.result {
        None => rsx! {
            ItemHeader { number, space: None }
            div { class: "bw-scroll", Loading {} }
        },
        Some(Ok(None)) => rsx! {
            document::Title { "No such work item · SandHouse" }
            ItemHeader { number, space: None }
            div { class: "bw-scroll",
                EmptyState { icon: icon::WORK_ITEMS, title: "No such work item", class: "wi-empty", icon_size: 28,
                    action: rsx! { Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" } },
                    "There's no #{number} on this board. It may have been deleted for good."
                }
            }
        },
        Some(Err(err)) => rsx! {
            ItemHeader { number, space: None }
            div { class: "bw-scroll", LoadError { what: format!("load #{number}"), err } }
        },
        // Keyed, so moving to another item starts fresh.
        Some(Ok(Some(page))) => keyed(rsx! {
            ItemView { key: "{id}-{number}", page: page.clone(), stale }
        }),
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

/// The open item as shown, and the saving of changes to its fields, each
/// on its own. `Copy`, so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
struct Editor {
    board: Uuid,
    number: i32,
    /// Whether you may change it (`Permission::Edit`); viewers read only.
    can_edit: bool,
    /// As shown: changes land here first. Its description isn't read from
    /// here: that's `text`'s.
    item: Signal<WorkItem>,
    /// Field changes on their way, so a fetch of the item doesn't put back
    /// what one's about to change.
    saving: Signal<u32>,
    status: Signal<SaveStatus>,
}

impl Editor {
    /// Changes one of the row's fields, shown at once, and saves just that
    /// one, so it never touches the others or the body (or anyone else's
    /// changes to them). A failed save puts that field back. `assignee` is
    /// who a `WorkItemChange::Assignee` names, to show.
    fn change(self, change: WorkItemChange, assignee: Option<PublicUser>) {
        let (mut item, mut saving, mut status) = (self.item, self.saving, self.status);
        if !self.can_edit {
            return;
        }
        if item.peek().trashed_at.is_some() {
            return status.set(SaveStatus::Failed("it's in the trash; restore it to change it".into()));
        }
        let change = change.trimmed();
        if let Err(err) = change.validate() {
            return status.set(SaveStatus::Failed(err));
        }
        let before = item.peek().clone();
        let mut next = before.clone();
        change.apply_to(&mut next, assignee);
        if next == before {
            return;
        }
        item.set(next);
        saving += 1;
        status.set(SaveStatus::Saving);
        spawn(async move {
            let result = api::work_items::change_work_item(self.board, self.number, change.clone()).await;
            saving -= 1;
            match result {
                Ok(saved) => {
                    // Its other fields as the server has them now, which
                    // may be someone else's; but not over another change
                    // still on its way.
                    if *saving.peek() == 0 {
                        self.took(saved);
                        status.set(SaveStatus::Saved);
                    }
                }
                Err(err) => {
                    put_back(&mut item.write(), &before, &change);
                    status.set(SaveStatus::Failed(error_text(&err)));
                }
            }
        });
    }

    /// Says why something couldn't be saved.
    fn fail(self, err: String) {
        let mut status = self.status;
        status.set(SaveStatus::Failed(err));
    }

    /// The item as fetched (someone else's changes, or our own coming
    /// back): its fields, unless a change of ours is still on its way.
    fn took(self, latest: WorkItem) {
        let mut item = self.item;
        if *self.saving.peek() == 0 && *item.peek() != latest {
            item.set(latest);
        }
    }

}

/// `item`'s field that `change` changed, as it was in `before`.
fn put_back(item: &mut WorkItem, before: &WorkItem, change: &WorkItemChange) {
    match change {
        WorkItemChange::Title(_) => item.title = before.title.clone(),
        WorkItemChange::State(_) => item.state = before.state,
        WorkItemChange::Priority(_) => item.priority = before.priority,
        WorkItemChange::Assignee(_) => item.assignee = before.assignee.clone(),
        WorkItemChange::Due(_) => item.due_on = before.due_on,
        WorkItemChange::Cycle(_) => item.cycle_id = before.cycle_id,
        WorkItemChange::Labels(_) => item.labels = before.labels.clone(),
    }
}

/// `stale`: shown from the cache, so it's fetched again at once.
#[component]
fn ItemView(page: ItemPage, stale: bool) -> Element {
    let item = &page.item;
    let ctx = use_board();
    let board = ctx.id();
    let number = item.number;
    let editor = Editor {
        board,
        number,
        can_edit: ctx.can_in(item.space_id, Permission::Edit),
        item: use_signal(|| item.clone()),
        saving: use_signal(|| 0),
        status: use_signal(|| SaveStatus::Idle),
    };
    // Its body, on this device: the title, the description (edited
    // together) and the checklists.
    let body = use_doc::<WorkItemBody>(board, item.id, &WORK_ITEM).and_then(Result::ok).map(|(_, body)| body);
    let text = use_shared_text(board, Some(DocOf::WorkItem(item.id)), &item.description, Hooks::default());
    let subitems = use_subitems(board, number, item.id);
    let comments = use_comments(board, number, page.comments.clone());
    // The todo board's cycles and labels, for their menus.
    let space = item.space_id;
    let mut cycles = use_signal(|| page.cycles.clone());
    let mut labels = use_signal(|| page.labels.clone());
    // All of it again, in one request: the item's fields (unless a change
    // of ours is on its way), comments, cycles and labels.
    let refresh = move || async move {
        if let Ok(fresh) = api::work_items::open_work_item(board, number).await {
            editor.took(fresh.item);
            comments.took(fresh.comments);
            if *cycles.peek() != fresh.cycles {
                cycles.set(fresh.cycles);
            }
            if *labels.peek() != fresh.labels {
                labels.set(fresh.labels);
            }
        }
    };
    // Linear's keys for the properties' menus, and the comment box.
    use_shortcuts(&["s", "p", "a", "l", "m"], move |key| {
        if !editor.can_edit || editor.item.peek().trashed_at.is_some() {
            return;
        }
        match key {
            "s" => open_menu("wi-state"),
            "p" => open_menu("wi-priority"),
            "a" => open_menu("wi-assignee"),
            "l" => open_menu("wi-labels-menu"),
            "m" => {
                document::eval("document.querySelector('.wi-comment-new textarea')?.focus()");
            }
            _ => {}
        }
    });
    // Others' changes: as the gateway says there are some, or every few
    // seconds without it.
    let news = use_topic(Topic::WorkItem(item.id));
    use_future(move || async move {
        // Shown from the cache: the rest straight away (the description
        // opens from the server's document anyway).
        if stale {
            refresh().await;
        }
        loop {
            news.changed(CHECK_MS).await;
            refresh().await;
        }
    });
    // What's shown is what's kept, so coming back shows the latest: the
    // fields as changed here or fetched (the body's on the device).
    let cache = use_cache();
    use_effect(move || {
        let kept = ItemPage {
            item: editor.item.read().clone(),
            comments: comments.shown(),
            cycles: cycles.read().clone(),
            labels: labels.read().clone(),
        };
        cache.put(CacheKey::WorkItem(board, number), Some(kept));
    });

    let mut status = editor.status;
    // Trashing, restoring, deleting: their errors show where saves' do.
    let action = use_mutation();
    let failed = move |err: HttpError| {
        status.set(SaveStatus::Failed(error_text(&err)));
        None
    };
    let can_delete = ctx.can_in(space, Permission::Delete);

    let trash = move |_| {
        action.run_with(
            api::work_items::trash_work_item(board, number),
            move |()| {
                navigator().push(Route::SpacePage { id: board, space, folder: None, layout: String::new() });
            },
            failed,
        );
    };

    let current = editor.item.read().clone();
    let docs = ctx.docs;
    let body_status = docs.status(board, current.id);
    let note = match (status(), body_status) {
        (SaveStatus::Saving, _) | (_, crate::device_docs::SaveStatus::Saving) => "Saving…",
        (_, crate::device_docs::SaveStatus::NotSent) => "Not sent yet",
        (SaveStatus::Saved, _) => "Saved",
        _ => "",
    };
    let actions = match current.trashed_at {
        None => rsx! {
            span { class: "wi-saved", role: "status", "{note}" }
            if can_delete {
                button {
                    class: "button button-ghost button-small wi-delete",
                    r#type: "button",
                    disabled: action.busy(),
                    onclick: trash,
                    Icon { paths: icon::TRASH, size: 16 }
                    "Move to trash"
                }
            }
        },
        Some(_) => rsx! {},
    };
    // The title as the body has it, once it's here.
    let item_title = body.as_ref().map_or(current.title.clone(), |body| body.title.clone());
    let title = if item_title.is_empty() { format!("#{number}") } else { format!("#{number} {item_title}") };
    let error = match status() {
        SaveStatus::Failed(err) => Some(err),
        _ => text.error.read().clone(),
    };

    rsx! {
        document::Title { "{title} · Work items · SandHouse" }
        ItemHeader { number, space: Some(space), actions }
        if let Some(at) = current.trashed_at {
            TrashedBanner {
                noun: "work item",
                when: when_edited(&ago(at)),
                can_delete,
                delete_prompt: format!("Delete #{number} for good?"),
                mutation: action,
                on_restore: move |_| {
                    action.run_with(
                        api::work_items::restore_work_item(board, number),
                        move |()| {
                            let mut item = editor.item;
                            item.write().trashed_at = None;
                            status.set(SaveStatus::Idle);
                        },
                        failed,
                    );
                },
                on_delete: move |_| {
                    action.run_with(
                        api::work_items::delete_work_item(board, number),
                        move |()| {
                            navigator().replace(Route::Trash { id: board });
                        },
                        failed,
                    );
                },
            }
        }
        div { class: "bw-scroll wi-detail",
            div { class: "wi-detail-main",
                span { class: "wi-detail-id", "#{number}" }
                if let Some(err) = error {
                    p { class: "wi-error wi-detail-error", role: "alert",
                        span { "Couldn't save that: {err}" }
                        button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                            onclick: move |_| status.set(SaveStatus::Idle),
                            Icon { paths: icon::CLOSE, size: 14 }
                        }
                    }
                }
                TitleField { editor, saved_title: item_title.clone() }
                Description { editor, text, editable: editor.can_edit && current.trashed_at.is_none() }
                SubItems { state: subitems, space, editable: editor.can_edit && current.trashed_at.is_none() }
                Comments { state: comments, space, editable: editor.can_edit && current.trashed_at.is_none() }
            }
            Properties { editor, item: current, cycles: cycles(), labels }
        }
    }
}

/// Fits a textarea to its text: no inner scrollbar, however long it gets.
pub(super) fn grow(id: &str) {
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

    let docs = use_board().docs;
    let saved = saved_title.clone();
    let mut commit = move || {
        let title = draft.read().trim().to_owned();
        if title.is_empty() {
            // Not an error worth showing: just keep what it was.
            draft.set(saved.clone());
            grow("wi-title");
            return;
        }
        draft.set(title.clone());
        if title == saved || !editor.can_edit || editor.item.peek().trashed_at.is_some() {
            return;
        }
        let (board, id) = (editor.board, editor.item.peek().id);
        if let Err(err) = docs.change::<WorkItemBody, _>(board, id, |body| body.title = title) {
            editor.fail(err);
        }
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
                    Key::Named(NamedKey::Enter) => {
                        event.prevent_default();
                        document::eval("document.getElementById('wi-title')?.blur()");
                    }
                    Key::Named(NamedKey::Escape) => {
                        draft.set(saved_title.clone());
                        grow("wi-title");
                        document::eval("document.getElementById('wi-title')?.blur()");
                    }
                    _ => {}
                }
            },
        }
    }
}

/// The description: rendered Markdown that becomes its text where you
/// click it. Edited together, as pages are (`SharedText`): typing goes out
/// with the board's next push, and others' edits come in as they're made.
#[component]
fn Description(editor: Editor, text: SharedText, editable: bool) -> Element {
    // Its links to other things, as its readers see them, made with `/link`.
    let id = editor.item.peek().id;
    let item_links = use_link_source(editor.board, ItemRef::new(ItemKind::WorkItem, id), false);
    use_links_in(item_links, text.shown.read().clone());
    // Where `/image` keeps its pictures.
    use_pictures(PictureTarget::WorkItem { board: editor.board, number: editor.number });
    // Read only until its document's in.
    let ready = (text.ready)();

    rsx! {
        div { class: "wi-desc",
            div { class: "wi-desc-head",
                h2 { class: "wi-desc-label", "Description" }
            }
            LiveEditor {
                id: "wi-desc",
                source: text.shown.read().clone(),
                editable: editable && ready,
                empty: "No description.",
                on_change: move |typed: String| text.typed(typed),
                on_shown: move |shown: String| text.took(shown),
            }
        }
    }
}

/// The properties panel: a label column and a control for each.
#[component]
fn Properties(
    editor: Editor,
    item: WorkItem,
    cycles: Vec<models::work_item::Cycle>,
    labels: Signal<Vec<Label>>,
) -> Element {
    let mut labels = labels;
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
                    StateSelect { value: item.state, onchange: move |to| editor.change(WorkItemChange::State(to), None) }
                }
                PropRow { icon: BARS, label: "Priority",
                    PrioritySelect { value: item.priority, onchange: move |to| editor.change(WorkItemChange::Priority(to), None) }
                }
                PropRow { icon: icon::PERSON, label: "Assignee",
                    AssigneeSelect { value: item.assignee.clone(), members,
                        onchange: move |to: Option<PublicUser>| editor.change(WorkItemChange::Assignee(to.as_ref().map(|user| user.id)), to),
                    }
                }
                PropRow { icon: icon::TAG, label: "Labels",
                    LabelSelect {
                        board: editor.board,
                        space: item.space_id,
                        value: item.labels.clone(),
                        labels: labels(),
                        onchange: move |to| editor.change(WorkItemChange::Labels(to), None),
                        on_labels: move |fresh| labels.set(fresh),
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
                                editor.change(WorkItemChange::Due(parse_date(&event.value())), None);
                            },
                        }
                        if item.due_on.is_some() {
                            button {
                                class: "wi-icon-button",
                                r#type: "button",
                                title: "Clear the due date",
                                "aria-label": "Clear the due date",
                                onclick: move |_| editor.change(WorkItemChange::Due(None), None),
                                Icon { paths: icon::CLOSE, size: 14 }
                            }
                        }
                        if overdue {
                            span { class: "wi-due-note", "Overdue" }
                        }
                    }
                }
                PropRow { icon: icon::FLIP, label: "Cycle",
                    CycleSelect { value: item.cycle_id, cycles,
                        onchange: move |to| editor.change(WorkItemChange::Cycle(to), None),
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
