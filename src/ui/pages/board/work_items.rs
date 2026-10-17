//! `/boards/<id>/items[?layout=kanban]`: a board's work items, Plane style,
//! as a list grouped by state or as a kanban with a column per state.
//!
//! Everything a row or card shows can be changed in place: state, priority
//! and who's on it are Plane's pills, each opening a menu
//! (`components::Dropdown`), and kanban cards drag between columns. Changes show at once and are put back, with
//! an error, if the save fails. Each group and column has a + to add an
//! item there by title alone; the rest is filled in on the item's page
//! (`work_item.rs`), which reuses the icons and pills from here.
//!
//! There's no push yet, so the list is refetched every so often to show
//! other members' changes, but never over a change still being saved here.

use chrono::{NaiveDate, Utc};
use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

use super::{PaneHeader, use_board};
use crate::{
    api,
    models::{
        user::PublicUser,
        work_item::{Priority, WorkItem, WorkItemInput, WorkItemState},
    },
    ui::{
        Route,
        components::{
            Avatar, Dropdown, DropdownItem, DropdownLabel,
            icon::{self, Icon},
        },
        error_text, sleep,
    },
};

/// How often the list checks for other members' changes, in milliseconds.
const POLL_MS: u32 = 15_000;

#[component]
pub fn WorkItems(id: Uuid, layout: String) -> Element {
    // Rendered on the server, so a shared link arrives filled in. Only the
    // board is a dependency: switching layouts keeps what's loaded.
    let loaded = use_server_future(use_reactive!(|id| async move {
        api::work_items::list_work_items(id).await.map_err(|err| error_text(&err))
    }))?;
    let kanban = layout == "kanban";

    match &*loaded.read() {
        None => rsx! {
            ItemsHeader { kanban, open: None }
            div { class: "bw-scroll", p { class: "feed-note", "Loading…" } }
        },
        Some(Err(err)) => rsx! {
            ItemsHeader { kanban, open: None }
            div { class: "bw-scroll", p { class: "feed-note feed-error", "Couldn't load the work items: {err}" } }
        },
        // Keyed, so moving to another board starts fresh.
        Some(Ok(items)) => rsx! {
            ItemsView { key: "{id}", board: id, items: items.clone(), kanban }
        },
    }
}

/// The loaded items and what's being done to them, shared by the groups,
/// columns, rows and cards below.
#[derive(Clone, Copy)]
struct ItemsCtx {
    board: Uuid,
    /// `ItemsView`'s, which saves run in (`spawn_here`): a row is remade
    /// when its item moves to another group, and a save spawned from the
    /// row itself would be dropped with it, unsent.
    scope: ScopeId,
    /// Newest first, as the server sends them.
    items: Signal<Vec<WorkItem>>,
    /// Saves still in flight; polls leave the list alone until they're done.
    saving: Signal<u32>,
    /// Bumped by every change made here, so a poll that set off before one
    /// can't undo it.
    changes: Signal<u64>,
    error: Signal<Option<String>>,
    /// The group or column whose quick add is open.
    adding: Signal<Option<WorkItemState>>,
    /// List groups folded away.
    collapsed: Signal<Vec<WorkItemState>>,
    /// The number of the kanban card being dragged.
    dragging: Signal<Option<i32>>,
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

    /// Opens the quick add in `state`'s group or column (unfolding it).
    fn open_add(mut self, state: WorkItemState) {
        self.collapsed.write().retain(|folded| *folded != state);
        self.adding.set(Some(state));
    }

