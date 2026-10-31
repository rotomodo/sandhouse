//! The live Markdown editor, for board pages and work item descriptions:
//! the text shows rendered, cut into blocks (`blocks`), and clicking a
//! block turns it into its Markdown to type in, with the cursor about
//! where the click was. Leave it (click elsewhere, Esc, an arrow key off
//! its end) and it renders again.
//!
//! - **Enter** ends a paragraph or heading and starts a new block, carries
//!   a list or quote on (an empty item ends it), and is a plain line break
//!   inside code, equations and tables. Shift+Enter is always a line break.
//!   Backspace at a block's start joins it to the one above.
//! - **`/`** at the start of a line or after a space opens the commands:
//!   headings, lists, equations, tables, emoji… (`blocks::COMMANDS`), found
//!   by typing on. Each block's **+** opens them too, for a new block
//!   below. In a table's cell it offers what fits in one
//!   (`blocks::CELL_COMMANDS`).
//! - **Emoji** (`emoji`): `/emoji`, or `:` at the start of a word and two
//!   letters of a name or shortcode (`:ta`), opens a list to pick from as
//!   you type on; a whole shortcode closed with `:` (`:tada:`) becomes its
//!   emoji straight away. In cells too.
//! - **Right-click** on selected text, rendered or in the Markdown, gives
//!   formatting (bold, a link, an equation…); Ctrl/Cmd+B, I, K and E do
//!   the same while typing.
//! - **Tables** open as a grid (`table`), a box per cell: Tab and Enter
//!   move on like a sheet, the + on the right adds a column and the one
//!   below a row, a row's handle on its left drags it elsewhere, and each
//!   heading's ▾ (or right-click on any cell) has the rest: sorting by
//!   that column, rows and columns added, moved or deleted, a checkbox
//!   column, or "Edit as Markdown" for the text, for the rest of the
//!   visit. `/table` starts one. A table typed out by hand stays text
//!   until you leave it. A `[ ]` or `[x]` cell is a checkbox, ticked with
//!   a click whether the table's open or not.
//!
//! What's typed goes to `on_change` as the whole text, blocks joined by a
//! blank line; the page decides when to save. `on_leave` says editing has
//! stopped (focus left the editor), to save straight away.
//!
//! The browser's half (`editor.js`) watches keys and clicks as they happen
//! and tells this side, which owns the text.
//!
//! It's being replaced by a CodeMirror editor (`code`), which shows the
//! Markdown styled as it's typed, Obsidian style. That one's used instead
//! where it's been switched on (`set_code_editor`), until it does all of
//! the above. It has all of it, from the same code: tables are the same
//! grid with the same menu (`table`), and its `/` commands, emoji, link
//! picker and formatting list and do what these do (`code::menus`). A
//! block's + has no counterpart there: `/` on an empty line does it.

pub mod blocks;
pub mod code;
pub mod emoji;
pub mod format;
pub mod table;

use std::collections::HashSet;

use dioxus::{html::FileData, prelude::*};
use serde::{Deserialize, Serialize};

use self::{
    blocks::{Action, Applied, COMMANDS, Command, Enter, Kind},
    format::{Format, byte_to_utf16, format_edit, utf16_to_byte},
    table::{Align, Check, TABLE_OPS, Table, TableOp},
};
use crate::{
    components::{
        item_links::LinkSource,
        pictures::{PictureTarget, picture_markdown},
        markdown::{Markdown, MarkdownHtml, WikiMarkdown, to_editor_html, use_item_links},
    },
    sleep,
};
use models::item::LinkTarget;

pub use self::code::{set_code_editor, use_code_editor};

const ENGINE: &str = include_str!("editor.js");

/// How long typing in the link picker pauses before it searches, in
/// milliseconds; and the longest search it keeps open for.
const LINK_SEARCH_MS: u32 = 150;
const MAX_LINK_SEARCH: usize = 80;

/// What an empty block says while you're in it, or an empty page.
pub const PLACEHOLDER: &str = "Write in markdown. Type '/' for commands.";

/// The formatting a right-click on selected text offers.
const FORMATS: &[Format] = &[
    Format::Bold,
    Format::Italic,
    Format::Strike,
    Format::Code,
    Format::Link,
    Format::Equation,
    Format::H1,
    Format::H2,
    Format::H3,
    Format::Quote,
    Format::Bullets,
    Format::Numbered,
    Format::Checklist,
];

/// The formatting in a table's cell: one line, so nothing that takes lines.
const CELL_FORMATS: &[Format] = &[Format::Bold, Format::Italic, Format::Strike, Format::Code, Format::Link, Format::Equation];

/// The editor, or for someone who can't edit (`editable` false) just the
/// text, rendered, with `empty` if there's none.
#[component]
pub fn LiveEditor(
    /// The root element's id; blocks' text boxes are `<id>-b<n>`.
    id: String,
    source: String,
    editable: bool,
    on_change: EventHandler<String>,
    #[props(default)] on_leave: EventHandler<()>,
    /// A wiki's `[[links]]` (see `WikiMarkdown`); `None` outside wikis.
    #[props(default)]
    wiki_links: Option<Vec<(String, String)>>,
    #[props(default)] empty: String,
    /// Bumped to start editing at the top (Enter in a page's title).
    #[props(default)]
    start: Option<Signal<u64>>,
    /// Told the text when a change to `source` from outside has been taken
    /// in and shown. With it, one that comes while a block's being typed in
    /// waits until it's left, and lands then; without, it's dropped (the
    /// parent's `source` is expected to follow `on_change`).
    #[props(default)]
    on_shown: Option<EventHandler<String>>,
) -> Element {
    let code = use_code_editor();
    if !editable {
        return match wiki_links {
            Some(links) => rsx! { WikiMarkdown { source, links, empty } },
            None => rsx! { Markdown { source, empty } },
        };
    }
    if code {
        return rsx! { code::CodeEditor { id, source, on_change, on_leave, wiki_links, start, on_shown } };
    }
    rsx! { Editing { id, source, on_change, on_leave, wiki_links, start, on_shown } }
}

#[derive(Clone, PartialEq, Debug)]
struct Block {
    /// Stays with the block as it's edited and others come and go.
    key: u64,
    text: String,
}

/// An open menu, under a block.
#[derive(Clone, PartialEq, Debug)]
struct Menu {
    block: u64,
    /// The table cell (row, column) it's for, when it's `/` or emoji typed
    /// in one: what it edits is that cell's text, not the block's.
    cell: Option<(usize, usize)>,
    kind: MenuKind,
    /// Where it opens, in pixels from the block's top left.
    x: f64,
    y: f64,
    selected: usize,
}

