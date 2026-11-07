//! A work item's sub-items: the checklist under its description, Trello
//! style. Each is a line with a box to tick; its title is changed in place
//! (click it), the rows drag up and down to reorder, and each row's menu
//! moves it to another work item ("Move to…", any todo board on the board),
//! makes it a work item of its own, or deletes it. The bar on top fills as
//! they're ticked off; rows and cards on the todo board show the same count.
//!
//! Each change shows at once and saves on its own; one that fails puts the
//! list back as the server has it and says why. Others' changes come in
//! with the item's (`SubItemsState::fetch`, called from `work_item.rs`).

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use super::{use_board, work_items::StateIcon};
use models::{
    board::Permission,
    order::insert_before,
    space::SpaceKind,
    work_item::{SubItem, SubItemChange, WorkItem},
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, ErrorLine, LoadingInline, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    error_text,
};

/// The move dialog's id; one per page.
const MOVE_DIALOG: &str = "wi-move-subitem";

/// An item's sub-items as shown, and the saving of changes to them. `Copy`,
/// so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SubItemsState {
    board: Uuid,
    number: i32,
    /// The item page's, which saves run in (`spawn_here`): a row's menu
    /// starts them, and the row goes as the list changes, which would drop
    /// a save spawned from it, unsent.
    scope: ScopeId,
    /// `None` until they're in.
    list: Signal<Option<Vec<SubItem>>>,
    /// Saves on their way, so a fetch doesn't put back what one's about to
    /// change.
    saving: Signal<u32>,
    error: Signal<Option<String>>,
    /// The work item the last one made into an item became, to link to.
    promoted: Signal<Option<WorkItem>>,
}

pub(super) fn use_subitems(board: Uuid, number: i32) -> SubItemsState {
    let state = SubItemsState {
        board,
        number,
        scope: current_scope_id(),
        list: use_signal(|| None),
        saving: use_signal(|| 0),
        error: use_signal(|| None),
        promoted: use_signal(|| None),
    };
    use_future(move || async move { state.fetch().await });
    state
}

impl SubItemsState {
    /// Fetches them again, unless a change of ours is on its way.
    pub(super) async fn fetch(self) {
        let mut list = self.list;
        if let Ok(fresh) = api::work_items::list_subitems(self.board, self.number).await
            && *self.saving.peek() == 0
            && list.peek().as_ref() != Some(&fresh)
        {
            list.set(Some(fresh));
        }
    }

    fn spawn_here(self, fut: impl Future<Output = ()> + 'static) {
        Runtime::current().in_scope(self.scope, || {
            spawn(fut);
        });
    }

    fn shown(self) -> Vec<SubItem> {
        self.list.peek().clone().unwrap_or_default()
    }

    /// Shows `next` now and saves with `save`; if that fails, says why and
    /// goes back to the server's copy.
    fn change(self, next: Vec<SubItem>, save: impl Future<Output = Result<(), HttpError>> + 'static) {
        let (mut list, mut saving, mut error) = (self.list, self.saving, self.error);
        list.set(Some(next));
        saving += 1;
        error.set(None);
        self.spawn_here(async move {
            let result = save.await;
            saving -= 1;
            if let Err(err) = result {
                error.set(Some(error_text(&err)));
                self.fetch().await;
            }
        });
    }

    fn edit(self, id: Uuid, change: SubItemChange) {
        let change = change.trimmed();
        if let Err(err) = change.validate() {
            let mut error = self.error;
            return error.set(Some(err));
        }
        let mut next = self.shown();
        let Some(subitem) = next.iter_mut().find(|subitem| subitem.id == id) else {
            return;
        };
        let before = subitem.clone();
        change.apply_to(subitem);
        if *subitem == before {
            return;
        }
        let (board, number) = (self.board, self.number);
        self.change(next, api::work_items::change_subitem(board, number, id, change));
    }

