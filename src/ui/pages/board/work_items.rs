//! `/boards/<id>/s/<space>[?layout=list|kanban]` for a todo board: its
//! work items, Plane style, as a list grouped by state or as a kanban with
//! a column per state. Without a layout it's the one you last switched to
//! (`api::account::work_items_layout`). Viewers see them but can't change,
//! add or drag them.
//!
//! Everything a row or card shows can be changed in place: state, priority
//! and who's on it are Plane's pills, each opening a menu
//! (`components::Dropdown`). Rows and cards drag: up and down to reorder,
//! into another group or column to change state, and onto the side panel's
//! Trash. Changes show at once and are put back, with an error, if the save
//! fails. Each group and column has a + to add an item there by title
//! alone; the rest is filled in on the item's page (`work_item.rs`), which
//! reuses the icons and pills from here.
//!
//! There's no push yet, so the list is refetched every so often to show
//! other members' changes, but never over a change still being saved here,
//! or mid-drag.

use chrono::{NaiveDate, Utc};
use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use super::{BoardCtx, Drag, DropTarget, PaneHeader, space::SpaceIcon, space_dialog::SpaceActions, start_drag, use_board, welcome_drop};
use crate::{
    api,
    models::{
        account::WorkItemsLayout,
        board::Permission,
        order::insert_before,
        space::Space,
        user::PublicUser,
        work_item::{Priority, WorkItem, WorkItemInput, WorkItemState},
    },
    ui::{
        Route,
        components::{
            Avatar, Dropdown, DropdownItem, DropdownLabel,
            icon::{self, Icon},
        },
        error_text, keyed, sleep,
    },
};

/// How often the list checks for other members' changes, in milliseconds.
const POLL_MS: u32 = 15_000;

#[component]
pub(super) fn WorkItems(space: Space, layout: String) -> Element {
    let id = space.board_id;
    let space_id = space.id;
    // Rendered on the server, so a shared link arrives filled in, in the
    // right layout. Only the space is a dependency: switching layouts keeps
    // what's loaded.
    let loaded = use_server_future(use_reactive!(|id, space_id| async move {
        let items = api::work_items::list_work_items(id, space_id).await.map_err(|err| error_text(&err))?;
        // Not worth failing the page over; the list it is.
        let remembered = api::account::work_items_layout().await.unwrap_or_default();
        Ok::<_, String>((items, remembered))
    }))?;
    // Switching sets this, so "Work items" opens the new one without a
    // refetch.
    let remembered = use_signal(|| None::<WorkItemsLayout>);
    let loaded_layout = match &*loaded.read() {
        Some(Ok((_, layout))) => *layout,
        _ => WorkItemsLayout::default(),
    };
    let shown = WorkItemsLayout::from_slug(&layout).unwrap_or(remembered().unwrap_or(loaded_layout));
    let kanban = shown == WorkItemsLayout::Kanban;

    match &*loaded.read() {
        None => rsx! {
            ItemsHeader { space: space.clone(), kanban, open: None, remembered }
            div { class: "bw-scroll", p { class: "feed-note", "Loading…" } }
        },
        Some(Err(err)) => rsx! {
            ItemsHeader { space: space.clone(), kanban, open: None, remembered }
            div { class: "bw-scroll", p { class: "feed-note feed-error", "Couldn't load the work items: {err}" } }
        },
        // Keyed, so moving to another space starts fresh.
        Some(Ok((items, _))) => keyed(rsx! {
            ItemsView { key: "{space_id}", space: space.clone(), items: items.clone(), kanban, remembered }
        }),
    }
}

/// The loaded items and what's being done to them, shared by the groups,
/// columns, rows and cards below, and by the side panel's Trash when one is
/// dropped there (`Drag::Item`).
#[derive(Clone, Copy)]
pub(crate) struct ItemsCtx {
    board: Uuid,
    /// The todo board shown.
    space: Uuid,
    /// Whether you may change, add and drag them (`Permission::Edit`).
    can_edit: bool,
    /// `ItemsView`'s, which saves run in (`spawn_here`): a row is remade
    /// when its item moves to another group, and a save spawned from the
    /// row itself would be dropped with it, unsent.
    scope: ScopeId,
    /// Each state's in order, as the server sends them; the order across
    /// states means nothing.
    items: Signal<Vec<WorkItem>>,
    /// Saves still in flight; polls leave the list alone until they're done.
    saving: Signal<u32>,
    /// Bumped by every change made here, so a poll that set off before one
    /// can't undo it.
    changes: Signal<u64>,
    error: Signal<Option<String>>,
    /// The group or column whose quick add is open.
    adding: Signal<Option<WorkItemState>>,
    /// Whether a quick add has been opened here. An empty todo board shows
    /// its "No work items yet" until then, and the groups after: were it to
    /// go back when the empty quick add closes (on blur, so on any click
    /// elsewhere), the list would vanish under the click.
    started: Signal<bool>,
    /// List groups folded away.
    collapsed: Signal<Vec<WorkItemState>>,
}

fn use_items() -> ItemsCtx {
    use_context()
}

impl ItemsCtx {
    fn item(self, number: i32) -> Option<WorkItem> {
        self.items.peek().iter().find(|item| item.number == number).cloned()
    }

    fn replace(mut self, item: WorkItem) {
        if let Some(slot) = self.items.write().iter_mut().find(|slot| slot.number == item.number) {
            *slot = item;
        }
    }