#[derive(Clone, PartialEq, Debug)]
enum MenuKind {
    /// After `/` at byte `slash`, with the cursor (the query's end) at
    /// `caret`.
    Slash { slash: usize, caret: usize },
    /// A block's +: a new block below.
    Insert,
    /// Formatting for `start..end` (bytes).
    Format { start: usize, end: usize },
    /// A table's rows and columns, from the cell at `row`, `col`.
    Table { row: usize, col: usize },
    /// Formatting for `start..end` (bytes) of a table's cell.
    CellFormat { row: usize, col: usize, start: usize, end: usize },
    /// Emoji, for what's typed between the `:` at byte `colon` and the
    /// cursor at `caret`.
    Emoji { colon: usize, caret: usize },
    /// Things on the board to link to (`/link`) or, with `embed`, show in
    /// place (`/embed`), found by what's typed between the `@` at byte `at`
    /// and the cursor at `caret`.
    Link { at: usize, caret: usize, embed: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Command(&'static Command),
    Format(Format),
    Table(TableOp),
    Emoji(&'static emojis::Emoji),
    /// The link picker's `n`th find (`Ed::targets`).
    Target(usize),
}

/// Where a key in a table's cell goes (see `editor.js`).
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
enum Dir {
    /// Tab: the next cell along, then the next row's; past the last cell,
    /// a new row.
    Next,
    /// Shift+Tab.
    Prev,
    /// Shift+Enter, or the up arrow: past the top, the block above.
    Up,
    /// The down arrow: past the foot, the block below.
    Down,
    /// Enter: the cell below; past the foot, a new block.
    Enter,
    /// An arrow at the text's start or end: the cell before or after.
    Left,
    Right,
}

/// What `editor.js` says. Offsets are UTF-16, as JS counts.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromJs {
    Enter { key: u64, value: String, at: usize },
    Merge { key: u64, value: String },
    Up { key: u64, value: String },
    Down { key: u64, value: String },
    Escape {},
    Format { key: u64, value: String, letter: String, start: usize, end: usize },
    Slash { key: u64, value: String, at: usize, x: f64, y: f64 },
    Caret { key: u64, value: String, at: usize },
    /// `:` (at `at`) and two letters typed, the cursor at `caret`.
    Colon { key: u64, value: String, at: usize, caret: usize, x: f64, y: f64 },
    Context { key: u64, value: String, start: usize, end: usize, x: f64, y: f64 },
    MenuKey { key: String },
    /// `cell` is the row and column, for a click in a rendered table.
    Click {
        key: u64,
        before: String,
        rendered: String,
        #[serde(default)]
        cell: Option<[usize; 2]>,
    },
    // From a table's cells, while it's a grid; `value` is the cell's text.
    CellKey { key: u64, row: usize, col: usize, value: String, dir: Dir },
    CellFormat { key: u64, row: usize, col: usize, value: String, letter: String, start: usize, end: usize },
    CellContext { key: u64, row: usize, col: usize, value: String, start: usize, end: usize, x: f64, y: f64 },
    // `Slash`, `Caret` and `Colon`, typed in a cell.
    CellSlash { key: u64, row: usize, col: usize, value: String, at: usize, x: f64, y: f64 },
    CellCaret { key: u64, row: usize, col: usize, value: String, at: usize },
    CellColon { key: u64, row: usize, col: usize, value: String, at: usize, caret: usize, x: f64, y: f64 },
    /// Right-click on a rendered table's cell, nothing selected, or a
    /// heading's ▾ in the grid.
    CellMenu { key: u64, row: usize, col: usize, x: f64, y: f64 },
    /// A checkbox cell clicked, in a rendered table or the grid.
    Toggle { key: u64, row: usize, col: usize },
    /// Backspace or Delete on a checkbox cell in the grid: back to text.
    CellClear { key: u64, row: usize, col: usize },
    /// A row dragged by its handle from `from` to `to` (the header is 0).
    RowMove { key: u64, from: usize, to: usize },
    /// Right-click on text selected in a rendered block.
    ContextRendered { key: u64, before: String, selected: String, rendered: String, x: f64, y: f64 },
    Left,
    Dismiss,
}

impl FromJs {
    /// The block and its text, for those from a text box.
    fn typed(&self) -> Option<(u64, &str)> {
        match self {
            FromJs::Enter { key, value, .. }
            | FromJs::Merge { key, value }
            | FromJs::Up { key, value }
            | FromJs::Down { key, value }
            | FromJs::Format { key, value, .. }
            | FromJs::Slash { key, value, .. }
            | FromJs::Caret { key, value, .. }
            | FromJs::Colon { key, value, .. }
            | FromJs::Context { key, value, .. } => Some((*key, value)),
            _ => None,
        }
    }

    /// The cell and its text, for those from a table's cell.
    fn cell_typed(&self) -> Option<(u64, usize, usize, &str)> {
        match self {
            FromJs::CellKey { key, row, col, value, .. }
            | FromJs::CellFormat { key, row, col, value, .. }
            | FromJs::CellContext { key, row, col, value, .. }
            | FromJs::CellSlash { key, row, col, value, .. }
            | FromJs::CellCaret { key, row, col, value, .. }
            | FromJs::CellColon { key, row, col, value, .. } => Some((*key, *row, *col, value)),
            _ => None,
        }
    }
}

/// What it's told.
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToJs {
    /// Focus block `key`'s text box (or with `cell`, that row and column's
    /// box in its grid) once it holds `len` units of text, and select
    /// `start..end`.
    Focus { key: u64, cell: Option<[usize; 2]>, start: usize, end: usize, len: usize },
    Menu { open: bool },
    /// Open the file box for `/image` (`.le-picture`).
    PickPicture,
}

#[derive(Serialize)]
struct Init<'a> {
    id: &'a str,
}

/// The editor's state, `Copy` for every handler to hold.
#[derive(Clone, Copy)]
struct Ed {
    blocks: Signal<Vec<Block>>,
    next: Signal<u64>,
    active: Signal<Option<u64>>,
    /// The active block is a table, shown as a grid.
    grid: Signal<bool>,
    /// Tables switched to "Edit as Markdown", which open as text from then
    /// on (until the page is opened again).
    raw: Signal<HashSet<u64>>,
    menu: Signal<Option<Menu>>,
    /// The text as last sent to `on_change` (or given): a `source` that
    /// differs is a change from outside, to show.
    emitted: Signal<String>,
    js: Signal<Option<document::Eval>>,
    on_change: EventHandler<String>,
    on_leave: EventHandler<()>,
    /// What links to other things are made from and shown with, if the
    /// page has one (`item_links`): without it, no `/link`.
    links: Option<LinkSource>,
    /// What the link picker found, for what it last searched, and the
    /// search `targets` answer (behind `searched` while one's out).
    targets: Signal<Vec<LinkTarget>>,
    searched: Signal<Option<String>>,
    answered: Signal<Option<String>>,
    /// Where `/image` keeps pictures, if the page has somewhere: without
    /// it, no `/image`.
    pictures: Option<PictureTarget>,
    /// The block a picture being picked goes after.
    picture_for: Signal<Option<u64>>,
    uploading: Signal<bool>,
    picture_error: Signal<Option<String>>,
    /// Bumped after each pick, so picking the same file again counts.
    picks: Signal<u32>,
}

impl Ed {
    fn index(self, key: u64) -> Option<usize> {
        self.blocks.peek().iter().position(|block| block.key == key)
    }

    fn text(self, key: u64) -> Option<String> {
        self.blocks.peek().iter().find(|block| block.key == key).map(|block| block.text.clone())
    }

    fn new_key(self) -> u64 {
        let mut next = self.next;
        let key = *next.peek();
        next.set(key + 1);
        key
    }

    fn send(self, msg: ToJs) {
        if let Some(js) = *self.js.peek() {
            let _ = js.send(msg);
        }
    }

    /// Tells `on_change`, if the text's changed.
    fn emit(self) {
        let text = blocks::join(self.blocks.peek().iter().map(|block| block.text.as_str()));
        let mut emitted = self.emitted;
        if *emitted.peek() != text {
            emitted.set(text.clone());
            self.on_change.call(text);
        }
    }

    fn set_text(self, key: u64, text: String) {
        let mut blocks = self.blocks;
        if let Some(block) = blocks.write().iter_mut().find(|block| block.key == key) {
            block.text = text;
        }
        self.emit();
    }

    /// Edits block `key`, with `start..end` (bytes) selected.
    fn focus(self, key: u64, start: usize, end: usize) {
        let Some(text) = self.text(key) else {
            return;
        };
        let mut active = self.active;
        if *active.peek() != Some(key) {
            active.set(Some(key));
        }
        let mut grid = self.grid;
        if *grid.peek() {
            grid.set(false);
        }
        self.close_menu();
        let (start, end) = (byte_to_utf16(&text, start), byte_to_utf16(&text, end));
        self.send(ToJs::Focus { key, cell: None, start, end, len: text.encode_utf16().count() });
    }

    /// Block `key` as a table to edit as a grid: not one switched to text,
    /// and it is one.
    fn table(self, key: u64) -> Option<Table> {
        if self.raw.peek().contains(&key) {
            return None;
        }
        self.text(key).filter(|text| Kind::of(text) == Kind::Table).and_then(|text| Table::parse(&text))
    }

