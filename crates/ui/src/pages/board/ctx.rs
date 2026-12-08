//! What everything inside a board shares (`BoardCtx`), and what's being
//! dragged around it and where to.

use std::collections::HashMap;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{channel_dialog::PeopleFor, space_dialog::IconFor, templates::TemplateFor, work_items::ItemsCtx};
use crate::{
    Route,
    components::{DialogSlot, Person},
    device_docs::DeviceDocs,
    stored,
};
use models::{
    board::{Access, Board, BoardNav, Permission},
    channel::Channel,
    page::{PAGE, PageFile, PageSummary},
    space::{Space, Visibility},
    sync::DocMeta,
    work_item::WorkItemState,
};

/// Each person's color where others see them (diagram pointers, carets in
/// text), by where they are among the board's members.
const PERSON_COLORS: [&str; 8] =
    ["#e5484d", "#3e63dd", "#30a46c", "#f76b15", "#8e4ec6", "#0090ff", "#d6409f", "#12a594"];

/// The open board and its side panel's contents, for everything inside it.
/// Only exists for members.
#[derive(Clone, Copy)]
pub(crate) struct BoardCtx {
    pub board: Signal<Board>,
    /// Who's signed in (`shell::use_me`), for what's theirs alone.
    pub me: Option<Uuid>,
    pub nav: Signal<BoardNav>,
    /// The board's documents on this device (`device_docs`).
    pub docs: DeviceDocs,
    /// Its pages and folders, out of the trash, from the documents on this
    /// device (`models::page::summaries`): the side panel's trees, made here or not.
    pub pages: Memo<Vec<PageSummary>>,
    /// `pages` by id and by parent, for the side panel's rows to look up
    /// rather than each go through them all.
    pub page_tree: Memo<PageTree>,
    /// What's being dragged, if anything.
    pub drag: Signal<Option<Drag>>,
    /// Where it would land if let go now, for the drop targets to light up.
    pub target: Signal<Option<DropTarget>>,
    /// Bumped when something's dropped on the side panel's Trash, so the
    /// trash's own page, if it's open, shows it.
    pub trashed: Signal<u64>,
    /// The space dialog, for a space (`None` for a new one).
    pub dialog: DialogSlot<Option<Space>>,
    /// The visibility dialog, for a space and the level it starts at.
    pub visibility: DialogSlot<(Space, Visibility)>,
    /// The icon dialog, for a space or a page.
    pub icon: DialogSlot<IconFor>,
    /// Full screen: what's open alone, header and all, over the side panel
    /// and the app's bars. Only in a space (`Route::in_space`); leaving
    /// for anywhere else turns it off. Toggled in `PaneHeader`.
    pub full: Signal<bool>,
    /// The channel dialog, for what it's for.
    pub people: DialogSlot<PeopleFor>,
    /// The template dialog, for where its new page goes.
    pub template: DialogSlot<TemplateFor>,
    /// The side panel's rows (spaces and pages, by id) opened or closed by
    /// hand, kept on this device (`load_expanded`, `set_expanded`). The
    /// rest go by their defaults.
    pub expanded: Signal<HashMap<Uuid, bool>>,
    /// A folder just made, which shows its name as a box to type a new
    /// one in where it was made: the side panel's tree (`"tree"`) or the
    /// space's own list (`"list"`; `folders::new_folder`).
    pub renaming: Signal<Option<(Uuid, &'static str)>>,
}

/// The board's pages (`BoardCtx::pages`) by id, and which are under which,
/// in their order there. Made once each time they change.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct PageTree {
    by_id: HashMap<Uuid, PageSummary>,
    children: HashMap<Uuid, Vec<Uuid>>,
}

impl PageTree {
    pub fn new(pages: &[PageSummary]) -> Self {
        let mut children: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for page in pages {
            if let Some(parent) = page.parent_id {
                children.entry(parent).or_default().push(page.id);
            }
        }
        let by_id = pages.iter().map(|page| (page.id, page.clone())).collect();
        PageTree { by_id, children }
    }

    pub fn get(&self, id: Uuid) -> Option<&PageSummary> {
        self.by_id.get(&id)
    }

    /// The pages and folders right under `parent`.
    pub fn children(&self, parent: Uuid) -> impl Iterator<Item = &PageSummary> {
        self.children.get(&parent).into_iter().flatten().filter_map(|id| self.by_id.get(id))
    }