    /// Counts a save as in flight until the guard is dropped, which happens
    /// even if the task saving is cancelled, so polls can't stay stopped.
    fn begin_save(mut self) -> SaveGuard {
        *self.saving.write() += 1;
        *self.changes.write() += 1;
        SaveGuard(self)
    }

    /// Spawns `fut` in `ItemsView`'s scope, so it outlives the row or card
    /// that started it.
    fn spawn_here(self, fut: impl Future<Output = ()> + 'static) {
        Runtime::current().in_scope(self.scope, || {
            spawn(fut);
        });
    }

    fn fail(mut self, err: &HttpError) {
        self.error.set(Some(error_text(err)));
    }

    /// Back to the server's copy, after a change that didn't save.
    async fn reload(mut self) {
        if let Ok(fresh) = api::work_items::list_work_items(self.board, self.space).await {
            self.items.set(fresh);
        }
    }

    /// Shows `items` now, saves with `save`, and goes back to the server's
    /// copy if that fails.
    fn change(mut self, items: Vec<WorkItem>, save: impl Future<Output = Result<(), HttpError>> + 'static) {
        self.items.set(items);
        let guard = self.begin_save();
        self.spawn_here(async move {
            let _guard = guard;
            if let Err(err) = save.await {
                self.fail(&err);
                self.reload().await;
            }
        });
    }

    /// Opens the quick add in `state`'s group or column (unfolding it).
    fn open_add(mut self, state: WorkItemState) {
        self.collapsed.write().retain(|folded| *folded != state);
        self.adding.set(Some(state));
        self.started.set(true);
    }

    /// Moves an item to the top of another state's, as its state menu does.
    fn move_to(self, number: i32, to: WorkItemState) {
        let mut items = self.items.peek().clone();
        let Some(at) = items.iter().position(|item| item.number == number && item.state != to) else {
            return;
        };
        let mut item = items.remove(at);
        item.state = to;
        // First in the list is first in its state.
        items.insert(0, item);
        let board = self.board;
        self.change(items, api::work_items::set_work_item_state(board, number, to));
    }

    /// Puts an item where it was dragged: into `to`'s, just before item
    /// `before`, or last.
    pub(crate) fn place(self, number: i32, to: WorkItemState, before: Option<i32>) {
        let items = placed(&self.items.peek(), number, to, before);
        if items == *self.items.peek() {
            return;
        }
        let board = self.board;
        self.change(items, api::work_items::move_work_item(board, number, to, before));
    }

    /// Moves an item to the board's trash, as dropping it on the side
    /// panel's Trash does.
    pub(crate) fn trash(self, number: i32) {
        let mut items = self.items.peek().clone();
        items.retain(|item| item.number != number);
        let board = self.board;
        self.change(items, api::work_items::trash_work_item(board, number));
    }

    /// Changes an item and saves the whole of it, straight away, putting it
    /// back if the save fails.
    fn edit(self, number: i32, change: impl FnOnce(&mut WorkItem)) {
        let Some(before) = self.item(number) else {
            return;
        };
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return;
        }
        let input = WorkItemInput::from_item(&after);
        self.replace(after.clone());
        let guard = self.begin_save();
        self.spawn_here(async move {
            let _guard = guard;
            let saved = api::work_items::update_work_item(self.board, number, input).await;
            // Either way, only if nothing's changed it again since.
            let untouched = self.item(number).as_ref() == Some(&after);
            match saved {
                Ok(saved) if untouched => self.replace(saved),
                Ok(_) => {}
                Err(err) => {
                    if untouched {
                        self.replace(before);
                    }
                    self.fail(&err);
                }
            }
        });
    }

    /// Adds an item with just a title, at the top.
    async fn create(mut self, title: String, state: WorkItemState) -> Result<(), String> {
        let input = WorkItemInput::new(title, state).trimmed();
        input.validate()?;
        let guard = self.begin_save();
        let created = api::work_items::create_work_item(self.board, self.space, input).await;
        drop(guard);
        let item = created.map_err(|err| error_text(&err))?;
        self.items.write().insert(0, item);
        Ok(())
    }
}

/// The items with item `number` moved into state `to`, just before item
/// `before` (or last there), the way the server will put them. Unchanged
/// if it's dropped on itself.
fn placed(items: &[WorkItem], number: i32, to: WorkItemState, before: Option<i32>) -> Vec<WorkItem> {
    let mut items = items.to_vec();
    let Some(at) = items.iter().position(|item| item.number == number) else {
        return items;
    };
    if before == Some(number) {
        return items;
    }
    let mut item = items.remove(at);
    item.state = to;
    // Last in its state is last in the list: the groups keep the list's
    // order.
    insert_before(&mut items, item, |other| Some(other.number) == before);
    items
}

/// A save in flight (`ItemsCtx::begin_save`).
struct SaveGuard(ItemsCtx);

impl Drop for SaveGuard {
    fn drop(&mut self) {
        // `try_`: the whole view may be going away too.
        let mut saving = self.0.saving;
        if let Ok(mut saving) = saving.try_write() {
            *saving -= 1;
        }
    }
}

