//! A work item's checklists, under its description, Trello style: any
//! number, each with a title, a bar that fills as its sub-items are ticked
//! off, and a switch to hide the ticked ones. Each sub-item is a line with
//! a box to tick; its title is changed in place (click it), the rows drag
//! up and down and from one checklist to another, and each row's menu moves
//! it to another work item ("Move to…", any todo board on the board), makes
//! it a work item of its own, or deletes it. Rows and cards on the todo
//! board show how many are done of all of them.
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
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, ErrorLine, LoadingInline, PopoverDialog, TitleField,
        icon::{self, Icon},
        popover,
    },
    error_text,
};
use models::{
    board::Permission,
    order::insert_before,
    space::SpaceKind,
    work_item::{Checklist, SubItem, SubItemChange, WorkItem},
};

/// The move dialog's id; one per page.
const MOVE_DIALOG: &str = "wi-move-subitem";

/// An item's checklists as shown, and the saving of changes to them.
/// `Copy`, so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SubItemsState {
    board: Uuid,
    number: i32,
    /// The item page's, which saves run in (`spawn_here`): a row's menu
    /// starts them, and the row goes as the list changes, which would drop
    /// a save spawned from it, unsent.
    scope: ScopeId,
    /// `None` until they're in.
    lists: Signal<Option<Vec<Checklist>>>,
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
        lists: use_signal(|| None),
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
        let mut lists = self.lists;
        if let Ok(fresh) = api::work_items::list_checklists(self.board, self.number).await
            && *self.saving.peek() == 0
            && lists.peek().as_ref() != Some(&fresh)
        {
            lists.set(Some(fresh));
        }
    }

    fn spawn_here(self, fut: impl Future<Output = ()> + 'static) {
        Runtime::current().in_scope(self.scope, || {
            spawn(fut);
        });
    }

    fn shown(self) -> Vec<Checklist> {
        self.lists.peek().clone().unwrap_or_default()
    }

    /// Shows `next` now and saves with `save`; if that fails, says why and
    /// goes back to the server's copy.
    fn change(self, next: Vec<Checklist>, save: impl Future<Output = Result<(), HttpError>> + 'static) {
        let (mut lists, mut saving, mut error) = (self.lists, self.saving, self.error);
        lists.set(Some(next));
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

    fn fail(self, err: String) {
        let mut error = self.error;
        error.set(Some(err));
    }

    fn edit(self, id: Uuid, change: SubItemChange) {
        let change = change.trimmed();
        if let Err(err) = change.validate() {
            return self.fail(err);
        }
        let mut next = self.shown();
        let Some(subitem) = next.iter_mut().flat_map(|list| list.items.iter_mut()).find(|subitem| subitem.id == id)
        else {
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

    /// Drops sub-item `id` into checklist `to`, just before `before` (or
    /// last there).
    fn place(self, id: Uuid, to: Uuid, before: Option<Uuid>) {
        let next = placed(&self.shown(), id, to, before);
        if next == self.shown() {
            return;
        }
        let (board, number) = (self.board, self.number);
        self.change(next, api::work_items::place_checklist_item(board, number, id, to, before));
    }

    fn without(self, id: Uuid) -> Vec<Checklist> {
        let mut next = self.shown();
        for list in &mut next {
            list.items.retain(|subitem| subitem.id != id);
        }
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
        let mut lists = self.lists;
        lists.set(Some(self.without(id)));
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

    /// Adds one to the end of checklist `to`, once the server has it (it
    /// gives the id).
    async fn add(self, to: Uuid, title: String) -> Result<(), String> {
        let title = title.trim().to_owned();
        SubItem::validate_title(&title)?;
        let mut saving = self.saving;
        saving += 1;
        let added = api::work_items::add_checklist_item(self.board, self.number, to, title).await;
        saving -= 1;
        let added = added.map_err(|err| error_text(&err))?;
        let mut lists = self.lists;
        if let Some(list) = lists.write().as_mut().and_then(|lists| lists.iter_mut().find(|list| list.id == to)) {
            list.items.push(added);
        }
        Ok(())
    }

    /// Adds an empty checklist to the end, once the server has it.
    async fn add_list(self, title: String) -> Result<(), String> {
        let title = title.trim().to_owned();
        Checklist::validate_title(&title)?;
        let mut saving = self.saving;
        saving += 1;
        let added = api::work_items::add_checklist(self.board, self.number, title).await;
        saving -= 1;
        let added = added.map_err(|err| error_text(&err))?;
        let mut lists = self.lists;
        lists.write().get_or_insert_with(Vec::new).push(added);
        Ok(())
    }

    fn rename_list(self, id: Uuid, title: String) {
        let title = title.trim().to_owned();
        if let Err(err) = Checklist::validate_title(&title) {
            return self.fail(err);
        }
        let mut next = self.shown();
        let Some(list) = next.iter_mut().find(|list| list.id == id) else {
            return;
        };
        if list.title == title {
            return;
        }
        list.title = title.clone();
        let (board, number) = (self.board, self.number);
        self.change(next, api::work_items::rename_checklist(board, number, id, title));
    }

    fn delete_list(self, id: Uuid) {
        let mut next = self.shown();
        next.retain(|list| list.id != id);
        let (board, number) = (self.board, self.number);
        self.change(next, api::work_items::delete_checklist(board, number, id));
    }
}

/// The checklists with sub-item `id` moved into checklist `to`, just
/// before `before` (or last there), the way the server will put them.
/// Unchanged if it's dropped on itself.
fn placed(lists: &[Checklist], id: Uuid, to: Uuid, before: Option<Uuid>) -> Vec<Checklist> {
    let mut lists = lists.to_vec();
    if before == Some(id) || !lists.iter().any(|list| list.id == to) {
        return lists;
    }
    let Some(subitem) = lists.iter_mut().find_map(|list| {
        let at = list.items.iter().position(|subitem| subitem.id == id)?;
        Some(list.items.remove(at))
    }) else {
        return lists;
    };
    if let Some(list) = lists.iter_mut().find(|list| list.id == to) {
        insert_before(&mut list.items, subitem, |other| Some(other.id) == before);
    }
    lists
}

/// How many are done, of how many, across every checklist.
fn progress(lists: &[Checklist]) -> (usize, usize) {
    lists.iter().map(Checklist::progress).fold((0, 0), |(done, all), (d, a)| (done + d, all + a))
}

/// A sub-item being dragged, and where it would land: in which checklist,
/// before which (or last).
#[derive(Clone, Copy, PartialEq)]
struct DragState {
    dragging: Signal<Option<Uuid>>,
    aimed: Signal<Option<(Uuid, Option<Uuid>)>>,
}

impl DragState {
    fn aim(mut self, at: (Uuid, Option<Uuid>)) {
        if *self.aimed.peek() != Some(at) {
            self.aimed.set(Some(at));
        }
    }

    fn drop_here(self, state: SubItemsState) {
        if let (Some(dragged), Some((to, before))) = (*self.dragging.peek(), *self.aimed.peek()) {
            state.place(dragged, to, before);
        }
        self.end();
    }

    fn end(mut self) {
        self.dragging.set(None);
        self.aimed.set(None);
    }
}

/// The item's checklists, Trello style: each with its title, its bar and
/// its rows, a box to add to it, and a button to add another.
#[component]
pub(super) fn SubItems(state: SubItemsState, space: Uuid, editable: bool) -> Element {
    let lists = state.lists.read().clone();
    let drag = DragState { dragging: use_signal(|| None), aimed: use_signal(|| None) };
    // The sub-item the move dialog is for.
    let mut moving = use_signal(|| None::<Uuid>);
    let mut adding = use_signal(|| false);
    let mut error = state.error;
    let mut promoted = state.promoted;

    let Some(lists) = lists else {
        return rsx! {};
    };
    // Nothing to show a viewer.
    if lists.is_empty() && !editable {
        return rsx! {};
    }
    let (done, total) = progress(&lists);
    let full = total >= SubItem::MAX_PER_ITEM;
    let can_add_list = lists.len() < Checklist::MAX_PER_ITEM;
    let next_title = if lists.is_empty() { Checklist::DEFAULT_TITLE.to_owned() } else { String::new() };

    rsx! {
        section { class: "wi-subs", "aria-labelledby": "wi-subs-label",
            div { class: "wi-desc-head",
                h2 { id: "wi-subs-label", class: "wi-desc-label", "Checklists" }
                if total > 0 {
                    span { class: "wi-subs-count", "{done}/{total} done" }
                }
                if editable && can_add_list && !adding() {
                    button {
                        class: "button button-ghost button-small wi-subs-new",
                        r#type: "button",
                        onclick: move |_| adding.set(true),
                        Icon { paths: icon::PLUS, size: 14 }
                        "Add checklist"
                    }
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
            for list in lists {
                ChecklistBlock {
                    key: "{list.id}",
                    state,
                    list,
                    editable,
                    full,
                    drag,
                    on_move: move |id| {
                        moving.set(Some(id));
                        popover::show(MOVE_DIALOG);
                    },
                }
            }
            if editable && adding() {
                NewChecklist { state, title: next_title, on_done: move |_| adding.set(false) }
            }
            if full && editable {
                p { class: "wi-subs-note", "That's {SubItem::MAX_PER_ITEM} sub-items, the most one work item can have." }
            }
            if editable {
                MoveDialog { state, space, subitem: moving() }
            }
        }
    }
}

/// One checklist: its title (renamed in place), how far along it is, a
/// switch to hide what's done, its menu, its rows and a box to add one.
#[component]
fn ChecklistBlock(
    state: SubItemsState,
    list: Checklist,
    editable: bool,
    full: bool,
    drag: DragState,
    on_move: EventHandler<Uuid>,
) -> Element {
    let id = list.id;
    let (done, total) = list.progress();
    let percent = if total == 0 { 0 } else { done * 100 / total };
    let mut hide_done = use_signal(|| false);
    let mut renaming = use_signal(|| false);
    let mut asking = use_signal(|| false);
    let shown: Vec<SubItem> = list.items.iter().filter(|item| !(hide_done() && item.done)).cloned().collect();
    let hidden = list.items.len() - shown.len();
    let none_shown = shown.is_empty();
    let nexts: Vec<Option<Uuid>> = shown.iter().skip(1).map(|subitem| Some(subitem.id)).chain([None]).collect();
    let dragging = (drag.dragging)().is_some();
    let aimed_end = (drag.aimed)() == Some((id, None));
    let heading = format!("wi-list-{id}");

    rsx! {
        div { class: "wi-list", role: "group", "aria-labelledby": "{heading}",
            div { class: "wi-list-head",
                Icon { paths: icon::CHECK, size: 16 }
                if renaming() {
                    TitleField {
                        title: list.title.clone(),
                        label: "Checklist title",
                        max: Checklist::MAX_TITLE,
                        class: "wi-list-title-input",
                        on_done: move |next: Option<String>| {
                            renaming.set(false);
                            if let Some(next) = next {
                                state.rename_list(id, next);
                            }
                        },
                    }
                } else {
                    h3 { id: "{heading}", class: "wi-list-title", "{list.title}" }
                }
                if total > 0 {
                    span { class: "wi-subs-count", "{done}/{total}" }
                }
                if done > 0 {
                    button {
                        class: "button button-ghost button-small wi-list-hide",
                        r#type: "button",
                        onclick: move |_| hide_done.toggle(),
                        if hide_done() { "Show checked ({hidden})" } else { "Hide checked" }
                    }
                }
                if editable && !asking() {
                    Dropdown {
                        id: format!("wi-list-menu-{id}"),
                        class: "wi-icon-button wi-sub-menu wi-list-menu",
                        label: format!("More for “{}”", list.title),
                        align_end: true,
                        trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                        DropdownAction { onclick: move |_| renaming.set(true),
                            Icon { paths: icon::PENCIL, size: 16 }
                            span { class: "dropdown-item-text", "Rename" }
                        }
                        DropdownSeparator {}
                        DropdownAction { danger: true,
                            onclick: move |_| if total == 0 { state.delete_list(id) } else { asking.set(true) },
                            Icon { paths: icon::TRASH, size: 16 }
                            span { class: "dropdown-item-text", "Delete" }
                        }
                    }
                }
            }
            if asking() {
                p { class: "wi-subs-note", role: "alert",
                    span { class: "wk-confirm", "Delete “{list.title}” and its {total} items?" }
                    button { class: "button button-danger button-small", r#type: "button", onclick: move |_| state.delete_list(id), "Delete" }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| asking.set(false), "Cancel" }
                }
            }
            if total > 0 {
                div {
                    class: if done == total { "wi-subs-bar wi-subs-bar-full" } else { "wi-subs-bar" },
                    role: "progressbar",
                    "aria-label": "{list.title}: done",
                    "aria-valuemin": "0",
                    "aria-valuemax": "{total}",
                    "aria-valuenow": "{done}",
                    span { class: "wi-subs-fill", style: "width: {percent}%" }
                }
            }
            ul {
                class: if dragging && aimed_end && none_shown { "wi-subs-list wi-subs-list-over" } else { "wi-subs-list" },
                // Anywhere on the list but a row (an empty one, mostly): last.
                ondragover: move |event: DragEvent| {
                    if (drag.dragging)().is_some() {
                        event.prevent_default();
                        drag.aim((id, None));
                    }
                },
                ondrop: move |event: DragEvent| {
                    event.prevent_default();
                    drag.drop_here(state);
                },
                for (subitem, next) in shown.into_iter().zip(nexts) {
                    SubItemRow { key: "{subitem.id}", state, list: id, subitem, next, editable, drag, on_move }
                }
            }
            if editable && !full {
                AddSubItem { state, list: id }
            }
        }
    }
}

/// The box for a new checklist's title, under the others.
#[component]
fn NewChecklist(state: SubItemsState, title: String, on_done: EventHandler<()>) -> Element {
    let mut draft = use_signal(|| title.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let add = move |event: FormEvent| {
        event.prevent_default();
        if busy() {
            return;
        }
        let title = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match state.add_list(title).await {
                Ok(()) => on_done.call(()),
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };
    rsx! {
        form { class: "wi-list-new", onsubmit: add,
            input {
                class: "input",
                r#type: "text",
                value: "{draft}",
                placeholder: "Checklist title",
                maxlength: Checklist::MAX_TITLE as i64,
                "aria-label": "Checklist title",
                onmounted: move |event| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    if event.key() == Key::Escape {
                        on_done.call(());
                    }
                },
            }
            button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                if busy() { "Adding…" } else { "Add" }
            }
            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
        }
        ErrorLine { error: error(), class: "wi-quick-error" }
    }
}

/// One sub-item: its box, its title (a text box while it's being changed),
/// and its menu. A drag handle while it can be changed, into any of the
/// item's checklists.
#[component]
fn SubItemRow(
    state: SubItemsState,
    list: Uuid,
    subitem: SubItem,
    next: Option<Uuid>,
    editable: bool,
    drag: DragState,
    on_move: EventHandler<Uuid>,
) -> Element {
    let id = subitem.id;
    let done = subitem.done;
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(|| subitem.title.clone());
    let mut dragging = drag.dragging;
    let lifted = dragging() == Some(id);
    let aimed = (drag.aimed)();
    let lined = !lifted && dragging().is_some() && aimed == Some((list, Some(id)));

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
                // Only these lists': the board's own drags don't see it.
                event.stop_propagation();
                let transfer = event.data_transfer();
                let _ = transfer.set_data("text/plain", &title);
                transfer.set_effect_allowed("move");
                dragging.set(Some(id));
            },
            ondragend: move |_| drag.end(),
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
                            drag.aim((list, before));
                        },
                        ondragover: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            drag.aim((list, before));
                        },
                        ondrop: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            drag.drop_here(state);
                        },
                    }
                }
            }
            if !lifted && next.is_none() && dragging().is_some() && aimed == Some((list, None)) {
                span { class: "wi-drop-line wi-drop-line-after", "aria-hidden": "true" }
            }
        }
    }
}

