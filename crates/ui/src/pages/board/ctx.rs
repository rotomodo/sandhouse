//! What everything inside a board shares (`BoardCtx`), and what's being
//! dragged around it and where to.

use std::collections::HashMap;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{channel_dialog::PeopleFor, space_dialog::IconFor, templates::TemplateFor, work_items::ItemsCtx};
use models::{
    board::{Access, Board, BoardNav, Permission},
    channel::Channel,
    page::PageSummary,
    space::{Space, Visibility},
    work_item::WorkItemState,
};
use crate::{Route, error_text, stored};

/// The open board and its side panel's contents, for everything inside it.
/// Only exists for members.
#[derive(Clone, Copy)]
pub(crate) struct BoardCtx {
    pub board: Signal<Board>,
    pub nav: Signal<BoardNav>,
    /// What's being dragged, if anything.
    pub drag: Signal<Option<Drag>>,
    /// Where it would land if let go now, for the drop targets to light up.
    pub target: Signal<Option<DropTarget>>,
    /// Bumped when something's dropped on the side panel's Trash, so the
    /// trash's own page, if it's open, shows it.
    pub trashed: Signal<u64>,
    /// The space the space dialog is about (`None` for a new one), and
    /// how many times it's been opened, so each opening starts fresh.
    pub dialog: Signal<(u64, Option<Space>)>,
    /// The space the visibility dialog is about and the level it starts
    /// at, and how many times it's been opened (`visibility::open`).
    pub visibility: Signal<(u64, Option<(Space, Visibility)>)>,
    /// The space or page the icon dialog is about, and how many times it's
    /// been opened (`space_dialog::open_icon`).
    pub icon: Signal<(u64, Option<IconFor>)>,
    /// Full screen: what's open alone, header and all, over the side panel
    /// and the app's bars. Only in a space (`Route::in_space`); leaving
    /// for anywhere else turns it off. Toggled in `PaneHeader`.
    pub full: Signal<bool>,
    /// What the channel dialog is for, and how many times it's been opened
    /// (`channel_dialog::open`).
    pub people: Signal<(u64, Option<PeopleFor>)>,
    /// Where the template dialog's new page goes, and how many times it's
    /// been opened (`templates::open`).
    pub template: Signal<(u64, Option<TemplateFor>)>,
    /// The page the page visibility dialog is about, and how many times
    /// it's been opened (`visibility::open_page`).
    pub page_visibility: Signal<(u64, Option<PageSummary>)>,
    /// The side panel's rows (spaces and pages, by id) opened or closed by
    /// hand, kept on this device (`load_expanded`, `set_expanded`). The
    /// rest go by their defaults.
    pub expanded: Signal<HashMap<Uuid, bool>>,
}

/// Something being dragged around the board.
// `Item` is the bigger by a few signals; there's only ever one of these.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy)]
pub(crate) enum Drag {
    /// A page from the side panel's tree.
    Page(Uuid),
    /// A space from the side panel.
    Space(Uuid),
    /// A work item from the list or kanban, which `view` shows (and does
    /// what's done to it, so the list changes at once).
    Item { number: i32, view: ItemsCtx },
}

/// Where a drag would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DropTarget {
    /// The Trash at the bottom of the side panel.
    Trash,
    /// Before, inside or after page `row` in the side panel's tree.
    Page { row: Uuid, zone: Zone },
    /// Just before space `before` in the side panel, or last.
    Space { before: Option<Uuid> },
    /// Into `state`'s items, just before item `before`, or last.
    Item { state: WorkItemState, before: Option<i32> },
}

/// Which part of a page's row a page is dragged over: its top quarter puts
/// the page just before it, its bottom quarter just after, and the middle
/// inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Zone {
    Before,
    Inside,
    After,
}

impl BoardCtx {
    pub fn id(self) -> Uuid {
        self.board.read().id
    }

    /// Whether your role lets you do `permission` here.
    pub fn can(self, permission: Permission) -> bool {
        self.board.read().can(permission)
    }

    /// Whether you may do `permission` in space `space`: anything in your
    /// own private space (the only private ones you're shown), else what
    /// your role allows.
    pub fn can_in(self, space: Uuid, permission: Permission) -> bool {
        self.nav.read().spaces.iter().any(|found| found.id == space && found.private) || self.can(permission)
    }

    /// Your role here and what it allows (members always have one).
    pub fn access(self) -> Access {
        self.board.read().access.clone().unwrap_or_default()
    }

    /// One of the board's spaces, as the side panel has it; `None` if it's
    /// not there (in the trash, or gone).
    pub fn space(self, id: Uuid) -> Option<Space> {
        self.nav.read().spaces.iter().find(|space| space.id == id).cloned()
    }