    /// Edits table block `key` as a grid, in the cell at `row`, `col`, with
    /// `start..end` (bytes of its text; past the end is the end) selected.
    fn focus_cell(self, key: u64, row: usize, col: usize, start: usize, end: usize) {
        let Some(table) = self.table(key) else {
            return self.focus(key, 0, 0);
        };
        let (row, col) = (row.min(table.rows.len() - 1), col.min(table.cols() - 1));
        let text = table.cell(row, col);
        let mut active = self.active;
        if *active.peek() != Some(key) {
            active.set(Some(key));
        }
        let mut grid = self.grid;
        if !*grid.peek() {
            grid.set(true);
        }
        self.close_menu();
        let (start, end) = (byte_to_utf16(text, start), byte_to_utf16(text, end));
        self.send(ToJs::Focus { key, cell: Some([row, col]), start, end, len: text.encode_utf16().count() });
    }

    /// Edits block `key` coming from the block above (at its start) or
    /// below (`at_end`): a table as a grid, anything else as text.
    fn enter_block(self, key: u64, at_end: bool) {
        if let Some(table) = self.table(key) {
            let row = if at_end { table.rows.len() - 1 } else { 0 };
            let at = if at_end { usize::MAX } else { 0 };
            return self.focus_cell(key, row, 0, at, at);
        }
        let at = if at_end { self.text(key).map_or(0, |text| text.len()) } else { 0 };
        self.focus(key, at, at);
    }

    fn set_cell(self, key: u64, row: usize, col: usize, value: &str) {
        let Some(mut table) = self.table(key) else {
            return;
        };
        if table.cell(row, col) != value {
            table.set(row, col, value);
            self.set_text(key, table.to_markdown());
        }
    }

    /// Ticks or unticks a checkbox cell. Works on a table that isn't open
    /// (ticked where it's rendered), and leaves the grid as it was.
    fn toggle_cell(self, key: u64, row: usize, col: usize) {
        let Some(text) = self.text(key).filter(|text| Kind::of(text) == Kind::Table) else {
            return;
        };
        let Some(mut table) = Table::parse(&text) else {
            return;
        };
        if table.toggle(row, col) {
            self.set_text(key, table.to_markdown());
        }
    }

    /// A row dragged elsewhere; the cursor goes with it.
    fn move_row(self, key: u64, from: usize, to: usize) {
        let Some(mut table) = self.table(key) else {
            return;
        };
        if table.move_row(from, to) {
            self.set_text(key, table.to_markdown());
            self.focus_cell(key, to, 0, usize::MAX, usize::MAX);
        }
    }

    fn format_cell(self, key: u64, row: usize, col: usize, start: usize, end: usize, format: Format) {
        let Some(table) = self.table(key) else {
            return;
        };
        let text = table.cell(row, col).to_owned();
        let edit = format_edit(&text, start, end, format);
        self.set_cell(key, row, col, &edit.apply(&text));
        self.focus_cell(key, row, col, edit.select.0, edit.select.1);
    }

    fn table_op(self, key: u64, row: usize, col: usize, op: TableOp) {
        let Some(mut table) = self.table(key) else {
            return;
        };
        match op {
            TableOp::AsMarkdown => {
                let mut raw = self.raw;
                raw.write().insert(key);
                let at = self.text(key).map_or(0, |text| table::row_start(&text, row));
                self.focus(key, at, at);
            }
            TableOp::DeleteTable => {
                self.set_text(key, String::new());
                self.focus(key, 0, 0);
            }
            _ => {
                let Some((row, col)) = op.apply(&mut table, row, col) else {
                    return;
                };
                if table.is_empty() {
                    self.set_text(key, String::new());
                    return self.focus(key, 0, 0);
                }
                self.set_text(key, table.to_markdown());
                self.focus_cell(key, row, col, usize::MAX, usize::MAX);
            }
        }
    }

    /// A key that leaves a table's cell for another, or the table.
    fn cell_move(self, key: u64, row: usize, col: usize, dir: Dir) {
        let Some(mut table) = self.table(key) else {
            return;
        };
        let (last_row, last_col) = (table.rows.len() - 1, table.cols() - 1);
        let end = usize::MAX;
        let (row, col, at) = match dir {
            Dir::Next | Dir::Right if col < last_col => (row, col + 1, if dir == Dir::Right { 0 } else { end }),
            Dir::Next | Dir::Right if row < last_row => (row + 1, 0, if dir == Dir::Right { 0 } else { end }),
            Dir::Next => {
                table.insert_row(row + 1);
                self.set_text(key, table.to_markdown());
                (row + 1, 0, 0)
            }
            Dir::Prev | Dir::Left if col > 0 => (row, col - 1, end),
            Dir::Prev | Dir::Left if row > 0 => (row - 1, last_col, end),
            Dir::Up if row > 0 => (row - 1, col, end),
            Dir::Down | Dir::Enter if row < last_row => (row + 1, col, end),
            Dir::Up => {
                let above = self.index(key).filter(|&at| at > 0).map(|at| self.blocks.peek()[at - 1].key);
                if let Some(above) = above {
                    self.enter_block(above, true);
                }
                return;
            }
            Dir::Down => {
                let below = self.index(key).and_then(|at| self.blocks.peek().get(at + 1).map(|block| block.key));
                if let Some(below) = below {
                    self.enter_block(below, false);
                }
                return;
            }
            // Enter on the last row: on to a new block, as at the end of
            // any other.
            Dir::Enter => {
                let Some(at) = self.index(key) else {
                    return;
                };
                let new = Block { key: self.new_key(), text: String::new() };
                let new_key = new.key;
                let mut blocks = self.blocks;
                blocks.write().insert(at + 1, new);
                return self.focus(new_key, 0, 0);
            }
            Dir::Prev | Dir::Left | Dir::Right => return,
        };
        self.focus_cell(key, row, col, at, at);
    }

    /// Stops editing: empty blocks go, and one that's become several (a
    /// paste with blank lines in) is cut up.
    fn leave(self) {
        let mut active = self.active;
        if active.peek().is_none() {
            return;
        }
        active.set(None);
        let mut grid = self.grid;
        grid.set(false);
        self.close_menu();
        let mut fresh = Vec::new();
        for block in self.blocks.peek().iter() {
            let parts = blocks::split(&block.text);
            match parts.len() {
                0 => {}
                1 => fresh.push(Block { key: block.key, text: parts.into_iter().next().unwrap_or_default() }),
                _ => fresh.extend(parts.into_iter().map(|text| Block { key: self.new_key(), text })),
            }
        }
        if fresh.is_empty() {
            fresh.push(Block { key: self.new_key(), text: String::new() });
        }
        let mut blocks = self.blocks;
        blocks.set(fresh);
        self.emit();
        self.on_leave.call(());
    }

    fn close_menu(self) {
        let mut menu = self.menu;
        if menu.peek().is_some() {
            menu.set(None);
            self.send(ToJs::Menu { open: false });
        }
    }

    fn open_menu(self, menu: Menu) {
        let mut open = self.menu;
        open.set(Some(menu));
        self.send(ToJs::Menu { open: true });
    }

    /// The text `applied` leaves in block `key` and the blocks it adds,
    /// then the cursor where it says: in the block it returns.
    fn apply(self, key: u64, applied: Applied) -> Option<u64> {
        let at = self.index(key)?;
        let added: Vec<Block> = applied.after.into_iter().map(|text| Block { key: self.new_key(), text }).collect();
        let focus = if applied.focus == 0 { key } else { added[applied.focus - 1].key };
        let mut blocks = self.blocks;
        {
            let mut blocks = blocks.write();
            blocks[at].text = applied.text;
            for (i, block) in added.into_iter().enumerate() {
                blocks.insert(at + 1 + i, block);
            }
        }
        self.emit();
        if applied.grid {
            let mut raw = self.raw;
            raw.write().remove(&focus);
            self.focus_cell(focus, 0, 0, 0, 0);
        } else {
            self.focus(focus, applied.select.0, applied.select.1);
        }
        Some(focus)
    }