    fn place(self, id: Uuid, before: Option<Uuid>) {
        let next = placed(&self.shown(), id, before);
        if next == self.shown() {
            return;
        }
        let (board, number) = (self.board, self.number);
        self.change(next, api::work_items::place_subitem(board, number, id, before));
    }

    fn without(self, id: Uuid) -> Vec<SubItem> {
        let mut next = self.shown();
        next.retain(|subitem| subitem.id != id);
        next
    }

    fn delete(self, id: Uuid) {
        let (board, number) = (self.board, self.number);
        self.change(self.without(id), api::work_items::delete_subitem(board, number, id));
    }

    fn move_to(self, id: Uuid, to: i32) {
        let (board, number) = (self.board, self.number);
        self.change(self.without(id), api::work_items::move_subitem(board, number, id, to));
    }

    /// Makes it a work item of its own, and links to that once it's made.
    fn promote(self, id: Uuid) {
        let (mut saving, mut error, mut promoted) = (self.saving, self.error, self.promoted);
        let mut list = self.list;
        list.set(Some(self.without(id)));
        saving += 1;
        error.set(None);
        self.spawn_here(async move {
            let result = api::work_items::promote_subitem(self.board, self.number, id).await;
            saving -= 1;
            match result {
                Ok(item) => promoted.set(Some(item)),
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    self.fetch().await;
                }
            }
        });
    }

    /// Adds one to the end, once the server has it (it gives the id).
    async fn add(self, title: String) -> Result<(), String> {
        let title = title.trim().to_owned();
        SubItem::validate_title(&title)?;
        let mut saving = self.saving;
        saving += 1;
        let added = api::work_items::add_subitem(self.board, self.number, title).await;
        saving -= 1;
        let added = added.map_err(|err| error_text(&err))?;
        let mut list = self.list;
        list.write().get_or_insert_with(Vec::new).push(added);
        Ok(())
    }
}

/// The sub-items with `id` moved just before `before` (or last), the way
/// the server will put them. Unchanged if it's dropped on itself.
fn placed(list: &[SubItem], id: Uuid, before: Option<Uuid>) -> Vec<SubItem> {
    let mut list = list.to_vec();
    if before == Some(id) {
        return list;
    }
    let Some(at) = list.iter().position(|subitem| subitem.id == id) else {
        return list;
    };
    let subitem = list.remove(at);
    insert_before(&mut list, subitem, |other| Some(other.id) == before);
    list
}

/// How many are done, of how many.
fn progress(list: &[SubItem]) -> (usize, usize) {
    (list.iter().filter(|subitem| subitem.done).count(), list.len())
}