#[component]
fn ItemsView(space: Space, items: Vec<WorkItem>, kanban: bool, remembered: Signal<Option<WorkItemsLayout>>) -> Element {
    let board_ctx = use_board();
    let board = space.board_id;
    let space_id = space.id;
    let ctx = use_context_provider(|| ItemsCtx {
        board,
        space: space_id,
        can_edit: board_ctx.can_in(space_id, Permission::Edit),
        scope: current_scope_id(),
        items: Signal::new(items),
        saving: Signal::new(0),
        changes: Signal::new(0),
        error: Signal::new(None),
        adding: Signal::new(None),
        started: Signal::new(false),
        collapsed: Signal::new(Vec::new()),
    });
    let board_name = board_ctx.board.read().name.clone();

    // Other members' changes. Skipped while a save or a drag is under way,
    // and thrown away if a change was made here while it was fetching.
    use_future(move || async move {
        let mut items = ctx.items;
        let busy = || *ctx.saving.peek() > 0 || board_ctx.drag.peek().is_some();
        loop {
            sleep(POLL_MS).await;
            if busy() {
                continue;
            }
            let before = *ctx.changes.peek();
            let Ok(fresh) = api::work_items::list_work_items(board, space_id).await else {
                continue;
            };
            if !busy() && *ctx.changes.peek() == before && *items.peek() != fresh {
                items.set(fresh);
            }
        }
    });

    let shown = ctx.items.read().clone();
    let open = open_count(&shown);
    let mut error = ctx.error;

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        ItemsHeader { space: space.clone(), kanban, open: Some(open), remembered }
        if let Some(err) = error() {
            div { class: "wi-error", role: "alert",
                span { "Couldn't save that: {err}" }
                button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                    onclick: move |_| error.set(None),
                    Icon { paths: icon::CLOSE, size: 14 }
                }
            }
        }
        if shown.is_empty() && !(ctx.started)() {
            div { class: "bw-scroll",
                div { class: "wi-empty",
                    span { class: "wi-empty-icon", Icon { paths: icon::WORK_ITEMS, size: 28 } }
                    h2 { "No work items yet" }
                    p { "Work items are the to-do list: what needs doing, who's on it and how far along it is." }
                    if ctx.can_edit {
                        button {
                            class: "button button-primary button-small",
                            r#type: "button",
                            onclick: move |_| ctx.open_add(WorkItemState::Backlog),
                            Icon { paths: icon::PLUS, size: 16 }
                            "Add the first one"
                        }
                    }
                }
            }
        } else if kanban {
            KanbanView { items: shown }
        } else {
            ListView { items: shown }
        }
    }
}

/// The todo board's name and how many are open, then the layout switch and
/// Add.
#[component]
fn ItemsHeader(space: Space, kanban: bool, open: Option<usize>, remembered: Signal<Option<WorkItemsLayout>>) -> Element {
    let ctx = try_use_context::<ItemsCtx>().filter(|ctx| ctx.can_edit);
    let mut error = try_use_context::<ItemsCtx>().map(|ctx| ctx.error);
    let space_id = space.id;

    rsx! {
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head",
                    onerror: move |err| {
                        if let Some(error) = error.as_mut() {
                            error.set(Some(err));
                        }
                    },
                }
                div { class: "wi-layouts", role: "group", "aria-label": "Layout",
                    LayoutLink { space: space_id, layout: WorkItemsLayout::List, on: !kanban, remembered, icon: icon::LIST, label: "List" }
                    LayoutLink { space: space_id, layout: WorkItemsLayout::Kanban, on: kanban, remembered, icon: icon::KANBAN, label: "Kanban" }
                }
                if let Some(ctx) = ctx {
                    button {
                        class: "button button-primary wi-add-button",
                        r#type: "button",
                        title: "Add work item",
                        "aria-label": "Add work item",
                        onclick: move |_| ctx.open_add(WorkItemState::Backlog),
                        Icon { paths: icon::PLUS, size: 16 }
                        span { class: "wi-add-text", "Add work item" }
                    }
                }
            },
            SpaceIcon { space: space.clone(), size: 16 }
            span { "{space.title}" }
            if let Some(open) = open {
                span { class: "wi-count", title: "{open} open", "{open}" }
            }
        }
    }
}

/// One half of the List | Kanban switch. Switching remembers the choice,
/// for the next time work items are opened without one.
#[component]
fn LayoutLink(
    space: Uuid,
    layout: WorkItemsLayout,
    on: bool,
    remembered: Signal<Option<WorkItemsLayout>>,
    icon: &'static [&'static str],
    label: &'static str,
) -> Element {
    let id = use_board().id();
    let mut remembered = remembered;
    rsx! {
        Link {
            class: if on { "wi-layout wi-layout-on" } else { "wi-layout" },
            to: Route::SpacePage { id, space, layout: layout.slug().to_owned() },
            title: "{label}",
            "aria-label": "{label}",
            "aria-current": if on { "page" },
            onclick: move |_| {
                if *remembered.peek() != Some(layout) {
                    remembered.set(Some(layout));
                    // Fire and forget: losing it only loses the reminder.
                    spawn(async move {
                        let _ = api::account::set_work_items_layout(layout).await;
                    });
                }
            },
            Icon { paths: icon, size: 14 }
        }
    }
}

/// Lets go of a dragged item where it would land (`BoardCtx::target`).
fn drop_item(board: BoardCtx, event: &DragEvent) {
    event.prevent_default();
    event.stop_propagation();
    let (dragged, at) = (*board.drag.peek(), *board.target.peek());
    board.end_drag();
    if let (Some(Drag::Item { number, view }), Some(DropTarget::Item { state, before })) = (dragged, at) {
        view.place(number, state, before);
    }
}

/// Whether a work item is being dragged (not a page, or a file from
/// outside), and so whether the list and kanban take a drop.
fn dragging_item(board: BoardCtx) -> bool {
    matches!(*board.drag.peek(), Some(Drag::Item { .. }))
}