    /// Whether `ancestor` is somewhere above `page` (not `page` itself), as
    /// `dnd::is_ancestor`.
    pub fn is_ancestor(&self, ancestor: Uuid, page: Uuid) -> bool {
        let mut at = page;
        // Bounded, in case of a cycle (the schema doesn't rule one out).
        for _ in 0..self.by_id.len() {
            let Some(parent) = self.by_id.get(&at).and_then(|p| p.parent_id) else {
                return false;
            };
            if parent == ancestor {
                return true;
            }
            at = parent;
        }
        false
    }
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
    /// Before, inside or after page `row` in the side panel's tree, in its
    /// space or another (`dnd::takes_page`).
    Page { row: Uuid, zone: Zone },
    /// Last at the top of space `space`'s page tree: a page dropped on the
    /// space's own row.
    Pages { space: Uuid },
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

    /// Whether the board has a public overview (its landing page), so a
    /// link to something in it is worth sharing: whoever can't open it
    /// lands there, to ask to join (`BoardLoader`), or on its public page
    /// if it has one.
    pub fn shareable(self) -> bool {
        self.board.read().visibility == models::board::Visibility::Public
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

    /// Whether you may change document `doc` (a diagram, a deck…): edit
    /// it, rename it, move it. Not while it's in the trash, or its space is.
    pub fn can_change(self, doc: &DocMeta) -> bool {
        self.can_change_in(doc.space, doc.trashed_at.is_some())
    }

    /// Whether you may put document `doc` in the trash, take it out or
    /// delete it for good: what your role allows, or, if you may add
    /// documents, one that only you have worked on. The server also checks
    /// what's under it (`Actor::may_bin`).
    pub fn can_bin(self, doc: &DocMeta) -> bool {
        // One made here and not sent yet has no maker on it.
        let mine = doc.created_by.is_none_or(|by| Some(by) == self.me);
        self.can_in(doc.space, Permission::Delete)
            || (self.can_in(doc.space, Permission::Edit) && mine && !doc.others_edited)
    }

    /// `can_bin`, for document `id` in `space`, as this device has it.
    pub fn can_bin_id(self, space: Uuid, id: Uuid) -> bool {
        self.can_in(space, Permission::Delete) || self.docs.meta(self.id(), id).is_some_and(|doc| self.can_bin(&doc))
    }

    /// `can_change`, for a document in `space` that's `trashed` or not.
    pub fn can_change_in(self, space: Uuid, trashed: bool) -> bool {
        self.can_in(space, Permission::Edit) && !trashed && self.space(space).is_some()
    }

    /// Your role here and what it allows (members always have one).
    pub fn access(self) -> Access {
        self.board.read().access.clone().unwrap_or_default()
    }

    /// A board member's name, if they're still on it.
    pub fn member_name(self, id: Uuid) -> Option<String> {
        let board = self.board.read();
        board.members.iter().find(|member| member.id == id).map(|member| member.display_name().to_owned())
    }

    /// How someone shows to others where they're working (their pointer,
    /// their caret): their username ("Someone" without one, or off the
    /// board: never their email), avatar and color. Peeked, for the loops
    /// that ask.
    pub fn person(self, id: Uuid) -> Person {
        let board = self.board.peek();
        let place = board.members.iter().position(|member| member.id == id);
        let member = place.map(|i| &board.members[i]);
        Person {
            id,
            name: member.and_then(|member| member.username.clone()).unwrap_or_else(|| "Someone".to_owned()),
            avatar_url: member.and_then(|member| member.avatar_url.clone()),
            color: PERSON_COLORS[place.unwrap_or(0) % PERSON_COLORS.len()],
        }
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
            let pages = self.pages.peek();
            rows.retain(|id, _| nav.spaces.iter().any(|s| s.id == *id) || pages.iter().any(|p| p.id == *id));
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
    /// them: a channel or space added, renamed or removed.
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

/// Adds an untitled page to `space` (under `parent`, if given) on this
/// device and opens it, for the side panel's and the pages list's "New
/// page". It goes to the server with the board's next push. Fails with
/// the sentence to show ("Couldn't add a page: …").
pub(crate) fn new_page(ctx: BoardCtx, space: Uuid, parent: Option<Uuid>) -> Result<(), String> {
    let board = ctx.id();
    let empty = PageFile { title: String::new(), emoji: None, template: false, body: String::new() };
    let page = serde_json::to_value(empty)
        .map_err(|err| err.to_string())
        .and_then(|value| ctx.docs.create(board, space, parent, &PAGE, &value))
        .map_err(|err| format!("Couldn't add a page: {err}"))?;
    if let Some(parent) = parent {
        ctx.set_expanded(parent, true);
    }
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