    /// Whether a side panel row was opened (`true`) or closed by hand.
    pub fn expanded(self, id: Uuid) -> Option<bool> {
        self.expanded.read().get(&id).copied()
    }

    /// Opens or closes a side panel row, and keeps that on this device.
    /// What's kept is only rows still on the board, so it doesn't grow.
    pub fn set_expanded(self, id: Uuid, open: bool) {
        let mut rows = self.expanded;
        {
            let nav = self.nav.peek();
            let mut rows = rows.write();
            rows.insert(id, open);
            rows.retain(|id, _| nav.spaces.iter().any(|s| s.id == *id) || nav.pages.iter().any(|p| p.id == *id));
        }
        stored::save(&expanded_key(self.id()), Some(&write_rows(&rows.peek())));
    }

    /// The rows kept on this device from last time, for a board just
    /// opened. Rows toggled while loading keep how they were toggled.
    pub async fn load_expanded(self) {
        let Some(text) = stored::load(&expanded_key(self.id())).await else { return };
        let mut rows = self.expanded;
        let mut rows = rows.write();
        for (id, open) in read_rows(&text) {
            rows.entry(id).or_insert(open);
        }
    }

    /// Refetches the side panel's contents, after something that changes
    /// them: a channel or page added, renamed or removed.
    pub fn refresh_nav(self) {
        spawn(self.fetch_nav());
    }

    /// `refresh_nav`, for callers that wait on it.
    pub async fn fetch_nav(self) {
        let mut nav = self.nav;
        let id = self.board.peek().id;
        if let Ok(fresh) = api::boards::board_nav(id).await
            && *nav.peek() != fresh
        {
            nav.set(fresh);
        }
    }

    /// One of the board's channels, as the side panel has it.
    pub fn channel(self, id: Uuid) -> Option<Channel> {
        self.nav.read().channels.iter().find(|channel| channel.id == id).cloned()
    }

    /// Marks where the drag would land, if that's somewhere new.
    pub fn aim(self, at: Option<DropTarget>) {
        let mut target = self.target;
        if *target.peek() != at {
            target.set(at);
        }
    }

    /// Forgets the drag: it was dropped or given up. Also on drop, not only
    /// on `dragend`, since what was dragged may have moved by then (to
    /// another group, say), and an element taken out mid-drag never hears
    /// its `dragend`.
    pub fn end_drag(self) {
        let mut drag = self.drag;
        if drag.peek().is_some() {
            drag.set(None);
        }
        self.aim(None);
    }
}

pub(crate) fn use_board() -> BoardCtx {
    use_context()
}

/// Adds an untitled page to `space` (under `parent`, if given) and opens
/// it, for the side panel's and the pages list's "New page".
pub(crate) async fn new_page(ctx: BoardCtx, space: Uuid, parent: Option<Uuid>) -> Result<(), String> {
    let board = ctx.id();
    let page = api::pages::create_page(board, space, parent, String::new()).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    navigator().push(Route::PageView { id: board, page });
    Ok(())
}

fn expanded_key(board: Uuid) -> String {
    format!("sidebar-open-{board}")
}

/// Rows as kept: `id:1` (open) or `id:0` (closed), by commas.
fn write_rows(rows: &HashMap<Uuid, bool>) -> String {
    rows.iter().map(|(id, open)| format!("{id}:{}", u8::from(*open))).collect::<Vec<_>>().join(",")
}

/// What `write_rows` wrote, skipping anything it can't read.
fn read_rows(text: &str) -> impl Iterator<Item = (Uuid, bool)> + '_ {
    text.split(',').filter_map(|row| {
        let (id, open) = row.split_once(':')?;
        let open = match open {
            "1" => true,
            "0" => false,
            _ => return None,
        };
        Some((id.parse().ok()?, open))
    })
}

#[cfg(test)]
mod expanded_tests {
    use super::*;

    #[test]
    fn rows_read_back_as_written() {
        let rows = HashMap::from([(Uuid::from_u128(1), true), (Uuid::from_u128(2), false)]);
        assert_eq!(read_rows(&write_rows(&rows)).collect::<HashMap<_, _>>(), rows);
        assert_eq!(read_rows("").count(), 0);
        // A broken row is skipped, not the lot.
        let mixed = format!("nonsense,{}:1,{}:7", Uuid::from_u128(3), Uuid::from_u128(4));
        assert_eq!(read_rows(&mixed).collect::<Vec<_>>(), [(Uuid::from_u128(3), true)]);
    }
}