/// The checklist: its bar, the rows, and a box to add one.
#[component]
pub(super) fn SubItems(state: SubItemsState, space: Uuid, editable: bool) -> Element {
    let list = state.list.read().clone();
    // Which row is being dragged, and where it would land (before which,
    // or last).
    let dragging = use_signal(|| None::<Uuid>);
    let aimed = use_signal(|| None::<Option<Uuid>>);
    // The sub-item the move dialog is for.
    let mut moving = use_signal(|| None::<Uuid>);
    let mut error = state.error;
    let mut promoted = state.promoted;

    let Some(list) = list else {
        return rsx! {};
    };
    let (done, total) = progress(&list);
    // Nothing to show a viewer.
    if total == 0 && !editable {
        return rsx! {};
    }
    let percent = if total == 0 { 0 } else { done * 100 / total };
    let nexts: Vec<Option<Uuid>> = list.iter().skip(1).map(|subitem| Some(subitem.id)).chain([None]).collect();

    rsx! {
        section { class: "wi-subs", "aria-labelledby": "wi-subs-label",
            div { class: "wi-desc-head",
                h2 { id: "wi-subs-label", class: "wi-desc-label", "Sub-items" }
                if total > 0 {
                    span { class: "wi-subs-count", "{done}/{total} done" }
                }
            }
            if total > 0 {
                div {
                    class: if done == total { "wi-subs-bar wi-subs-bar-full" } else { "wi-subs-bar" },
                    role: "progressbar",
                    "aria-label": "Sub-items done",
                    "aria-valuemin": "0",
                    "aria-valuemax": "{total}",
                    "aria-valuenow": "{done}",
                    span { class: "wi-subs-fill", style: "width: {percent}%" }
                }
            }
            if let Some(err) = error() {
                p { class: "wi-error wi-detail-error", role: "alert",
                    span { "Couldn't save that: {err}" }
                    button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                        onclick: move |_| error.set(None),
                        Icon { paths: icon::CLOSE, size: 14 }
                    }
                }
            }
            if let Some(item) = promoted() {
                p { class: "wi-subs-note", role: "status",
                    "Made it a work item: "
                    Link { to: Route::WorkItemPage { id: state.board, number: item.number }, "#{item.number} {item.title}" }
                    button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                        onclick: move |_| promoted.set(None),
                        Icon { paths: icon::CLOSE, size: 14 }
                    }
                }
            }
            ul { class: "wi-subs-list",
                for (subitem, next) in list.into_iter().zip(nexts) {
                    SubItemRow {
                        key: "{subitem.id}",
                        state,
                        subitem,
                        next,
                        editable,
                        dragging,
                        aimed,
                        on_move: move |id| {
                            moving.set(Some(id));
                            popover::show(MOVE_DIALOG);
                        },
                    }
                }
            }
            if editable {
                AddSubItem { state, full: total >= SubItem::MAX_PER_ITEM }
            }
            if editable {
                MoveDialog { state, space, subitem: moving() }
            }
        }
    }
}