/// Where a dragged item would go, if it's into `state`'s.
fn aimed_at(board: BoardCtx, state: WorkItemState) -> Option<Option<i32>> {
    match *board.target.read() {
        Some(DropTarget::Item { state: aimed, before }) if aimed == state => Some(before),
        _ => None,
    }
}

/// The number of the item after each one in its state's, for dropping just
/// after it.
fn with_next(items: Vec<WorkItem>) -> Vec<(WorkItem, Option<i32>)> {
    let nexts: Vec<Option<i32>> = items.iter().skip(1).map(|item| Some(item.number)).chain([None]).collect();
    items.into_iter().zip(nexts).collect()
}

/// What makes a row or card a drag handle and a drop target. While another
/// item is dragged, its top and bottom halves (laid over it, reaching into
/// the gaps around it) say it would go just before or just after this one.
/// The item being dragged takes it back where it was.
#[component]
fn DropHalves(number: i32, state: WorkItemState, next: Option<i32>) -> Element {
    let board = use_board();
    let item_drag = match *board.drag.read() {
        Some(Drag::Item { number: dragged, .. }) => Some(dragged),
        _ => None,
    };
    // Not over the item being dragged: changing what's under the pointer
    // as a drag starts can cancel it. It catches its own (`DragSource`).
    if item_drag.is_none_or(|dragged| dragged == number) {
        return rsx! {};
    }
    rsx! {
        for (half, before) in [("wi-drop-half wi-drop-top", Some(number)), ("wi-drop-half wi-drop-bottom", next)] {
            div {
                key: "{half}",
                class: half,
                ondragenter: move |event| welcome_drop(board, &event, DropTarget::Item { state, before }),
                ondragover: move |event| welcome_drop(board, &event, DropTarget::Item { state, before }),
            }
        }
    }
}

/// The line showing where a dragged item would land: just before the row
/// or card it's in, or (`end`) after the last of a group or column.
#[component]
fn DropLine(#[props(default)] end: bool) -> Element {
    rsx! {
        span { class: if end { "wi-drop-line wi-drop-line-end" } else { "wi-drop-line" }, "aria-hidden": "true" }
    }
}

/// The list: a foldable group per state, in board order.
#[component]
fn ListView(items: Vec<WorkItem>) -> Element {
    let today = today();
    rsx! {
        div { class: "bw-scroll wi-list",
            for state in WorkItemState::ALL {
                ListGroup { key: "{state.slug()}", state, items: in_state(&items, state), today }
            }
        }
    }
}

#[component]
fn ListGroup(state: WorkItemState, items: Vec<WorkItem>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let mut collapsed = ctx.collapsed;
    let folded = collapsed.read().contains(&state);
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let toggle_label = if folded { format!("Show {label}") } else { format!("Hide {label}") };
    let first = items.first().map(|item| item.number);
    let aimed = aimed_at(board, state);
    // Over the head: on top (or into the group, folded).
    let to_top = DropTarget::Item { state, before: first };

    rsx! {
        section {
            class: "wi-group",
            "aria-label": "{label}",
            ondrop: move |event| drop_item(board, &event),
            div {
                class: if aimed.is_some() && (folded || aimed == Some(first)) { "wi-group-head wi-group-head-over" } else { "wi-group-head" },
                ondragenter: move |event| {
                    if dragging_item(board) {
                        welcome_drop(board, &event, to_top);
                    }
                },
                ondragover: move |event| {
                    if dragging_item(board) {
                        welcome_drop(board, &event, to_top);
                    }
                },
                button {
                    class: if folded { "wi-group-toggle" } else { "wi-group-toggle wi-group-toggle-open" },
                    r#type: "button",
                    "aria-expanded": !folded,
                    "aria-label": toggle_label,
                    onclick: move |_| {
                        let mut folds = collapsed.write();
                        match folds.iter().position(|folded| *folded == state) {
                            Some(at) => {
                                folds.remove(at);
                            }
                            None => folds.push(state),
                        }
                    },
                    span { class: "wi-chevron", Icon { paths: icon::CHEVRON_RIGHT, size: 14 } }
                    StateIcon { state }
                    span { class: "wi-group-name", "{label}" }
                    span { class: "wi-group-count", "{count}" }
                }
                if ctx.can_edit {
                    button {
                        class: "wi-icon-button",
                        r#type: "button",
                        title: "Add to {label}",
                        "aria-label": "Add a work item to {label}",
                        onclick: move |_| ctx.open_add(state),
                        Icon { paths: icon::PLUS, size: 14 }
                    }
                }
            }
            if !folded {
                if adding {
                    QuickAdd { state }
                }
                for (item, next) in with_next(items) {
                    ListRow { key: "{item.id}", item, next, today }
                }
                if aimed == Some(None) && first.is_some() {
                    DropLine { end: true }
                }
            }
        }
    }
}