/// The box under a checklist: Enter adds what's typed and leaves it open
/// for the next.
#[component]
fn AddSubItem(state: SubItemsState, list: Uuid) -> Element {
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
            match state.add(list, title).await {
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
        form { class: "wi-sub-add", onsubmit: add,
            Icon { paths: icon::PLUS, size: 14 }
            input {
                class: "wi-sub-add-input",
                r#type: "text",
                value: "{draft}",
                placeholder: "Add an item",
                maxlength: SubItem::MAX_TITLE as i64,
                "aria-label": "Add an item",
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
        .lists
        .read()
        .iter()
        .flatten()
        .flat_map(|list| &list.items)
        .find(|item| Some(item.id) == subitem)
        .map(|item| item.title.clone())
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

    fn list(n: u128, items: Vec<SubItem>) -> Checklist {
        Checklist { id: Uuid::from_u128(100 + n), title: format!("List {n}"), items }
    }

    fn ids(lists: &[Checklist]) -> Vec<Vec<u128>> {
        lists.iter().map(|list| list.items.iter().map(|subitem| subitem.id.as_u128()).collect()).collect()
    }

    #[test]
    fn dropped_rows_land_where_dropped() {
        let lists =
            [list(1, vec![subitem(1, false), subitem(2, true), subitem(3, false)]), list(2, vec![subitem(4, false)])];
        let (id, a, b) = (Uuid::from_u128, Uuid::from_u128(101), Uuid::from_u128(102));
        assert_eq!(ids(&placed(&lists, id(3), a, Some(id(1)))), [vec![3, 1, 2], vec![4]]);
        assert_eq!(ids(&placed(&lists, id(1), a, None)), [vec![2, 3, 1], vec![4]]);
        assert_eq!(ids(&placed(&lists, id(2), a, Some(id(2)))), [vec![1, 2, 3], vec![4]]);
        // Into the other checklist, before its one, or last.
        assert_eq!(ids(&placed(&lists, id(2), b, Some(id(4)))), [vec![1, 3], vec![2, 4]]);
        assert_eq!(ids(&placed(&lists, id(1), b, None)), [vec![2, 3], vec![4, 1]]);
        // Nowhere it can go: unchanged.
        assert_eq!(ids(&placed(&lists, id(1), id(999), None)), [vec![1, 2, 3], vec![4]]);
        assert_eq!(progress(&lists), (1, 4));
    }
}
