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
//! The list is fetched again when the gateway says the space has changed,
//! to show other members' changes, but never over a change still being
//! saved here, or mid-drag.
//!
//! The header's Cycle menu shows all items, one cycle's (sprint's), or
//! those in none (`cycles.rs`, which also has the dialog for managing
//! them); its Filter menu and search box narrow them further
//! (`filters.rs`). Items carry the todo board's labels (`labels.rs`, with
//! their picker and the dialog for managing them). Linear's keys work
//! here: `C` adds an item, `/` searches, `F` filters.
//!
//! Here: loading them, what's shared while they're shown (`ItemsCtx`), and
//! the header. `list.rs` and `kanban.rs` are the two layouts, `item.rs`
//! what they share (a row or card, dropping one, the quick add), and
//! `fields.rs` the icons and pills, also used by the item's page.

use dioxus::{
    core::{Runtime, ScopeId, current_scope_id},
    prelude::*,
};
use uuid::Uuid;

mod cycles;
mod fields;
mod filters;
mod item;
mod kanban;
mod labels;
mod list;

pub(super) use fields::{AssigneeSelect, CycleSelect, PrioritySelect, StateIcon, StateSelect, is_overdue, today};
pub(super) use labels::LabelSelect;

use cycles::{CycleBar, CycleFilter, CycleMenu};
use filters::{FilterBar, FilterMenu, Filters, SearchItems};
use kanban::KanbanView;
use labels::LabelsDialog;
use list::ListView;