    /// The text a menu works on: its cell's, or its block's.
    fn menu_text(self, block: u64, cell: Option<(usize, usize)>) -> Option<String> {
        match cell {
            Some((row, col)) => self.table(block).map(|table| table.cell(row, col).to_owned()),
            None => self.text(block),
        }
    }

    /// Puts `text` in a cell or block (as `menu_text`), with `select`
    /// (bytes) selected.
    fn put(self, block: u64, cell: Option<(usize, usize)>, text: String, select: (usize, usize)) {
        match cell {
            Some((row, col)) => {
                self.set_cell(block, row, col, &text);
                self.focus_cell(block, row, col, select.0, select.1);
            }
            None => {
                self.set_text(block, text);
                self.focus(block, select.0, select.1);
            }
        }
    }

    /// The emoji list, searching after the `:` at byte `colon`.
    fn open_emoji(self, block: u64, cell: Option<(usize, usize)>, colon: usize, x: f64, y: f64) {
        self.open_menu(Menu { block, cell, kind: MenuKind::Emoji { colon, caret: colon + 1 }, x, y, selected: 0 });
    }

    /// `emoji` in place of the `:` and query at `colon..caret`.
    fn insert_emoji(self, block: u64, cell: Option<(usize, usize)>, colon: usize, caret: usize, emoji: &emojis::Emoji) {
        let Some(text) = self.menu_text(block, cell) else {
            return;
        };
        let (colon, caret) = (colon.min(text.len()), caret.clamp(colon, text.len()));
        let at = colon + emoji.as_str().len();
        self.close_menu();
        self.put(block, cell, format!("{}{}{}", &text[..colon], emoji.as_str(), &text[caret..]), (at, at));
    }

    /// Whether `/link` is offered.
    fn can_link(self) -> bool {
        self.links.is_some_and(|links| links.can_link())
    }

    /// Whether `command` is offered here: linking where there's a
    /// `LinkSource`, pictures where there's a `PictureTarget`.
    fn offers(self, command: &Command) -> bool {
        (self.can_link() || !command.action.links()) && (self.pictures.is_some() || command.action != Action::Image)
    }

    /// `/image`: asks for a file, for after block `block`.
    fn pick_picture(self, block: u64) {
        if self.pictures.is_none() {
            return;
        }
        let mut picture_for = self.picture_for;
        picture_for.set(Some(block));
        self.send(ToJs::PickPicture);
    }

    /// The file picked for `/image`: uploaded, then put in.
    fn add_picture(self, file: FileData) {
        let (Some(target), Some(block)) = (self.pictures, *self.picture_for.peek()) else {
            return;
        };
        let (mut uploading, mut picture_error, mut picks) = (self.uploading, self.picture_error, self.picks);
        let name = file.name();
        uploading.set(true);
        picture_error.set(None);
        spawn(async move {
            match target.upload(file).await {
                Ok(url) => self.put_picture(block, picture_markdown(&name, &url)),
                Err(why) => picture_error.set(Some(why)),
            }
            uploading.set(false);
            picks += 1;
        });
    }

    /// A picture's Markdown in a block of its own after block `block` (in
    /// it, if it's empty; at the end, if it's gone meanwhile), with the
    /// cursor in a fresh block after it.
    fn put_picture(self, block: u64, markdown: String) {
        let key = match self.index(block) {
            Some(_) => block,
            None => match self.blocks.peek().last() {
                Some(last) => last.key,
                None => return,
            },
        };
        let text = self.text(key).unwrap_or_default();
        let (text, after) = if text.trim().is_empty() {
            (markdown, vec![String::new()])
        } else {
            (text, vec![markdown, String::new()])
        };
        let focus = after.len();
        self.apply(key, Applied { text, after, focus, select: (0, 0), grid: false });
    }

    /// The link picker, searching after the `@` at byte `at`: to begin
    /// with, what changed last.
    fn open_links(self, block: u64, cell: Option<(usize, usize)>, at: usize, embed: bool, x: f64, y: f64) {
        let (mut targets, mut searched, mut answered) = (self.targets, self.searched, self.answered);
        targets.set(Vec::new());
        searched.set(None);
        answered.set(None);
        self.open_menu(Menu { block, cell, kind: MenuKind::Link { at, caret: at + 1, embed }, x, y, selected: 0 });
        self.search_links(String::new());
    }

    /// Looks for things to link to by `query`, once typing pauses; only the
    /// latest search's finds are kept.
    fn search_links(self, query: String) {
        let Some(links) = self.links else {
            return;
        };
        let (mut targets, mut searched, mut answered, mut menu) = (self.targets, self.searched, self.answered, self.menu);
        if searched.peek().as_deref() == Some(query.as_str()) {
            return;
        }
        searched.set(Some(query.clone()));
        spawn(async move {
            sleep(LINK_SEARCH_MS).await;
            if searched.peek().as_deref() != Some(query.as_str()) {
                return;
            }
            let found = links.find(query.clone()).await;
            if searched.peek().as_deref() == Some(query.as_str()) {
                targets.set(found);
                answered.set(Some(query));
                if let Some(menu) = menu.write().as_mut() {
                    menu.selected = 0;
                }
            }
        });
    }

    /// A link to the picker's `n`th find in place of the `@` and search at
    /// `at..caret`. An embed goes in a block of its own instead (where it
    /// shows in place), after what else the block has, with the cursor in
    /// a fresh one after it.
    fn insert_link(self, block: u64, cell: Option<(usize, usize)>, at: usize, caret: usize, embed: bool, n: usize) {
        let (Some(text), Some(target)) = (self.menu_text(block, cell), self.targets.peek().get(n).cloned()) else {
            return;
        };
        let (at, caret) = (at.min(text.len()), caret.clamp(at, text.len()));
        if let Some(links) = self.links {
            links.picked(&target);
        }
        self.close_menu();
        if embed && cell.is_none() {
            let rest = format!("{}{}", &text[..at], &text[caret..]);
            let embedded = target.item.embed_markdown();
            let (text, after) = if rest.trim().is_empty() {
                (embedded, vec![String::new()])
            } else {
                (rest.trim_end().to_owned(), vec![embedded, String::new()])
            };
            let focus = after.len();
            self.apply(block, Applied { text, after, focus, select: (0, 0), grid: false });
            return;
        }
        let link = target.item.markdown();
        let end = at + link.len();
        self.put(block, cell, format!("{}{link}{}", &text[..at], &text[caret..]), (end, end));
    }

    /// `/` typed at `at` (UTF-16) in a block or cell: the commands.
    fn slash(self, block: u64, cell: Option<(usize, usize)>, at: usize, x: f64, y: f64) {
        let Some(text) = self.menu_text(block, cell) else {
            return;
        };
        let slash = utf16_to_byte(&text, at);
        self.open_menu(Menu { block, cell, kind: MenuKind::Slash { slash, caret: slash + 1 }, x, y, selected: 0 });
    }

    /// `:` and two letters typed: the emoji list, if they find any.
    fn colon(self, block: u64, cell: Option<(usize, usize)>, at: usize, caret: usize, x: f64, y: f64) {
        let Some(text) = self.menu_text(block, cell) else {
            return;
        };
        let (colon, caret) = (utf16_to_byte(&text, at), utf16_to_byte(&text, caret));
        let query = text.get(colon + 1..caret).filter(|_| text[colon..].starts_with(':')).unwrap_or("");
        if !query.is_empty() && emoji::is_query(query) && !emoji::find(query).is_empty() {
            self.open_menu(Menu { block, cell, kind: MenuKind::Emoji { colon, caret }, x, y, selected: 0 });
        }
    }