    /// Moves an item to another state, straight away, putting it back if
    /// the save fails.
    fn move_to(self, number: i32, to: WorkItemState) {
        let Some(item) = self.item(number) else {
            return;
        };
        let from = item.state;
        if from == to {
            return;
        }
        self.replace(WorkItem { state: to, ..item });
        let guard = self.begin_save();
        self.spawn_here(async move {
            let _guard = guard;
            if let Err(err) = api::work_items::set_work_item_state(self.board, number, to).await {
                // Unless it's been moved again since.
                if let Some(now) = self.item(number).filter(|now| now.state == to) {
                    self.replace(WorkItem { state: from, ..now });
                }
                self.fail(&err);
            }
        });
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
        let created = api::work_items::create_work_item(self.board, input).await;
        drop(guard);
        let item = created.map_err(|err| error_text(&err))?;
        self.items.write().insert(0, item);
        Ok(())
    }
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
fn ItemsView(board: Uuid, items: Vec<WorkItem>, kanban: bool) -> Element {
    let ctx = use_context_provider(|| ItemsCtx {
        board,
        scope: current_scope_id(),
        items: Signal::new(items),
        saving: Signal::new(0),
        changes: Signal::new(0),
        error: Signal::new(None),
        adding: Signal::new(None),
        collapsed: Signal::new(Vec::new()),
        dragging: Signal::new(None),
    });
    let board_name = use_board().board.read().name.clone();

    // Other members' changes. Skipped while a save or a drag is under way,
    // and thrown away if a change was made here while it was fetching.
    use_future(move || async move {
        let mut items = ctx.items;
        loop {
            sleep(POLL_MS).await;
            if *ctx.saving.peek() > 0 || ctx.dragging.peek().is_some() {
                continue;
            }
            let before = *ctx.changes.peek();
            let Ok(fresh) = api::work_items::list_work_items(board).await else {
                continue;
            };
            let quiet = *ctx.saving.peek() == 0 && *ctx.changes.peek() == before && ctx.dragging.peek().is_none();
            if quiet && *items.peek() != fresh {
                items.set(fresh);
            }
        }
    });

    let shown = ctx.items.read().clone();
    let open = open_count(&shown);
    let mut error = ctx.error;

    rsx! {
        document::Title { "Work items · {board_name} · SandHouse" }
        ItemsHeader { kanban, open: Some(open) }
        if let Some(err) = error() {
            div { class: "wi-error", role: "alert",
                span { "Couldn't save that: {err}" }
                button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                    onclick: move |_| error.set(None),
                    Icon { paths: icon::CLOSE, size: 14 }
                }
            }
        }
        if shown.is_empty() && ctx.adding.read().is_none() {
            div { class: "bw-scroll",
                div { class: "wi-empty",
                    span { class: "wi-empty-icon", Icon { paths: icon::WORK_ITEMS, size: 28 } }
                    h2 { "No work items yet" }
                    p { "Work items are the board's to-do list: what needs doing, who's on it and how far along it is." }
                    button {
                        class: "button button-primary button-small",
                        r#type: "button",
                        onclick: move |_| ctx.open_add(WorkItemState::Backlog),
                        Icon { paths: icon::PLUS, size: 16 }
                        "Add the first one"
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

/// "Work items" and how many are open, then the layout switch and Add.
#[component]
fn ItemsHeader(kanban: bool, open: Option<usize>) -> Element {
    let id = use_board().id();
    let ctx = try_use_context::<ItemsCtx>();
    let list = Route::WorkItems { id, layout: String::new() };
    let board = Route::WorkItems { id, layout: "kanban".to_owned() };

    rsx! {
        PaneHeader {
            actions: rsx! {
                div { class: "wi-layouts", role: "group", "aria-label": "Layout",
                    LayoutLink { to: list, on: !kanban, icon: icon::LIST, label: "List" }
                    LayoutLink { to: board, on: kanban, icon: icon::KANBAN, label: "Kanban" }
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
            Icon { paths: icon::WORK_ITEMS, size: 16 }
            span { "Work items" }
            if let Some(open) = open {
                span { class: "wi-count", title: "{open} open", "{open}" }
            }
        }
    }
}

#[component]
fn LayoutLink(to: Route, on: bool, icon: &'static [&'static str], label: &'static str) -> Element {
    rsx! {
        Link {
            class: if on { "wi-layout wi-layout-on" } else { "wi-layout" },
            to,
            title: "{label}",
            "aria-label": "{label}",
            "aria-current": if on { "page" },
            Icon { paths: icon, size: 14 }
        }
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
    let mut collapsed = ctx.collapsed;
    let folded = collapsed.read().contains(&state);
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let toggle_label = if folded { format!("Show {label}") } else { format!("Hide {label}") };

    rsx! {
        section { class: "wi-group", "aria-label": "{label}",
            div { class: "wi-group-head",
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
                button {
                    class: "wi-icon-button",
                    r#type: "button",
                    title: "Add to {label}",
                    "aria-label": "Add a work item to {label}",
                    onclick: move |_| ctx.open_add(state),
                    Icon { paths: icon::PLUS, size: 14 }
                }
            }
            if !folded {
                if adding {
                    QuickAdd { state }
                }
                for item in items {
                    ListRow { key: "{item.id}", item, today }
                }
            }
        }
    }
}

#[component]
fn ListRow(item: WorkItem, today: NaiveDate) -> Element {
    let ctx = use_items();
    let id = ctx.board;
    let number = item.number;
    let members = use_board().board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today);

    rsx! {
        div { class: "wi-row",
            span { class: "wi-id", "#{number}" }
            Link { class: "wi-row-title wi-stretch", to: Route::WorkItemPage { id, number }, "{item.title}" }
            div { class: "wi-props",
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
        }
    }
}

/// The kanban: a column per state, side by side, scrolling sideways when
/// they don't fit. Cards drag between columns; each also has its state as
/// a pill, for keyboards and phones.
#[component]
fn KanbanView(items: Vec<WorkItem>) -> Element {
    let today = today();
    let over = use_signal(|| None::<WorkItemState>);
    rsx! {
        div { class: "wi-kanban",
            for state in WorkItemState::ALL {
                KanbanColumn { key: "{state.slug()}", state, items: in_state(&items, state), over, today }
            }
        }
    }
}

#[component]
fn KanbanColumn(
    state: WorkItemState,
    items: Vec<WorkItem>,
    over: Signal<Option<WorkItemState>>,
    today: NaiveDate,
) -> Element {
    let ctx = use_items();
    let mut over = over;
    let mut dragging = ctx.dragging;
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let lit = over() == Some(state) && dragging().is_some();

    rsx! {
        section {
            class: if lit { "wi-col wi-col-over" } else { "wi-col" },
            "aria-label": "{label}",
            // Both cancelled, to say a drop is welcome here.
            ondragenter: move |event| {
                event.prevent_default();
                if *over.peek() != Some(state) {
                    over.set(Some(state));
                }
            },
            ondragover: move |event| {
                event.prevent_default();
                if *over.peek() != Some(state) {
                    over.set(Some(state));
                }
            },
            ondrop: move |event| {
                event.prevent_default();
                if let Some(number) = dragging.take() {
                    ctx.move_to(number, state);
                }
                over.set(None);
            },
            div { class: "wi-col-head",
                StateIcon { state }
                span { class: "wi-group-name", "{label}" }
                span { class: "wi-group-count", "{count}" }
                button {
                    class: "wi-icon-button wi-col-add",
                    r#type: "button",
                    title: "Add to {label}",
                    "aria-label": "Add a work item to {label}",
                    onclick: move |_| ctx.open_add(state),
                    Icon { paths: icon::PLUS, size: 14 }
                }
            }
            div { class: "wi-col-body",
                if adding {
                    QuickAdd { state }
                }
                for item in items {
                    KanbanCard { key: "{item.id}", item, over, today }
                }
            }
        }
    }
}

#[component]
fn KanbanCard(item: WorkItem, over: Signal<Option<WorkItemState>>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let mut over = over;
    let mut dragging = ctx.dragging;
    let id = ctx.board;
    let number = item.number;
    let members = use_board().board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today);
    let lifted = dragging() == Some(number);

    rsx! {
        article {
            class: if lifted { "wi-card wi-card-lifted" } else { "wi-card" },
            draggable: "true",
            ondragstart: move |event| {
                let transfer = event.data_transfer();
                // Firefox won't start a drag without some data.
                let _ = transfer.set_data("text/plain", &format!("#{number}"));
                transfer.set_effect_allowed("move");
                dragging.set(Some(number));
            },
            ondragend: move |_| {
                dragging.set(None);
                over.set(None);
            },
            span { class: "wi-id", "#{number}" }
            // Not draggable itself, so dragging it drags the card.
            Link { class: "wi-card-title wi-stretch", to: Route::WorkItemPage { id, number }, draggable: "false",
                "{item.title}"
            }
            div { class: "wi-props",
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
        }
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