/// One sub-item: its box, its title (a text box while it's being changed),
/// and its menu. A drag handle while it can be changed.
#[component]
fn SubItemRow(
    state: SubItemsState,
    subitem: SubItem,
    next: Option<Uuid>,
    editable: bool,
    dragging: Signal<Option<Uuid>>,
    aimed: Signal<Option<Option<Uuid>>>,
    on_move: EventHandler<Uuid>,
) -> Element {
    let id = subitem.id;
    let done = subitem.done;
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(|| subitem.title.clone());
    let (mut dragging, mut aimed) = (dragging, aimed);
    let lifted = dragging() == Some(id);
    let lined = !lifted && dragging().is_some() && aimed() == Some(Some(id));

    let mut commit = move || {
        editing.set(false);
        let title = draft.read().trim().to_owned();
        if title.is_empty() {
            return;
        }
        state.edit(id, SubItemChange::Title(title));
    };
    let class = match (done, lifted) {
        (false, false) => "wi-sub",
        (true, false) => "wi-sub wi-sub-done",
        (false, true) => "wi-sub wi-sub-lifted",
        (true, true) => "wi-sub wi-sub-done wi-sub-lifted",
    };
    let title = subitem.title.clone();

    rsx! {
        li {
            class,
            draggable: if editable && !editing() { "true" } else { "false" },
            ondragstart: move |event: DragEvent| {
                // Only this list's: the board's own drags don't see it.
                event.stop_propagation();
                let transfer = event.data_transfer();
                let _ = transfer.set_data("text/plain", &title);
                transfer.set_effect_allowed("move");
                dragging.set(Some(id));
            },
            ondragend: move |_| {
                dragging.set(None);
                aimed.set(None);
            },
            if lined {
                span { class: "wi-drop-line", "aria-hidden": "true" }
            }
            if editable {
                span { class: "wi-sub-handle", "aria-hidden": "true", title: "Drag to reorder", "⋮⋮" }
            }
            input {
                class: "wi-sub-check",
                r#type: "checkbox",
                checked: done,
                disabled: !editable,
                "aria-label": if done { "Mark “{subitem.title}” not done" } else { "Mark “{subitem.title}” done" },
                onchange: move |_| state.edit(id, SubItemChange::Done(!done)),
            }
            if editing() {
                input {
                    class: "wi-sub-input",
                    r#type: "text",
                    value: "{draft}",
                    maxlength: SubItem::MAX_TITLE as i64,
                    "aria-label": "Sub-item title",
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| draft.set(event.value()),
                    onblur: move |_| commit(),
                    onkeydown: {
                        let title = subitem.title.clone();
                        move |event: KeyboardEvent| match event.key() {
                            Key::Enter => {
                                event.prevent_default();
                                commit();
                            }
                            Key::Escape => {
                                draft.set(title.clone());
                                editing.set(false);
                            }
                            _ => {}
                        }
                    },
                }
            } else if editable {
                button {
                    class: "wi-sub-title",
                    r#type: "button",
                    title: "Rename",
                    onclick: {
                        let title = subitem.title.clone();
                        move |_| {
                            draft.set(title.clone());
                            editing.set(true);
                        }
                    },
                    "{subitem.title}"
                }
            } else {
                span { class: "wi-sub-title", "{subitem.title}" }
            }
            if editable {
                Dropdown {
                    id: format!("wi-sub-menu-{id}"),
                    class: "wi-icon-button wi-sub-menu",
                    label: format!("More for “{}”", subitem.title),
                    align_end: true,
                    trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                    DropdownAction { onclick: move |_| on_move.call(id),
                        Icon { paths: icon::LINK_OUT, size: 16 }
                        span { class: "dropdown-item-text", "Move to another work item…" }
                    }
                    DropdownAction { onclick: move |_| state.promote(id),
                        Icon { paths: icon::WORK_ITEMS, size: 16 }
                        span { class: "dropdown-item-text", "Make it a work item" }
                    }
                    DropdownSeparator {}
                    DropdownAction { danger: true, onclick: move |_| state.delete(id),
                        Icon { paths: icon::TRASH, size: 16 }
                        span { class: "dropdown-item-text", "Delete" }
                    }
                }
            }
            // While another row is dragged: its top half says just before
            // this one, its bottom half just after.
            if dragging().is_some_and(|dragged| dragged != id) {
                for (half, before) in [("wi-drop-half wi-drop-top", Some(id)), ("wi-drop-half wi-drop-bottom", next)] {
                    div {
                        key: "{half}",
                        class: half,
                        ondragenter: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            aimed.set(Some(before));
                        },
                        ondragover: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            if *aimed.peek() != Some(before) {
                                aimed.set(Some(before));
                            }
                        },
                        ondrop: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            if let Some(dragged) = *dragging.peek() {
                                state.place(dragged, before);
                            }
                            dragging.set(None);
                            aimed.set(None);
                        },
                    }
                }
            }
            if !lifted && next.is_none() && dragging().is_some() && aimed() == Some(None) {
                span { class: "wi-drop-line wi-drop-line-after", "aria-hidden": "true" }
            }
        }
    }
}