    /// The cursor's moved (at `at`, UTF-16) while a menu's open: the `/`
    /// or `:` menu follows what's typed after it, and closes once that
    /// finds nothing (or the cursor's gone back before it). A whole
    /// shortcode closed with `:` becomes its emoji.
    fn caret(self, block: u64, cell: Option<(usize, usize)>, at: usize) {
        let Some(text) = self.menu_text(block, cell) else {
            return;
        };
        let mut menu = self.menu;
        let Some(kind) = menu.peek().as_ref().filter(|m| m.block == block && m.cell == cell).map(|m| m.kind.clone()) else {
            return;
        };
        let caret = utf16_to_byte(&text, at);
        match kind {
            MenuKind::Slash { slash, .. } => {
                // Gone back past the `/`, or typed on into nothing it finds.
                let query = text.get(slash + 1..caret).filter(|_| text[slash..].starts_with('/'));
                let links = self.can_link();
                let finds = |query: &str| match cell {
                    Some(_) => !blocks::find_in_cell(query, cell_rest_empty(&text, slash, caret), links).is_empty(),
                    None => blocks::find(query, links).into_iter().any(|command| self.offers(command)),
                };
                match query {
                    Some(query) if !query.contains('\n') && finds(query) => {
                        if let Some(menu) = menu.write().as_mut() {
                            menu.kind = MenuKind::Slash { slash, caret };
                            menu.selected = 0;
                        }
                    }
                    _ => self.close_menu(),
                }
            }
            MenuKind::Emoji { colon, .. } => {
                let query = text.get(colon + 1..caret).filter(|_| text[colon..].starts_with(':'));
                match query {
                    Some(query) if query.len() > 1 && query.ends_with(':') => match emoji::by_shortcode(&query[..query.len() - 1]) {
                        Some(found) => self.insert_emoji(block, cell, colon, caret, found),
                        None => self.close_menu(),
                    },
                    Some(query) if emoji::is_query(query) && !emoji::find(query).is_empty() => {
                        if let Some(menu) = menu.write().as_mut() {
                            menu.kind = MenuKind::Emoji { colon, caret };
                            menu.selected = 0;
                        }
                    }
                    _ => self.close_menu(),
                }
            }
            MenuKind::Link { at, embed, .. } => {
                // Gone back past the `@`, onto another line, or typed on
                // well past any title.
                let query = text.get(at + 1..caret).filter(|_| text[at..].starts_with('@'));
                match query {
                    Some(query) if !query.contains('\n') && query.chars().count() <= MAX_LINK_SEARCH => {
                        if let Some(menu) = menu.write().as_mut() {
                            menu.kind = MenuKind::Link { at, caret, embed };
                        }
                        self.search_links(query.trim().to_owned());
                    }
                    _ => self.close_menu(),
                }
            }
            _ => {}
        }
    }

    fn items(self) -> Vec<Item> {
        let menu = self.menu.read();
        let Some(menu) = menu.as_ref() else {
            return Vec::new();
        };
        match menu.kind {
            MenuKind::Slash { slash, caret } => {
                let text = self.menu_text(menu.block, menu.cell).unwrap_or_default();
                let query = text.get(slash + 1..caret).unwrap_or("");
                let found = match menu.cell {
                    Some(_) => blocks::find_in_cell(query, cell_rest_empty(&text, slash, caret), self.can_link()),
                    None => blocks::find(query, self.can_link()).into_iter().filter(|command| self.offers(command)).collect(),
                };
                found.into_iter().map(Item::Command).collect()
            }
            MenuKind::Emoji { colon, caret } => {
                let text = self.menu_text(menu.block, menu.cell).unwrap_or_default();
                let query = text.get(colon + 1..caret).unwrap_or("");
                emoji::find(query).into_iter().map(Item::Emoji).collect()
            }
            MenuKind::Link { .. } => (0..self.targets.read().len()).map(Item::Target).collect(),
            MenuKind::Insert => {
                COMMANDS.iter().filter(|command| self.offers(command)).map(Item::Command).collect()
            }
            MenuKind::Format { .. } => FORMATS.iter().copied().map(Item::Format).collect(),
            MenuKind::Table { .. } => TABLE_OPS.iter().copied().map(Item::Table).collect(),
            MenuKind::CellFormat { .. } => CELL_FORMATS.iter().copied().map(Item::Format).collect(),
        }
    }

    fn choose(self, item: Item) {
        let Some(menu) = self.menu.peek().clone() else {
            return;
        };
        let Some(text) = self.menu_text(menu.block, menu.cell) else {
            return;
        };
        self.close_menu();
        match (menu.kind, item) {
            (MenuKind::Slash { slash, caret }, Item::Command(command)) => {
                let applied = blocks::apply_slash(&text, slash, caret, command);
                let colon = applied.select.0.saturating_sub(1);
                let focus = match menu.cell {
                    // Only commands that stay in the cell are offered there.
                    Some(_) => {
                        self.put(menu.block, menu.cell, applied.text, applied.select);
                        Some(menu.block)
                    }
                    None => self.apply(menu.block, applied),
                };
                match (command.action, focus) {
                    (Action::Emoji, Some(focus)) => self.open_emoji(focus, menu.cell, colon, menu.x, menu.y),
                    (Action::ItemLink, Some(focus)) => self.open_links(focus, menu.cell, colon, false, menu.x, menu.y),
                    (Action::ItemEmbed, Some(focus)) => self.open_links(focus, menu.cell, colon, true, menu.x, menu.y),
                    (Action::Image, Some(focus)) => self.pick_picture(focus),
                    _ => {}
                }
            }
            (MenuKind::Insert, Item::Command(command)) => {
                let applied = blocks::apply_new(&text, command);
                let colon = applied.select.0.saturating_sub(1);
                let focus = self.apply(menu.block, applied);
                match (command.action, focus) {
                    (Action::Emoji, Some(focus)) => self.open_emoji(focus, None, colon, menu.x, menu.y),
                    (Action::ItemLink, Some(focus)) => self.open_links(focus, None, colon, false, menu.x, menu.y),
                    (Action::ItemEmbed, Some(focus)) => self.open_links(focus, None, colon, true, menu.x, menu.y),
                    (Action::Image, Some(focus)) => self.pick_picture(focus),
                    _ => {}
                }
            }
            (MenuKind::Emoji { colon, caret }, Item::Emoji(found)) => {
                self.insert_emoji(menu.block, menu.cell, colon, caret, found);
            }
            (MenuKind::Link { at, caret, embed }, Item::Target(n)) => self.insert_link(menu.block, menu.cell, at, caret, embed, n),
            (MenuKind::Format { start, end }, Item::Format(format)) => {
                let edit = format_edit(&text, start, end, format);
                let select = edit.select;
                self.set_text(menu.block, edit.apply(&text));
                self.focus(menu.block, select.0, select.1);
            }
            (MenuKind::Table { row, col }, Item::Table(op)) => self.table_op(menu.block, row, col, op),
            (MenuKind::CellFormat { row, col, start, end }, Item::Format(format)) => {
                self.format_cell(menu.block, row, col, start, end, format);
            }
            _ => {}
        }
    }