#[component]
fn ListRow(item: WorkItem, next: Option<i32>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let id = ctx.board;
    let number = item.number;
    let state = item.state;
    let members = board.board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today);
    let lifted = matches!(*board.drag.read(), Some(Drag::Item { number: dragged, .. }) if dragged == number);
    let lined = !lifted && aimed_at(board, state) == Some(Some(number));

    rsx! {
        div {
            class: if lifted { "wi-row wi-row-lifted" } else { "wi-row" },
            draggable: if ctx.can_edit { "true" } else { "false" },
            ondragstart: move |event| {
                if ctx.can_edit {
                    start_drag(board, &event, Drag::Item { number, view: ctx }, &format!("#{number}"));
                }
            },
            ondragend: move |_| board.end_drag(),
            // The row being dragged, over itself: stays put.
            ondragenter: move |event| {
                if lifted {
                    welcome_drop(board, &event, DropTarget::Item { state, before: Some(number) });
                }
            },
            ondragover: move |event| {
                if lifted {
                    welcome_drop(board, &event, DropTarget::Item { state, before: Some(number) });
                }
            },
            if lined {
                DropLine {}
            }
            span { class: "wi-id", "#{number}" }
            // Not draggable itself, so dragging it drags the row.
            Link { class: "wi-row-title wi-stretch", to: Route::WorkItemPage { id, number }, draggable: "false", "{item.title}" }
            // Viewers see the pills, but can't open them.
            div { class: "wi-props", "inert": if !ctx.can_edit { "true" },
                StateSelect { value: item.state, number, onchange: move |to| ctx.move_to(number, to) }
                PrioritySelect { value: item.priority, number,
                    onchange: move |to| ctx.edit(number, |item| item.priority = to),
                }
                if let Some(due) = item.due_on {
                    DuePill { due, overdue, today }
                }
                AssigneeSelect { value: item.assignee.clone(), members, number, compact: true,
                    onchange: move |to| ctx.edit(number, |item| item.assignee = to),
                }
            }
            DropHalves { number, state, next }
        }
    }
}

/// The kanban: a column per state, side by side, scrolling sideways when
/// they don't fit. Cards drag up and down and between columns; each also
/// has its state as a pill, for keyboards and phones.
#[component]
fn KanbanView(items: Vec<WorkItem>) -> Element {
    let today = today();
    rsx! {
        div { class: "wi-kanban",
            for state in WorkItemState::ALL {
                KanbanColumn { key: "{state.slug()}", state, items: in_state(&items, state), today }
            }
        }
    }
}

#[component]
fn KanbanColumn(state: WorkItemState, items: Vec<WorkItem>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let first = items.first().map(|item| item.number);
    let aimed = aimed_at(board, state);
    // Anywhere in the column but on a card: last. Over the head: on top.
    let to_end = DropTarget::Item { state, before: None };
    let to_top = DropTarget::Item { state, before: first };

    rsx! {
        section {
            class: if aimed.is_some() { "wi-col wi-col-over" } else { "wi-col" },
            "aria-label": "{label}",
            ondragenter: move |event| {
                if dragging_item(board) {
                    welcome_drop(board, &event, to_end);
                }
            },
            ondragover: move |event| {
                if dragging_item(board) {
                    welcome_drop(board, &event, to_end);
                }
            },
            ondrop: move |event| drop_item(board, &event),
            div {
                class: "wi-col-head",
                ondragenter: move |event| {
                    if dragging_item(board) {
                        welcome_drop(board, &event, to_top);
                    }
                },
                ondragover: move |event| {
                    if dragging_item(board) {
                        welcome_drop(board, &event, to_top);
                    }
                },
                StateIcon { state }
                span { class: "wi-group-name", "{label}" }
                span { class: "wi-group-count", "{count}" }
                if ctx.can_edit {
                    button {
                        class: "wi-icon-button wi-col-add",
                        r#type: "button",
                        title: "Add to {label}",
                        "aria-label": "Add a work item to {label}",
                        onclick: move |_| ctx.open_add(state),
                        Icon { paths: icon::PLUS, size: 14 }
                    }
                }
            }
            div { class: "wi-col-body",
                if adding {
                    QuickAdd { state }
                }
                for (item, next) in with_next(items) {
                    KanbanCard { key: "{item.id}", item, next, today }
                }
                if aimed == Some(None) && first.is_some() {
                    DropLine { end: true }
                }
            }
        }
    }
}

#[component]
fn KanbanCard(item: WorkItem, next: Option<i32>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let id = ctx.board;
    let number = item.number;
    let state = item.state;
    let members = board.board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today);
    let lifted = matches!(*board.drag.read(), Some(Drag::Item { number: dragged, .. }) if dragged == number);
    let lined = !lifted && aimed_at(board, state) == Some(Some(number));

    rsx! {
        article {
            class: if lifted { "wi-card wi-card-lifted" } else { "wi-card" },
            draggable: if ctx.can_edit { "true" } else { "false" },
            ondragstart: move |event| {
                if ctx.can_edit {
                    start_drag(board, &event, Drag::Item { number, view: ctx }, &format!("#{number}"));
                }
            },
            ondragend: move |_| board.end_drag(),
            // The card being dragged, over itself: stays put.
            ondragenter: move |event| {
                if lifted {
                    welcome_drop(board, &event, DropTarget::Item { state, before: Some(number) });
                }
            },
            ondragover: move |event| {
                if lifted {
                    welcome_drop(board, &event, DropTarget::Item { state, before: Some(number) });
                }
            },
            if lined {
                DropLine {}
            }
            span { class: "wi-id", "#{number}" }
            // Not draggable itself, so dragging it drags the card.
            Link { class: "wi-card-title wi-stretch", to: Route::WorkItemPage { id, number }, draggable: "false",
                "{item.title}"
            }
            // Viewers see the pills, but can't open them.
            div { class: "wi-props", "inert": if !ctx.can_edit { "true" },
                StateSelect { value: item.state, number, onchange: move |to| ctx.move_to(number, to) }
                PrioritySelect { value: item.priority, number, compact: true,
                    onchange: move |to| ctx.edit(number, |item| item.priority = to),
                }
                if let Some(due) = item.due_on {
                    DuePill { due, overdue, today }
                }
                AssigneeSelect { value: item.assignee.clone(), members, number, compact: true,
                    onchange: move |to| ctx.edit(number, |item| item.assignee = to),
                }
            }
            DropHalves { number, state, next }
        }
    }
}

