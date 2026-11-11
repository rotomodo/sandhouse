//! The Markdown editor, for board pages, work item descriptions and flash
//! cards: CodeMirror, Obsidian style (`code`). The text stays Markdown,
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
//! What's typed goes to `on_change` as the whole text, a moment after
//! typing pauses; the page decides when to save. `on_leave` says focus
//! left the editor, to save straight away.

pub mod code;
pub mod commands;
pub mod format;
pub mod table;
pub mod templates;

use dioxus::prelude::*;

use crate::components::markdown::{Markdown, WikiMarkdown};

/// What an empty page says while it's being written.
pub const PLACEHOLDER: &str = "Write in markdown. Type '/' for commands.";

/// The editor, or for someone who can't edit (`editable` false) just the
/// text, rendered, with `empty` if there's none.
#[component]
pub fn LiveEditor(
    /// The root element's id.
    id: String,
    source: String,
    editable: bool,
    on_change: EventHandler<String>,
    #[props(default)] on_leave: EventHandler<()>,
    /// A wiki's `[[links]]` (see `WikiMarkdown`); `None` outside wikis.
    #[props(default)]
    wiki_links: Option<Vec<(String, String)>>,
    #[props(default)] empty: String,
    /// Bumped to put the cursor at the top (Enter in a page's title).
    #[props(default)]
    start: Option<Signal<u64>>,
    /// The cursor at the top as soon as it opens (a flash card's popup).
    #[props(default)]
    autofocus: bool,
    /// Told the text when a change to `source` from outside has been taken
    /// in and shown. One that comes while there's typing the editor hasn't
    /// sent yet waits for it, and lands after.
    #[props(default)]
    on_shown: Option<EventHandler<String>>,
) -> Element {
    if !editable {
        return match wiki_links {
            Some(links) => rsx! { WikiMarkdown { source, links, empty } },
            None => rsx! { Markdown { source, empty } },
        };
    }
    rsx! { code::CodeEditor { id, source, on_change, on_leave, wiki_links, start, autofocus, on_shown } }
}