    /// What the browser said. A text box's text comes first: it can be
    /// ahead of what's here.
    fn handle(self, msg: FromJs) {
        if let Some((key, value)) = msg.typed()
            && self.text(key).is_some_and(|text| text != value)
        {
            self.set_text(key, value.to_owned());
        }
        if let Some((key, row, col, value)) = msg.cell_typed() {
            self.set_cell(key, row, col, value);
        }
        match msg {
            FromJs::Enter { key, at, .. } => {
                let Some(text) = self.text(key) else {
                    return;
                };
                match blocks::enter(&text, utf16_to_byte(&text, at)) {
                    Enter::Edit { text, caret } => {
                        self.set_text(key, text);
                        self.focus(key, caret, caret);
                    }
                    Enter::Split { before, after } => {
                        let Some(at) = self.index(key) else {
                            return;
                        };
                        let new = Block { key: self.new_key(), text: after };
                        let new_key = new.key;
                        let mut blocks = self.blocks;
                        {
                            let mut blocks = blocks.write();
                            blocks[at].text = before;
                            blocks.insert(at + 1, new);
                        }
                        self.emit();
                        self.focus(new_key, 0, 0);
                    }
                }
            }
            FromJs::Merge { key, .. } => {
                let Some(at) = self.index(key).filter(|&at| at > 0) else {
                    return;
                };
                let (above, here) = {
                    let blocks = self.blocks.peek();
                    (blocks[at - 1].clone(), blocks[at].text.clone())
                };
                let (merged, caret) = blocks::merge(&above.text, &here);
                let mut blocks = self.blocks;
                {
                    let mut blocks = blocks.write();
                    blocks[at - 1].text = merged;
                    blocks.remove(at);
                }
                self.emit();
                self.focus(above.key, caret, caret);
            }
            FromJs::Up { key, .. } => {
                let above = self.index(key).filter(|&at| at > 0).map(|at| self.blocks.peek()[at - 1].key);
                if let Some(above) = above {
                    self.enter_block(above, true);
                }
            }
            FromJs::Down { key, .. } => {
                let below = self.index(key).and_then(|at| self.blocks.peek().get(at + 1).map(|block| block.key));
                if let Some(below) = below {
                    self.enter_block(below, false);
                }
            }
            FromJs::Escape {} => {
                if self.menu.peek().is_some() {
                    self.close_menu();
                } else {
                    self.leave();
                }
            }
            FromJs::Format { key, letter, start, end, .. } => {
                let (Some(format), Some(text)) = (Format::from_shortcut(&letter), self.text(key)) else {
                    return;
                };
                let edit = format_edit(&text, utf16_to_byte(&text, start), utf16_to_byte(&text, end), format);
                let select = edit.select;
                self.set_text(key, edit.apply(&text));
                self.focus(key, select.0, select.1);
            }
            FromJs::Slash { key, at, x, y, .. } => self.slash(key, None, at, x, y),
            FromJs::Caret { key, at, .. } => self.caret(key, None, at),
            FromJs::Colon { key, at, caret, x, y, .. } => self.colon(key, None, at, caret, x, y),
            FromJs::CellSlash { key, row, col, at, x, y, .. } => self.slash(key, Some((row, col)), at, x, y),
            FromJs::CellCaret { key, row, col, at, .. } => self.caret(key, Some((row, col)), at),
            FromJs::CellColon { key, row, col, at, caret, x, y, .. } => self.colon(key, Some((row, col)), at, caret, x, y),
            FromJs::Context { key, start, end, x, y, .. } => {
                let Some(text) = self.text(key) else {
                    return;
                };
                let kind = MenuKind::Format { start: utf16_to_byte(&text, start), end: utf16_to_byte(&text, end) };
                self.open_menu(Menu { block: key, cell: None, kind, x, y, selected: 0 });
            }
            FromJs::MenuKey { key } => {
                let items = self.items();
                let mut menu = self.menu;
                let Some(selected) = menu.peek().as_ref().map(|menu| menu.selected) else {
                    return;
                };
                let count = items.len().max(1);
                match key.as_str() {
                    "ArrowDown" | "ArrowUp" => {
                        let next = if key == "ArrowDown" { (selected + 1) % count } else { (selected + count - 1) % count };
                        if let Some(menu) = menu.write().as_mut() {
                            menu.selected = next;
                        }
                        self.send(ToJs::Menu { open: true });
                    }
                    "Enter" | "Tab" => match items.get(selected) {
                        Some(&item) => self.choose(item),
                        None => self.close_menu(),
                    },
                    _ => self.close_menu(),
                }
            }
            FromJs::Click { key, cell: Some([row, col]), .. } if self.table(key).is_some() => {
                self.focus_cell(key, row, col, usize::MAX, usize::MAX);
            }
            FromJs::Click { key, before, rendered, .. } => {
                let Some(text) = self.text(key) else {
                    return;
                };
                let caret = blocks::caret_for_click(&text, &before, &rendered);
                self.focus(key, caret, caret);
            }
            FromJs::ContextRendered { key, before, selected, rendered, x, y } => {
                let Some(text) = self.text(key) else {
                    return;
                };
                let (start, end) = blocks::selection_for(&text, &before, &selected, &rendered);
                self.focus(key, start, end);
                self.open_menu(Menu { block: key, cell: None, kind: MenuKind::Format { start, end }, x, y, selected: 0 });
            }
            FromJs::CellKey { key, row, col, dir, .. } => self.cell_move(key, row, col, dir),
            FromJs::CellFormat { key, row, col, letter, start, end, .. } => {
                let (Some(format), Some(table)) = (Format::from_shortcut(&letter), self.table(key)) else {
                    return;
                };
                let text = table.cell(row, col);
                self.format_cell(key, row, col, utf16_to_byte(text, start), utf16_to_byte(text, end), format);
            }
            FromJs::CellContext { key, row, col, start, end, x, y, .. } => {
                let Some(table) = self.table(key) else {
                    return;
                };
                let text = table.cell(row, col);
                let (start, end) = (utf16_to_byte(text, start), utf16_to_byte(text, end));
                let kind = if start < end { MenuKind::CellFormat { row, col, start, end } } else { MenuKind::Table { row, col } };
                self.open_menu(Menu { block: key, cell: None, kind, x, y, selected: 0 });
            }
            FromJs::CellMenu { key, row, col, x, y } => {
                let Some(table) = self.table(key) else {
                    return;
                };
                let (row, col) = (row.min(table.rows.len() - 1), col.min(table.cols() - 1));
                self.focus_cell(key, row, col, usize::MAX, usize::MAX);
                self.open_menu(Menu { block: key, cell: None, kind: MenuKind::Table { row, col }, x, y, selected: 0 });
            }
            FromJs::Toggle { key, row, col } => self.toggle_cell(key, row, col),
            FromJs::CellClear { key, row, col } => {
                self.set_cell(key, row, col, "");
                self.focus_cell(key, row, col, 0, 0);
            }
            FromJs::RowMove { key, from, to } => self.move_row(key, from, to),
            FromJs::Left => self.leave(),
            FromJs::Dismiss => self.close_menu(),
        }
    }

