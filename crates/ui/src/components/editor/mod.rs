//! The Markdown editor, for board pages, wiki pages, work item
//! descriptions and flash cards, and the reader of them all too (read only,
//! so the text never looks two ways): CodeMirror, Obsidian style (`code`). The text stays Markdown,
//! shown styled as it's typed, with its marks (`## `, `**`, a link's
//! address) hidden but where the cursor is.
//!
//! - Equations, pictures and links to things on the board show as a page
//!   being read shows them, and a task's `[ ]` is a box to tick.
//! - **`/`** at the start of a line or after a space opens the commands:
//!   headings, lists, equations, tables, pictures, emoji… (`commands`),
//!   found by typing on; in a table's cell, what fits in one.
//! - **Emoji** (`emoji`): `/emoji`, or `:` and two letters of a name or
//!   shortcode (`:ta`); a whole shortcode closed with `:` (`:tada:`)
//!   becomes its emoji straight away.
//! - **Right-click** on selected text gives formatting (bold, a link, an
//!   equation…); Ctrl/Cmd+B, I, K and E do the same (`format`).
//! - **Tables** show as a grid (`table`): Tab and Enter move on like a
//!   sheet, Shift+Enter breaks the line in a cell (`<br>`), a heading's
//!   edge drags its column's width (kept in the `---` row's dashes), the +
//!   on the right adds a column and the one below a row, a row's handle
//!   drags it, and each heading's ▾ (or right-click on a cell)
//!   has the rest: sorting, rows and columns added, moved or deleted, a
//!   checkbox column, or "Edit as Markdown". Typing on the empty line
//!   under one puts a blank line in first: in Markdown, a line right under
//!   a table is one more row of it.
//! - **Links** (`[text](url)`, `[[Page]]` in a wiki, links to things on
//!   the board, and in a table's cells too) follow on a click while they
//!   show as links (`js/src/markdown/links.js`); a click on
//!   one the cursor's in edits it. On a touch screen a tap puts the cursor
//!   in and a card under it has Open, as in Google Docs.
//! - **Code blocks**: Enter after an opening fence (```` ```python ````)
//!   puts the closing one in below; Down at the end of the text from a
//!   code block's last line steps out of it onto a new line.
//! - **`/template`** (where there's a `templates::TemplateSource`: board
//!   pages) puts a template page's text in, its placeholders filled in.
//!
//! What's typed crosses from the editor as changes, a moment after typing
//! pauses, never as the whole text. Text edited together (`shared`: pages,
//! work items' descriptions) takes them straight into its document, and
//! gives the editor others' changes the same way (`shared_text`,
//! `text_sync`). Otherwise `on_change` hears the whole text as it now
//! reads, and the page decides when to save. `on_leave` says focus left
//! the editor, to save straight away.

pub mod code;
pub mod commands;
pub mod format;
pub(crate) mod shared_text;
pub use markdown::table;
pub mod templates;
pub(crate) mod text_sync;

use dioxus::prelude::*;

use self::shared_text::SharedText;

/// What an empty page says while it's being written.
pub const PLACEHOLDER: &str = "Write in markdown. Type '/' for commands.";

/// The editor; read only (`editable` false), the same editor, so the
/// text looks the same whether or not it can be edited, and never changes
/// look as editing becomes possible. Every page, wiki page, work item and
/// version of one is shown through it.
#[component]
pub fn LiveEditor(
    /// The root element's id.
    id: String,
    source: String,
    editable: bool,
    /// Edited together: typing goes into its document, and others' edits
    /// come from it. `source` is then only what shows while it loads.
    #[props(default)]
    shared: Option<SharedText>,
    /// Not shared: the whole text, a moment after typing pauses.
    #[props(default)]
    on_change: EventHandler<String>,
    #[props(default)] on_leave: EventHandler<()>,
    /// A wiki's `[[links]]` (`models::wiki::link_table`); `None` outside wikis.
    #[props(default)]
    wiki_links: Option<Vec<(String, String)>>,
    /// What it says empty; blank, the placeholder.
    #[props(default)]
    empty: String,
    /// The headings' anchors (`models::wiki::headings`), for a reader's
    /// "On this page" to go to.
    #[props(default)]
    anchors: Option<Vec<String>>,
    /// Bumped to put the cursor at the top (Enter in a page's title).
    #[props(default)]
    start: Option<Signal<u64>>,
    /// The cursor at the top as soon as it opens (a flash card's popup).
    #[props(default)]
    autofocus: bool,
) -> Element {
    rsx! {
        code::CodeEditor {
            id,
            source,
            editable,
            empty,
            anchors,
            on_change,
            on_leave,
            wiki_links,
            start,
            autofocus,
            shared,
        }
    }
}