/// A title box at the top of a group or column: Enter adds the item there
/// and leaves the box open for the next; Esc (or leaving it empty) closes it.
#[component]
fn QuickAdd(state: WorkItemState) -> Element {
    let ctx = use_items();
    let mut adding = ctx.adding;
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let label = format!("New work item in {}", state.label());

    let add = move |event: FormEvent| {
        event.prevent_default();
        // Not disabled while busy: that would take the focus away.
        if busy() {
            return;
        }
        let title = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match ctx.create(title, state).await {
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
        form { class: "wi-quick", onsubmit: add,
            StateIcon { state }
            input {
                class: "wi-quick-input",
                r#type: "text",
                value: "{draft}",
                placeholder: "Work item title",
                maxlength: WorkItemInput::MAX_TITLE as i64,
                "aria-label": "{label}",
                onmounted: move |event| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    // Not while adding: closing would drop the item on
                    // its way in.
                    if event.key() == Key::Escape && !busy() {
                        adding.set(None);
                    }
                },
                onblur: move |_| {
                    if draft.read().trim().is_empty() && !busy() {
                        adding.set(None);
                    }
                },
            }
            span { class: "wi-quick-hint", if busy() { "Adding…" } else { "Enter to add" } }
            if let Some(err) = error() {
                p { class: "wi-quick-error", role: "alert", "{err}" }
            }
        }
    }
}

/// A state's icon, Plane's: a dashed ring for Backlog, a ring for Todo, a
/// half-filled one for In Progress, and filled discs with a check or a
/// cross cut out for Done and Cancelled. Colored by `work_items.css`.
#[component]
pub(super) fn StateIcon(state: WorkItemState, #[props(default = 14)] size: u32) -> Element {
    let class = format!("wi-state-icon wi-state-{}", state.slug());
    let shape = match state {
        WorkItemState::Backlog => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5", stroke_dasharray: "1.4 1.11" }
        },
        WorkItemState::Todo => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5" }
        },
        WorkItemState::InProgress => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5" }
            path { d: "M8 8V4a4 4 0 0 1 0 8Z", fill: "currentColor" }
        },
        WorkItemState::Done => rsx! {
            path { d: "{DISC} {CHECK_CUT}", fill: "currentColor", fill_rule: "evenodd" }
        },
        WorkItemState::Cancelled => rsx! {
            path { d: "{DISC} {CROSS_CUT}", fill: "currentColor", fill_rule: "evenodd" }
        },
    };
    rsx! {
        svg { class, width: "{size}", height: "{size}", view_box: "0 0 16 16", "aria-hidden": "true", {shape} }
    }
}

/// A disc of radius 7 on the 16 grid, for cutting shapes out of.
const DISC: &str = "M8 1a7 7 0 1 1 0 14a7 7 0 1 1 0-14Z";
/// A check, to cut out of `DISC`.
const CHECK_CUT: &str = "M5.37 7.63L7 9.27L10.61 5.26L11.79 6.34L7 11.53L4.23 8.77Z";
/// A cross, to cut out of `DISC`.
const CROSS_CUT: &str =
    "M10.79 6.41L9.2 8L10.79 9.59L9.59 10.79L8 9.2L6.41 10.79L5.21 9.59L6.8 8L5.21 6.41L6.41 5.21L8 6.8L9.59 5.21Z";

/// A priority's icon, Plane's: rising bars, as many lit as it's pressing,
/// an exclamation mark for Urgent and a dash for none.
#[component]
pub(super) fn PriorityIcon(priority: Priority, #[props(default = 14)] size: u32) -> Element {
    let class = format!("wi-priority-icon wi-priority-{}", priority.slug());
    let lit = match priority {
        Priority::High => 3,
        Priority::Medium => 2,
        Priority::Low => 1,
        Priority::Urgent | Priority::None => 0,
    };
    let shape = match priority {
        Priority::Urgent => rsx! {
            path {
                d: "M4.5 1.5h7a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3h-7a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3Z M7.2 4h1.6v5H7.2Z M7.2 10.4h1.6V12H7.2Z",
                fill: "currentColor",
                fill_rule: "evenodd",
            }
        },
        Priority::None => rsx! {
            rect { x: "3", y: "7.25", width: "10", height: "1.5", rx: "0.75", fill: "currentColor" }
        },
        _ => {
            // Three bars rising left to right, the first `lit` of them lit.
            let bars = [(2.0_f32, 5.0_f32), (6.5, 8.0), (11.0, 11.0)]
                .into_iter()
                .enumerate()
                .map(|(i, (x, height))| (i < lit, x, 13.5 - height, height));
            rsx! {
                for (on, x, y, height) in bars {
                    rect {
                        class: if on { "wi-bar" } else { "wi-bar wi-bar-off" },
                        x: "{x}",
                        y: "{y}",
                        width: "3",
                        height: "{height}",
                        rx: "1",
                        fill: "currentColor",
                    }
                }
            }
        }
    };
    rsx! {
        svg { class, width: "{size}", height: "{size}", view_box: "0 0 16 16", "aria-hidden": "true", {shape} }
    }
}