    /// Edits the last block, or a new one after it if it has something in
    /// it: a click below the text.
    fn edit_end(self) {
        let last = self.blocks.peek().last().cloned();
        match last {
            Some(block) if block.text.trim().is_empty() => self.focus(block.key, 0, 0),
            _ => {
                let key = self.new_key();
                let mut blocks = self.blocks;
                blocks.write().push(Block { key, text: String::new() });
                self.focus(key, 0, 0);
            }
        }
    }
}

/// A cell's text, but for the `/` and query at `slash..caret`, is empty:
/// it can be made a checkbox.
fn cell_rest_empty(text: &str, slash: usize, caret: usize) -> bool {
    text.get(..slash).is_some_and(|before| before.trim().is_empty()) && text.get(caret..).is_none_or(|after| after.trim().is_empty())
}

fn to_blocks(source: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> =
        blocks::split(source).into_iter().enumerate().map(|(i, text)| Block { key: i as u64 + 1, text }).collect();
    if blocks.is_empty() {
        blocks.push(Block { key: 1, text: String::new() });
    }
    blocks
}

/// Lines that only define links' addresses (`[name]: https://…`): shown as
/// they are, and added to every block's rendering so links elsewhere that
/// use them still work.
fn is_definitions(text: &str) -> bool {
    !text.trim().is_empty()
        && text.lines().all(|line| {
            let line = line.trim_start();
            line.starts_with('[') && line.find("]:").is_some_and(|end| end > 1 && !line[end + 2..].trim().is_empty())
        })
}

#[component]
fn Editing(
    id: String,
    source: String,
    on_change: EventHandler<String>,
    on_leave: EventHandler<()>,
    wiki_links: Option<Vec<(String, String)>>,
    start: Option<Signal<u64>>,
    on_shown: Option<EventHandler<String>>,
) -> Element {
    let initial = to_blocks(&source);
    let next_key = initial.iter().map(|block| block.key).max().unwrap_or(0) + 1;
    let ed = Ed {
        blocks: use_signal(|| initial),
        next: use_signal(|| next_key),
        active: use_signal(|| None),
        grid: use_signal(|| false),
        raw: use_signal(HashSet::new),
        menu: use_signal(|| None),
        emitted: use_signal(|| source.clone()),
        js: use_signal(|| None),
        on_change,
        on_leave,
        links: try_use_context::<LinkSource>(),
        targets: use_signal(Vec::new),
        searched: use_signal(|| None),
        answered: use_signal(|| None),
        pictures: try_use_context::<PictureTarget>(),
        picture_for: use_signal(|| None),
        uploading: use_signal(|| false),
        picture_error: use_signal(|| None),
        picks: use_signal(|| 0),
    };

    // The browser's half, once the editor's on the page.
    let root_id = id.clone();
    use_effect(move || {
        let eval = document::eval(ENGINE);
        let _ = eval.send(Init { id: &root_id });
        let mut js = ed.js;
        js.set(Some(eval));
        spawn(async move {
            let mut eval = eval;
            while let Ok(msg) = eval.recv::<FromJs>().await {
                ed.handle(msg);
            }
        });
    });

    // Changed from outside (someone else's changes merged in, an old
    // version restored): show it, unless it's being typed in. With
    // `on_shown`, leaving a block runs this again, so a change that came
    // meanwhile lands then (`leave` has already passed on what was typed,
    // and the page has merged it into `source`).
    use_effect(use_reactive!(|source| {
        let (mut blocks, mut emitted, mut next) = (ed.blocks, ed.emitted, ed.next);
        let typing = if on_shown.is_some() { ed.active.read().is_some() } else { ed.active.peek().is_some() };
        if source != *emitted.peek() && !typing {
            let fresh = to_blocks(&source);
            let base = *next.peek();
            next.set(base + fresh.len() as u64 + 1);
            blocks.set(fresh.into_iter().map(|block| Block { key: base + block.key, text: block.text }).collect());
            emitted.set(source.clone());
            if let Some(on_shown) = on_shown {
                on_shown.call(source);
            }
        }
    }));

    // The title's Enter: to the top.
    use_effect(move || {
        let Some(start) = start else {
            return;
        };
        if start() > 0 {
            let first = ed.blocks.peek().first().map(|block| block.key);
            if let Some(key) = first {
                ed.enter_block(key, false);
            }
        }
    });

    let active = *ed.active.read();
    let grid = *ed.grid.read();
    // Each block, with its table for the one being edited as a grid.
    let blocks: Vec<(Block, Option<Table>)> = ed
        .blocks
        .read()
        .iter()
        .map(|block| {
            let table = (grid && active == Some(block.key)).then(|| Table::parse(&block.text)).flatten();
            (block.clone(), table)
        })
        .collect();
    let menu = ed.menu.read().clone();
    let only = blocks.len() == 1;
    let defs = blocks.iter().filter(|(block, _)| is_definitions(&block.text)).map(|(block, _)| block.text.as_str()).collect::<Vec<_>>().join("\n");

    rsx! {
        div { id: "{id}", class: "le",
            for (block, table) in blocks {
                div {
                    key: "{block.key}",
                    class: if active == Some(block.key) { "le-block le-block-on" } else { "le-block" },
                    "data-key": "{block.key}",
                    button {
                        class: "le-plus",
                        r#type: "button",
                        tabindex: "-1",
                        title: "Add a block below",
                        "aria-label": "Add a block below",
                        // Keeps the text box being typed in focused.
                        onmousedown: |event| event.prevent_default(),
                        onclick: {
                            let key = block.key;
                            move |_| ed.open_menu(Menu { block: key, cell: None, kind: MenuKind::Insert, x: 0.0, y: 30.0, selected: 0 })
                        },
                        PlusIcon {}
                    }
                    if let Some(table) = table {
                        TableGrid { ed, id: id.clone(), block: block.key, table }
                    } else if active == Some(block.key) {
                        textarea {
                            id: "{id}-b{block.key}",
                            class: "le-input le-input-{Kind::of(&block.text).name()}",
                            "data-kind": Kind::of(&block.text).name(),
                            rows: "1",
                            value: "{block.text}",
                            placeholder: if block.text.is_empty() { PLACEHOLDER } else { "" },
                            spellcheck: true,
                            "aria-label": "Markdown",
                            oninput: {
                                let key = block.key;
                                move |event: FormEvent| ed.set_text(key, event.value())
                            },
                        }
                    } else if block.text.trim().is_empty() {
                        div { class: if only { "le-rendered le-placeholder" } else { "le-rendered le-blank" },
                            if only { "{PLACEHOLDER}" } else { "\u{a0}" }
                        }
                    } else if is_definitions(&block.text) {
                        div { class: "le-rendered le-defs", "{block.text}" }
                    } else {
                        Rendered { text: block.text.clone(), defs: defs.clone(), links: wiki_links.clone() }
                    }
                    if let Some(menu) = menu.as_ref().filter(|menu| menu.block == block.key) {
                        MenuView { ed, menu: menu.clone() }
                    }
                }
            }
            if ed.pictures.is_some() {
                // `/image`'s file box, opened by the browser's half.
                input {
                    key: "{ed.picks}",
                    class: "le-picture",
                    r#type: "file",
                    accept: "image/png,image/jpeg,image/webp,image/gif",
                    hidden: true,
                    tabindex: "-1",
                    onchange: move |event: FormEvent| {
                        if let Some(file) = event.files().into_iter().next() {
                            ed.add_picture(file);
                        }
                    },
                }
            }
            if *ed.uploading.read() {
                div { class: "le-status", role: "status", "Uploading picture…" }
            }
            if let Some(err) = ed.picture_error.read().clone() {
                div { class: "form-error le-status", role: "alert", "{err}" }
            }
            div { class: "le-tail", onclick: move |_| ed.edit_end() }
        }
    }
}

/// A block shown as it reads. Its own component, so typing in one block
/// doesn't render all the others again.
#[component]
fn Rendered(text: String, defs: String, links: Option<Vec<(String, String)>>) -> Element {
    let items = use_item_links();
    let source = if defs.is_empty() { text } else { format!("{text}\n\n{defs}") };
    let html = to_editor_html(&source, links.as_deref(), items.as_ref());
    rsx! {
        MarkdownHtml { html, class: "markdown le-rendered" }
    }
}

#[component]
fn ChevronIcon() -> Element {
    rsx! {
        svg { view_box: "0 0 20 20", width: "14", height: "14", fill: "none", stroke: "currentColor", stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round",
            path { d: "M6 8l4 4 4-4" }
        }
    }
}

/// Six dots, for a row's drag handle.
#[component]
fn HandleIcon() -> Element {
    rsx! {
        svg { view_box: "0 0 20 20", width: "14", height: "14", fill: "currentColor",
            for (x, y) in [(7, 5), (13, 5), (7, 10), (13, 10), (7, 15), (13, 15)] {
                circle { key: "{x}-{y}", cx: "{x}", cy: "{y}", r: "1.4" }
            }
        }
    }
}

#[component]
fn PlusIcon() -> Element {
    rsx! {
        svg { view_box: "0 0 20 20", width: "16", height: "16", fill: "none", stroke: "currentColor", stroke_width: "1.6", stroke_linecap: "round",
            path { d: "M10 4.5v11" }
            path { d: "M4.5 10h11" }
        }
    }
}

/// A table being written, as a grid: a box to type in per cell (the
/// header row's are `th`, each with a ▾ for the column's menu), a handle
/// on each row's left to drag it by (`editor.js`), a + down its right for
/// a column and one along its foot for a row. What's typed goes back as
/// the table's Markdown.
#[component]
fn TableGrid(ed: Ed, id: String, block: u64, table: Table) -> Element {
    let (rows, cols) = (table.rows.len(), table.cols());
    rsx! {
        div { class: "le-grid",
            div { class: "le-grid-scroll",
                table { class: "le-table",
                    thead {
                        tr { "data-row": "0",
                            th { class: "le-row-gap", "aria-hidden": "true" }
                            for (col, text) in table.rows[0].iter().enumerate() {
                                th { key: "{col}",
                                    GridCell { ed, id: id.clone(), block, row: 0, col, text: text.clone(), align: table.align[col] }
                                    button {
                                        class: "le-col-menu",
                                        r#type: "button",
                                        tabindex: "-1",
                                        "data-col": "{col}",
                                        title: "Sort, add or delete",
                                        "aria-label": "Column {col + 1} options",
                                        // Keeps the cell being typed in focused;
                                        // the click is editor.js's.
                                        onmousedown: |event| event.prevent_default(),
                                        ChevronIcon {}
                                    }
                                }
                            }
                        }
                    }
                    if rows > 1 {
                        tbody {
                            for (row, cells) in table.rows.iter().enumerate().skip(1) {
                                tr { key: "{row}", "data-row": "{row}",
                                    td { class: "le-row-gap",
                                        span { class: "le-row-handle", title: "Drag to move this row", "aria-hidden": "true",
                                            HandleIcon {}
                                        }
                                    }
                                    for (col, text) in cells.iter().enumerate() {
                                        td { key: "{col}",
                                            GridCell { ed, id: id.clone(), block, row, col, text: text.clone(), align: table.align[col] }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            button {
                class: "le-grid-add le-grid-add-col",
                r#type: "button",
                tabindex: "-1",
                title: "Add a column",
                "aria-label": "Add a column",
                // Keeps the cell being typed in focused.
                onmousedown: |event| event.prevent_default(),
                onclick: move |_| ed.table_op(block, 0, cols - 1, TableOp::ColumnRight),
                PlusIcon {}
            }
            button {
                class: "le-grid-add le-grid-add-row",
                r#type: "button",
                tabindex: "-1",
                title: "Add a row",
                "aria-label": "Add a row",
                onmousedown: |event| event.prevent_default(),
                onclick: move |_| ed.table_op(block, rows - 1, 0, TableOp::RowBelow),
                PlusIcon {}
            }
        }
    }
}

/// One cell's box. Its id (`<editor>-b<block>-r<row>-c<col>`) is how
/// `editor.js` finds it to focus. A checkbox cell is a checkbox, with its
/// text in `data-text` for `editor.js`.
#[component]
fn GridCell(ed: Ed, id: String, block: u64, row: usize, col: usize, text: String, align: Align) -> Element {
    let label = if row == 0 { format!("Column {} heading", col + 1) } else { format!("Row {row}, column {}", col + 1) };
    let style = align.css().map(|align| format!("text-align: {align};")).unwrap_or_default();
    if let Some(check) = Check::of(&text).filter(|_| row > 0) {
        return rsx! {
            span { class: "le-check-cell", style: "{style}",
                input {
                    id: "{id}-b{block}-r{row}-c{col}",
                    class: "le-check",
                    r#type: "checkbox",
                    "data-row": "{row}",
                    "data-col": "{col}",
                    "data-text": "{text}",
                    checked: check == Check::Checked,
                    "aria-label": "{label}",
                    onchange: move |_| ed.toggle_cell(block, row, col),
                }
            }
        };
    }
    rsx! {
        textarea {
            id: "{id}-b{block}-r{row}-c{col}",
            class: "le-cell",
            "data-row": "{row}",
            "data-col": "{col}",
            rows: "1",
            value: "{text}",
            style: "{style}",
            spellcheck: true,
            "aria-label": "{label}",
            oninput: move |event: FormEvent| ed.set_cell(block, row, col, &event.value()),
        }
    }
}

impl PartialEq for Ed {
    fn eq(&self, other: &Self) -> bool {
        self.blocks == other.blocks
    }
}

#[component]
fn MenuView(ed: Ed, menu: Menu) -> Element {
    let items = ed.items();
    let title = match menu.kind {
        MenuKind::Format { .. } | MenuKind::CellFormat { .. } => "Format",
        MenuKind::Table { .. } => "Table",
        MenuKind::Insert => "Add a block",
        MenuKind::Slash { .. } => "Commands",
        MenuKind::Emoji { .. } => "Emoji",
        MenuKind::Link { embed: false, .. } => "Link to",
        MenuKind::Link { embed: true, .. } => "Embed",
    };
    let targets = ed.targets.read().clone();
    // Said only once the latest search has answered, not while it looks.
    let answered = ed.answered.read().is_some() && *ed.answered.read() == *ed.searched.read();
    let empty = match (&menu.kind, answered && items.is_empty()) {
        (MenuKind::Link { embed: false, .. }, true) if targets.is_empty() => Some("Nothing by that name you can link to here"),
        (MenuKind::Link { embed: true, .. }, true) if targets.is_empty() => Some("Nothing by that name you can embed here"),
        _ => None,
    };
    let style = format!("left: min({}px, calc(100% - 260px)); top: {}px;", menu.x.max(0.0), menu.y.max(0.0));
    rsx! {
        div {
            class: "le-menu",
            role: "listbox",
            "aria-label": "{title}",
            style: "{style}",
            // Keeps the text box focused while choosing.
            onmousedown: |event| event.prevent_default(),
            p { class: "le-menu-title", "{title}" }
            if let Some(empty) = empty {
                p { class: "le-menu-empty", "{empty}" }
            }
            for (i, item) in items.into_iter().enumerate() {
                button {
                    key: "{i}",
                    class: if i == menu.selected { "le-menu-item le-menu-item-on" } else { "le-menu-item" },
                    r#type: "button",
                    role: "option",
                    "aria-selected": i == menu.selected,
                    tabindex: "-1",
                    onclick: move |_| ed.choose(item),
                    match item {
                        Item::Command(command) => rsx! {
                            span { class: "le-menu-label", "{command.label}" }
                            span { class: "le-menu-hint", "{command.hint}" }
                        },
                        Item::Format(format) => rsx! {
                            span { class: "le-menu-label", "{format.label()}" }
                            if let Some(shortcut) = format.shortcut() {
                                span { class: "le-menu-hint", "{shortcut}" }
                            }
                        },
                        Item::Table(op) => rsx! {
                            span { class: "le-menu-label", "{op.label()}" }
                        },
                        Item::Emoji(found) => rsx! {
                            span { class: "le-menu-label le-emoji-label",
                                span { class: "le-emoji", "aria-hidden": "true", "{found.as_str()}" }
                                span { class: "le-emoji-name", "{found.name()}" }
                            }
                            if let Some(code) = found.shortcode() {
                                span { class: "le-menu-hint", ":{code}:" }
                            }
                        },
                        Item::Target(n) => match targets.get(n) {
                            Some(target) => rsx! {
                                span { class: "le-menu-label", "{target.shown_title()}" }
                                match &target.board_name {
                                    // Public, on another board of yours.
                                    Some(board) => rsx! { span { class: "le-menu-hint", "{target.item.kind.label()} · {board}" } },
                                    None => rsx! { span { class: "le-menu-hint", "{target.item.kind.label()}" } },
                                }
                            },
                            None => rsx! {},
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_definitions_are_spotted() {
        assert!(is_definitions("[docs]: https://example.com\n[home]: /"));
        assert!(!is_definitions("[docs] are good"));
        assert!(!is_definitions("[]: x"));
        assert!(!is_definitions(""));
    }

    #[test]
    fn a_cell_with_only_the_command_is_empty() {
        assert!(cell_rest_empty("/che", 0, 4));
        assert!(cell_rest_empty("  /c ", 2, 4));
        assert!(!cell_rest_empty("Dune /che", 5, 9));
        assert!(!cell_rest_empty("/che more", 0, 4));
    }

    #[test]
    fn an_empty_text_is_one_empty_block() {
        assert_eq!(to_blocks(""), [Block { key: 1, text: String::new() }]);
        assert_eq!(to_blocks("a\n\nb").iter().map(|b| b.key).collect::<Vec<_>>(), [1, 2]);
    }
}