use super::{PaneHeader, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use crate::{
    Route,
    cache::{Key, use_cache, use_cached},
    components::{
        EmptyState, LoadError, Loading,
        icon::{self, Icon},
        open_menu, use_shortcuts,
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::use_me,
};
use models::{
    account::WorkItemsLayout,
    board::Permission,
    gateway::Topic,
    order::insert_before,
    space::Space,
    user::PublicUser,
    work_item::{Cycle, Label, WorkItem, WorkItemChange, WorkItemInput, WorkItemState},
};

/// What a todo board loads: its items, the layout last used, its cycles
/// and its labels.
type Loaded = (Vec<WorkItem>, WorkItemsLayout, Vec<Cycle>, Vec<Label>);

/// How often the list checks for other members' changes while the gateway
/// isn't saying, in milliseconds.
const POLL_MS: u32 = 15_000;

#[component]
pub(super) fn WorkItems(space: Space, layout: String) -> Element {
    let id = space.board_id;
    let space_id = space.id;
    // Rendered on the server, so a shared link arrives filled in, in the
    // right layout; a list seen before shows at once, from the cache, and
    // `ItemsView` fetches it again. Only the space is a dependency:
    // switching layouts keeps what's loaded.
    let loaded = use_cached(
        (id, space_id),
        |(_, space)| Key::WorkItems(*space),
        |_| true,
        |(id, space_id)| async move {
            let items = api::work_items::list_work_items(id, space_id).await.map_err(|err| error_text(&err))?;
            // Not worth failing the page over; the list it is, and no
            // cycles or labels.
            let remembered = api::account::work_items_layout().await.unwrap_or_default();
            let cycles = api::work_items::list_cycles(id, space_id).await.unwrap_or_default();
            let labels = api::work_items::list_labels(id, space_id).await.unwrap_or_default();
            Ok::<Loaded, String>((items, remembered, cycles, labels))
        },
    )?;
    let stale = loaded.stale;
    // Switching sets this, so "Work items" opens the new one without a
    // refetch.
    let remembered = use_signal(|| None::<WorkItemsLayout>);
    let loaded_layout = match &loaded.result {
        Some(Ok((_, layout, _, _))) => *layout,
        _ => WorkItemsLayout::default(),
    };
    let shown = WorkItemsLayout::from_slug(&layout).unwrap_or(remembered().unwrap_or(loaded_layout));
    let kanban = shown == WorkItemsLayout::Kanban;

    match &loaded.result {
        None => rsx! {
            ItemsHeader { space: space.clone(), kanban, open: None, remembered }
            div { class: "bw-scroll", Loading {} }
        },
        Some(Err(err)) => rsx! {
            ItemsHeader { space: space.clone(), kanban, open: None, remembered }
            div { class: "bw-scroll", LoadError { what: "load the work items", err } }
        },
        // Keyed, so moving to another space starts fresh.
        Some(Ok((items, _, cycles, labels))) => keyed(rsx! {
            ItemsView {
                key: "{space_id}",
                space: space.clone(),
                items: items.clone(),
                cycles: cycles.clone(),
                labels: labels.clone(),
                kanban,
                remembered,
                stale,
            }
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
    /// The todo board's cycles, and which items are shown.
    cycles: Signal<Vec<Cycle>>,
    filter: Signal<CycleFilter>,
    /// The todo board's labels, by name.
    labels: Signal<Vec<Label>>,
    /// Who's on it, priority, labels, search (`filters.rs`).
    filters: Signal<Filters>,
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
        let done = to == WorkItemState::Done;
        crate::haptics::play(if done { crate::haptics::Haptic::Success } else { crate::haptics::Haptic::Light });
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
        crate::haptics::play(crate::haptics::Haptic::Light);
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

    /// Changes one field of an item and saves just that, straight away,
    /// putting it back if the save fails. `assignee` is who a
    /// `WorkItemChange::Assignee` names, to show.
    fn edit(self, number: i32, change: WorkItemChange, assignee: Option<PublicUser>) {
        let Some(before) = self.item(number) else {
            return;
        };
        let mut after = before.clone();
        change.apply_to(&mut after, assignee);
        if after == before {
            return;
        }
        self.replace(after.clone());
        let guard = self.begin_save();
        self.spawn_here(async move {
            let _guard = guard;
            let saved = api::work_items::change_work_item(self.board, number, change).await;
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
        let number = item.number;
        self.items.write().insert(0, item);
        self.into_shown_cycle(number);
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
fn ItemsView(
    space: Space,
    items: Vec<WorkItem>,
    cycles: Vec<Cycle>,
    labels: Vec<Label>,
    kanban: bool,
    remembered: Signal<Option<WorkItemsLayout>>,
    stale: bool,
) -> Element {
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
        cycles: Signal::new(cycles),
        filter: Signal::new(CycleFilter::All),
        labels: Signal::new(labels),
        filters: Signal::new(Filters::default()),
    });
    let board_name = board_ctx.board.read().name.clone();

    // Other members' changes. Skipped while a save or a drag is under way,
    // and thrown away if a change was made here while it was fetching.
    // Shown from the cache: straight away, then when the gateway says.
    let news = use_topic(Topic::Space(space_id));
    use_future(move || async move {
        let mut items = ctx.items;
        let busy = || *ctx.saving.peek() > 0 || board_ctx.drag.peek().is_some();
        let mut now = stale;
        loop {
            if !std::mem::take(&mut now) {
                news.changed(POLL_MS).await;
            }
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
            let mut cycles = ctx.cycles;
            if let Ok(fresh) = api::work_items::list_cycles(board, space_id).await
                && *cycles.peek() != fresh
            {
                cycles.set(fresh);
            }
            let mut labels = ctx.labels;
            if let Ok(fresh) = api::work_items::list_labels(board, space_id).await
                && *labels.peek() != fresh
            {
                labels.set(fresh);
            }
        }
    });

    // What's shown is what's kept, so coming back shows the latest,
    // changes made here included.
    let cache = use_cache();
    use_effect(move || {
        let (items, cycles, labels, layout) = ((ctx.items)(), (ctx.cycles)(), (ctx.labels)(), remembered());
        cache.update::<Loaded>(&Key::WorkItems(space_id), |kept| {
            kept.0 = items;
            kept.2 = cycles;
            kept.3 = labels;
            if let Some(layout) = layout {
                kept.1 = layout;
            }
        });
    });

    // Linear's keys: C adds an item, / searches, F filters.
    use_shortcuts(&["c", "/", "f"], move |key| match key {
        "c" if ctx.can_edit => ctx.open_add(WorkItemState::Backlog),
        "/" => {
            document::eval(&format!("document.getElementById({:?})?.focus()", filters::SEARCH));
        }
        "f" => open_menu(filters::MENU),
        _ => {}
    });

    let all = ctx.items.read().clone();
    let open = open_count(&all);
    let filter = (ctx.filter)();
    let narrowed = ctx.filters.read().clone();
    let in_cycle: Vec<WorkItem> = all.iter().filter(|item| filter.keeps(item)).cloned().collect();
    let shown: Vec<WorkItem> = in_cycle.iter().filter(|item| narrowed.keeps(item)).cloned().collect();
    let (shown_count, of) = (shown.len(), in_cycle.len());
    let mut error = ctx.error;

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        ItemsHeader { space: space.clone(), kanban, open: Some(open), remembered }
        CycleBar {}
        FilterBar { shown: shown_count, of }
        if ctx.can_edit {
            LabelsDialog {}
        }
        if let Some(err) = error() {
            div { class: "wi-error", role: "alert",
                span { "Couldn't save that: {err}" }
                button { class: "wi-icon-button", r#type: "button", title: "Dismiss", "aria-label": "Dismiss",
                    onclick: move |_| error.set(None),
                    Icon { paths: icon::CLOSE, size: 14 }
                }
            }
        }
        if all.is_empty() && !(ctx.started)() {
            div { class: "bw-scroll",
                EmptyState { icon: icon::WORK_ITEMS, title: "No work items yet", class: "wi-empty", icon_size: 28,
                    action: rsx! {
                        if ctx.can_edit {
                            button {
                                class: "button button-primary button-small",
                                r#type: "button",
                                onclick: move |_| ctx.open_add(WorkItemState::Backlog),
                                Icon { paths: icon::PLUS, size: 16 }
                                "Add the first one"
                            }
                        }
                    },
                    "Work items are the to-do list: what needs doing, who's on it and how far along it is."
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
fn ItemsHeader(
    space: Space,
    kanban: bool,
    open: Option<usize>,
    remembered: Signal<Option<WorkItemsLayout>>,
) -> Element {
    let ctx = try_use_context::<ItemsCtx>().filter(|ctx| ctx.can_edit);
    let mut error = try_use_context::<ItemsCtx>().map(|ctx| ctx.error);
    let me = use_me().map(|me| me.id);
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
                if try_use_context::<ItemsCtx>().is_some() {
                    SearchItems {}
                    FilterMenu { me }
                    CycleMenu {}
                }
                div { class: "wi-layouts", role: "group", "aria-label": "Layout",
                    LayoutLink { space: space_id, layout: WorkItemsLayout::List, on: !kanban, remembered, icon: icon::LIST, label: "List" }
                    LayoutLink { space: space_id, layout: WorkItemsLayout::Kanban, on: kanban, remembered, icon: icon::KANBAN, label: "Kanban" }
                }
                if let Some(ctx) = ctx {
                    button {
                        class: "button button-primary wi-add-button",
                        r#type: "button",
                        title: "Add work item (C)",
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
            to: Route::SpacePage { id, space, folder: None, layout: layout.slug().to_owned() },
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

/// How many are still to do: the count beside "Work items".
fn open_count(items: &[WorkItem]) -> usize {
    items.iter().filter(|item| !item.state.is_closed()).count()
}

/// The items in `state`, in the order given.
fn in_state(items: &[WorkItem], state: WorkItemState) -> Vec<WorkItem> {
    items.iter().filter(|item| item.state == state).cloned().collect()
}

#[cfg(test)]
pub(super) mod tests {
    use chrono::Utc;

    use super::{item::with_next, *};
    use models::work_item::Priority;

    pub(in crate::pages::board::work_items) fn item(number: i32, state: WorkItemState) -> WorkItem {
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
            subitems: Default::default(),
            cycle_id: None,
            labels: Vec::new(),
            comments: 0,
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
}