/// The pill's classes: icon only when `compact`.
fn pill_class(kind: &str, compact: bool) -> String {
    match compact {
        true => format!("wi-pill {kind} wi-pill-compact"),
        false => format!("wi-pill {kind}"),
    }
}

/// What a pill's menu is called: `what`, of item `number` if it's one of
/// many, with what it's set to.
fn select_label(what: &str, number: Option<i32>, value: &str) -> String {
    match number {
        Some(number) => format!("{what} of #{number}: {value}"),
        None => format!("{what}: {value}"),
    }
}

/// The page-unique id of item `number`'s `what` menu.
fn menu_id(what: &str, number: Option<i32>) -> String {
    match number {
        Some(number) => format!("wi-{what}-{number}"),
        None => format!("wi-{what}"),
    }
}

/// A state as a Plane pill (icon, then name) that opens a menu of them.
#[component]
pub(super) fn StateSelect(
    value: WorkItemState,
    onchange: EventHandler<WorkItemState>,
    /// The item's number, for the menu's name in a list of many.
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    rsx! {
        Dropdown {
            id: menu_id("state", number),
            class: pill_class("wi-pill-state", compact),
            label: select_label("State", number, value.label()),
            trigger: rsx! {
                StateIcon { state: value }
                span { class: "wi-pill-text", "{value.label()}" }
            },
            for state in WorkItemState::ALL {
                DropdownItem { key: "{state.slug()}", selected: state == value,
                    onclick: move |_| if state != value { onchange.call(state) },
                    StateIcon { state }
                    span { class: "dropdown-item-text", "{state.label()}" }
                }
            }
        }
    }
}

/// A priority as a pill that opens a menu of them, like `StateSelect`.
#[component]
pub(super) fn PrioritySelect(
    value: Priority,
    onchange: EventHandler<Priority>,
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    let kind = if value == Priority::Urgent { "wi-pill-priority wi-pill-urgent" } else { "wi-pill-priority" };
    rsx! {
        Dropdown {
            id: menu_id("priority", number),
            class: pill_class(kind, compact),
            label: select_label("Priority", number, value.label()),
            trigger: rsx! {
                PriorityIcon { priority: value }
                span { class: "wi-pill-text wi-pill-text-priority", "{value.label()}" }
            },
            for priority in Priority::ALL {
                DropdownItem { key: "{priority.slug()}", selected: priority == value,
                    onclick: move |_| if priority != value { onchange.call(priority) },
                    PriorityIcon { priority }
                    span { class: "dropdown-item-text", "{priority.label()}" }
                }
            }
        }
    }
}

/// Who's on an item, as a pill that opens a menu of the board's members and
/// "No one": their avatar, or an outline of a person.
#[component]
pub(super) fn AssigneeSelect(
    value: Option<PublicUser>,
    members: Vec<PublicUser>,
    onchange: EventHandler<Option<PublicUser>>,
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    let choices = assignee_choices(&members, value.as_ref());
    let current = value.as_ref().map(|user| user.id);
    let name = value.as_ref().map_or("No one", |user| user.display_name()).to_owned();

    rsx! {
        Dropdown {
            id: menu_id("assignee", number),
            class: pill_class("wi-pill-assignee", compact),
            label: select_label("Assignee", number, &name),
            align_end: compact,
            trigger: rsx! {
                if let Some(user) = &value {
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 16 }
                } else {
                    Icon { paths: icon::PERSON, size: 14 }
                }
                span { class: "wi-pill-text", "{name}" }
            },
            DropdownItem { selected: current.is_none(),
                onclick: move |_| if current.is_some() { onchange.call(None) },
                Icon { paths: icon::PERSON, size: 16 }
                span { class: "dropdown-item-text", "No one" }
            }
            if !choices.is_empty() {
                DropdownLabel { "Members" }
            }
            for user in choices {
                DropdownItem { key: "{user.id}", selected: current == Some(user.id),
                    onclick: {
                        let user = user.clone();
                        move |_| if current != Some(user.id) { onchange.call(Some(user.clone())) }
                    },
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 20 }
                    span { class: "dropdown-item-text", "{user.display_name()}" }
                }
            }
        }
    }
}

/// Who an item can be given to: the board's members, plus whoever has it
/// now if they've since left, so the menu can still show them.
fn assignee_choices(members: &[PublicUser], current: Option<&PublicUser>) -> Vec<PublicUser> {
    let mut choices = members.to_vec();
    if let Some(current) = current
        && !choices.iter().any(|user| user.id == current.id)
    {
        choices.push(current.clone());
    }
    choices
}

/// When an item is due, red once it's past and the item's still open.
#[component]
pub(super) fn DuePill(due: NaiveDate, overdue: bool, today: NaiveDate) -> Element {
    let when = due_label(due, today);
    let full = due.format("%A, %B %-d, %Y");
    rsx! {
        span {
            class: if overdue { "wi-pill wi-pill-due wi-pill-overdue" } else { "wi-pill wi-pill-due" },
            title: if overdue { "Overdue: due {full}" } else { "Due {full}" },
            Icon { paths: icon::CALENDAR, size: 14 }
            span { class: "wi-pill-text", "{when}" }
        }
    }
}

/// Today's date, the same on the server and in the browser so the first
/// render matches (UTC, so it can be a day out near midnight).
pub(super) fn today() -> NaiveDate {
    Utc::now().date_naive()
}