/// The box under the list: Enter adds what's typed and leaves it open for
/// the next.
#[component]
fn AddSubItem(state: SubItemsState, full: bool) -> Element {
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let add = move |event: FormEvent| {
        event.prevent_default();
        // Not disabled while busy: that would take the focus away.
        if busy() || draft.read().trim().is_empty() {
            return;
        }
        let title = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match state.add(title).await {
                Ok(()) => {
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };

    if full {
        return rsx! {
            p { class: "wi-subs-note", "That's {SubItem::MAX_PER_ITEM} sub-items, the most one work item can have." }
        };
    }
    rsx! {
        form { class: "wi-sub-add", onsubmit: add,
            Icon { paths: icon::PLUS, size: 14 }
            input {
                class: "wi-sub-add-input",
                r#type: "text",
                value: "{draft}",
                placeholder: "Add a sub-item",
                maxlength: SubItem::MAX_TITLE as i64,
                "aria-label": "Add a sub-item",
                oninput: move |event| draft.set(event.value()),
            }
            if !draft.read().trim().is_empty() {
                span { class: "wi-quick-hint", if busy() { "Adding…" } else { "Enter to add" } }
            }
        }
        ErrorLine { error: error(), class: "wi-quick-error" }
    }
}

/// Where to move a sub-item: a todo board on this board (this one first),
/// then one of its work items, found by typing part of its title or number.
#[component]
fn MoveDialog(state: SubItemsState, space: Uuid, subitem: Option<Uuid>) -> Element {
    let ctx = use_board();
    let mut chosen = use_signal(|| space);
    let mut filter = use_signal(String::new);
    let todo_boards: Vec<_> = ctx
        .nav
        .read()
        .spaces
        .iter()
        .filter(|other| other.kind == SpaceKind::Todo && ctx.can_in(other.id, Permission::Edit))
        .cloned()
        .collect();
    let board = state.board;
    let items = use_resource(move || async move { api::work_items::list_work_items(board, chosen()).await });
    let query = filter.read().trim().to_lowercase();
    let number = state.number;
    let title = state
        .list
        .read()
        .as_ref()
        .and_then(|list| list.iter().find(|item| Some(item.id) == subitem).map(|item| item.title.clone()))
        .unwrap_or_default();

    rsx! {
        PopoverDialog { id: MOVE_DIALOG, class: "space-dialog wi-move-dialog", title: "Move “{title}” to…",
            if todo_boards.len() > 1 {
                label { class: "wi-move-field",
                    span { "Todo board" }
                    select {
                        class: "input",
                        value: "{chosen}",
                        onchange: move |event| {
                            if let Ok(id) = event.value().parse() {
                                chosen.set(id);
                            }
                        },
                        for other in todo_boards {
                            option { key: "{other.id}", value: "{other.id}", selected: other.id == chosen(), "{other.title}" }
                        }
                    }
                }
            }
            input {
                class: "input wi-move-filter",
                r#type: "search",
                value: "{filter}",
                placeholder: "Find a work item",
                "aria-label": "Find a work item",
                oninput: move |event| filter.set(event.value()),
            }
            ul { class: "wi-move-list",
                match &*items.read() {
                    None => rsx! { li { class: "wi-move-quiet", LoadingInline {} } },
                    Some(Err(err)) => rsx! { li { class: "wi-move-quiet", "Couldn't load them: {error_text(err)}" } },
                    Some(Ok(items)) => {
                        let found: Vec<WorkItem> = items
                            .iter()
                            .filter(|item| item.number != number)
                            .filter(|item| query.is_empty() || item.title.to_lowercase().contains(&query) || format!("#{}", item.number).contains(&query))
                            .take(50)
                            .cloned()
                            .collect();
                        if found.is_empty() {
                            rsx! { li { class: "wi-move-quiet", "No other work items here." } }
                        } else {
                            rsx! {
                                for item in found {
                                    li { key: "{item.number}",
                                        button {
                                            class: "wi-move-choice",
                                            r#type: "button",
                                            disabled: subitem.is_none(),
                                            onclick: move |_| {
                                                if let Some(id) = subitem {
                                                    state.move_to(id, item.number);
                                                }
                                                popover::hide(MOVE_DIALOG);
                                            },
                                            StateIcon { state: item.state }
                                            span { class: "wi-id", "#{item.number}" }
                                            span { class: "wi-move-title", "{item.title}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subitem(n: u128, done: bool) -> SubItem {
        SubItem { id: Uuid::from_u128(n), title: format!("Step {n}"), done }
    }

    fn ids(list: &[SubItem]) -> Vec<u128> {
        list.iter().map(|subitem| subitem.id.as_u128()).collect()
    }

    #[test]
    fn dropped_rows_land_where_dropped() {
        let list = [subitem(1, false), subitem(2, true), subitem(3, false)];
        let id = Uuid::from_u128;
        assert_eq!(ids(&placed(&list, id(3), Some(id(1)))), [3, 1, 2]);
        assert_eq!(ids(&placed(&list, id(1), None)), [2, 3, 1]);
        assert_eq!(ids(&placed(&list, id(2), Some(id(2)))), [1, 2, 3]);
        assert_eq!(progress(&list), (1, 3));
    }
}