/// Past its due date and not done or cancelled.
pub(super) fn is_overdue(due: Option<NaiveDate>, state: WorkItemState, today: NaiveDate) -> bool {
    due.is_some_and(|due| due < today) && !state.is_closed()
}

/// "Oct 14", with the year when it isn't this one.
pub(super) fn due_label(due: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike;
    match due.year() == today.year() {
        true => due.format("%b %-d").to_string(),
        false => due.format("%b %-d, %Y").to_string(),
    }
}

/// How many are still to do: the count beside "Work items".
fn open_count(items: &[WorkItem]) -> usize {
    items.iter().filter(|item| !item.state.is_closed()).count()
}

/// The items in `state`, in the order given.
fn in_state(items: &[WorkItem], state: WorkItemState) -> Vec<WorkItem> {
    items.iter().filter(|item| item.state == state).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn user(id: u128) -> PublicUser {
        PublicUser { id: Uuid::from_u128(id), username: Some(format!("user{id}")), avatar_url: None }
    }

    fn item(number: i32, state: WorkItemState) -> WorkItem {
        WorkItem {
            id: Uuid::from_u128(number as u128),
            board_id: Uuid::nil(),
            space_id: Uuid::nil(),
            number,
            title: format!("Item {number}"),
            description: String::new(),
            state,
            priority: Priority::None,
            assignee: None,
            due_on: None,
            created_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            trashed_at: None,
        }
    }

    fn numbers(items: &[WorkItem], state: WorkItemState) -> Vec<i32> {
        in_state(items, state).iter().map(|item| item.number).collect()
    }

    #[test]
    fn dropped_items_land_where_dropped() {
        let items = [
            item(5, WorkItemState::Todo),
            item(4, WorkItemState::Done),
            item(3, WorkItemState::Todo),
            item(1, WorkItemState::Todo),
        ];
        // Down a place, within Todo.
        let moved = placed(&items, 5, WorkItemState::Todo, Some(1));
        assert_eq!(numbers(&moved, WorkItemState::Todo), [3, 5, 1]);
        // Last in Todo.
        let moved = placed(&items, 5, WorkItemState::Todo, None);
        assert_eq!(numbers(&moved, WorkItemState::Todo), [3, 1, 5]);
        // Into Done, on top.
        let moved = placed(&items, 3, WorkItemState::Done, Some(4));
        assert_eq!(numbers(&moved, WorkItemState::Done), [3, 4]);
        assert_eq!(numbers(&moved, WorkItemState::Todo), [5, 1]);
        // On itself, or just before the one after it: no change.
        assert_eq!(placed(&items, 3, WorkItemState::Todo, Some(3)), items.to_vec());
        assert_eq!(placed(&items, 3, WorkItemState::Todo, Some(1)), items.to_vec());
    }

    #[test]
    fn each_item_knows_the_next() {
        let pairs = with_next(vec![item(3, WorkItemState::Todo), item(1, WorkItemState::Todo)]);
        let nexts: Vec<(i32, Option<i32>)> = pairs.iter().map(|(item, next)| (item.number, *next)).collect();
        assert_eq!(nexts, [(3, Some(1)), (1, None)]);
    }

    #[test]
    fn overdue_is_past_due_and_still_open() {
        let today = date(2026, 10, 13);
        assert!(is_overdue(Some(date(2026, 10, 12)), WorkItemState::Todo, today));
        assert!(is_overdue(Some(date(2025, 1, 1)), WorkItemState::InProgress, today));
        assert!(!is_overdue(Some(today), WorkItemState::Todo, today));
        assert!(!is_overdue(Some(date(2026, 10, 14)), WorkItemState::Backlog, today));
        assert!(!is_overdue(None, WorkItemState::Todo, today));
        assert!(!is_overdue(Some(date(2026, 10, 1)), WorkItemState::Done, today));
        assert!(!is_overdue(Some(date(2026, 10, 1)), WorkItemState::Cancelled, today));
    }

    #[test]
    fn due_dates_show_the_year_only_when_its_another() {
        let today = date(2026, 10, 13);
        assert_eq!(due_label(date(2026, 10, 4), today), "Oct 4");
        assert_eq!(due_label(date(2027, 1, 14), today), "Jan 14, 2027");
    }

    #[test]
    fn items_group_by_state_in_order() {
        let items = [
            item(5, WorkItemState::Todo),
            item(4, WorkItemState::Done),
            item(3, WorkItemState::Todo),
            item(2, WorkItemState::Cancelled),
            item(1, WorkItemState::InProgress),
        ];
        let todo: Vec<i32> = in_state(&items, WorkItemState::Todo).iter().map(|item| item.number).collect();
        assert_eq!(todo, [5, 3]);
        assert!(in_state(&items, WorkItemState::Backlog).is_empty());
        assert_eq!(open_count(&items), 3);
    }

    #[test]
    fn a_departed_assignee_stays_a_choice() {
        let members = [user(1), user(2)];
        assert_eq!(assignee_choices(&members, Some(&user(2))).len(), 2);
        assert_eq!(assignee_choices(&members, None).len(), 2);
        let choices = assignee_choices(&members, Some(&user(9)));
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[2].id, Uuid::from_u128(9));
    }

    #[test]
    fn menus_name_their_item() {
        assert_eq!(select_label("State", Some(12), "Todo"), "State of #12: Todo");
        assert_eq!(select_label("State", None, "Todo"), "State: Todo");
        assert_ne!(menu_id("state", Some(12)), menu_id("state", None));
        assert_ne!(menu_id("state", Some(12)), menu_id("priority", Some(12)));
    }
}
