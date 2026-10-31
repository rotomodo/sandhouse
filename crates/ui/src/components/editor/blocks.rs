//! The editor's document model: Markdown cut into blocks (a paragraph, a
//! heading, a list, a table, an equation…), each edited on its own as
//! plain Markdown (or a table as a grid of cells, `super::table`) and
//! shown rendered otherwise. The text saved is the
//! blocks with a blank line between, so a page reads the same in any other
//! Markdown viewer.
//!
//! Everything here is plain text in, plain text out, so it's tested here;
//! `super` (the component) only wires it to the page.

use pulldown_cmark::{Event, Parser};

use super::{
    format::{LineKind, line_span, list_prefix, numbered_prefix, task_prefix},
    table::NEW,
};
use models::wiki::MARKDOWN;

/// `source` cut into its top-level blocks, each trimmed of the blank lines
/// round it. Text the parser doesn't make a block of (a link's reference
/// definition, say) is kept as a block of its own, so nothing's lost.
pub fn split(source: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut covered = 0usize;
    let keep = |blocks: &mut Vec<String>, text: &str| {
        let text = text.trim_matches('\n').trim_end();
        if !text.trim().is_empty() {
            blocks.push(text.to_owned());
        }
    };
    for (event, range) in Parser::new_ext(source, MARKDOWN).into_offset_iter() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    keep(&mut blocks, &source[covered..range.start]);
                    start = range.start;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    keep(&mut blocks, &source[start..range.end]);
                    covered = range.end;
                }
            }
            // A thematic break (`---`) is a block with no inside.
            _ if depth == 0 => {
                keep(&mut blocks, &source[covered..range.start]);
                keep(&mut blocks, &source[range.start..range.end]);
                covered = range.end;
            }
            _ => {}
        }
    }
    keep(&mut blocks, &source[covered..]);
    blocks
}

/// The blocks as one Markdown text, a blank line between; empty ones (a
/// line just added and not yet written in) left out.
pub fn join<'a>(blocks: impl IntoIterator<Item = &'a str>) -> String {
    blocks.into_iter().map(str::trim_end).filter(|block| !block.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What sort of block some text is, by how it starts: what Enter does in
/// it, and how its text box looks while it's being written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Paragraph,
    Heading(u8),
    List,
    Quote,
    Code,
    Math,
    Table,
}

impl Kind {
    pub fn of(text: &str) -> Kind {
        let first = text.lines().next().unwrap_or("").trim_start();
        let hashes = first.len() - first.trim_start_matches('#').len();
        if (1..=6).contains(&hashes) && first[hashes..].starts_with(' ') {
            Kind::Heading(hashes as u8)
        } else if first.starts_with("```") || first.starts_with("~~~") {
            Kind::Code
        } else if first.starts_with("$$") {
            Kind::Math
        } else if first.starts_with('|') {
            Kind::Table
        } else if first.starts_with('>') {
            Kind::Quote
        } else if list_prefix(first).is_some() {
            Kind::List
        } else {
            Kind::Paragraph
        }
    }

    /// For the text box's class (`le-input-…`) and the browser's half,
    /// which needs to know before asking whether Enter is a plain line
    /// break (see `editor.js`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Paragraph => "paragraph",
            Kind::Heading(1) => "h1",
            Kind::Heading(2) => "h2",
            Kind::Heading(_) => "h3",
            Kind::List => "list",
            Kind::Quote => "quote",
            Kind::Code => "code",
            Kind::Math => "math",
            Kind::Table => "table",
        }
    }
}

/// What Enter does, with the cursor at `at` (a byte offset).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Enter {
    /// The block's text becomes `text`, the cursor at `caret`: a list
    /// carrying on, or one ending.
    Edit { text: String, caret: usize },
    /// The block ends at the cursor: `before` stays, and `after` starts a
    /// new block below, with the cursor at its start.
    Split { before: String, after: String },
}

pub fn enter(text: &str, at: usize) -> Enter {
    let at = at.min(text.len());
    let (from, to) = line_span(text, at, at);
    let line = &text[from..to];
    let indent = line.len() - line.trim_start().len();
    let body = &line[indent..];
    let split = || Enter::Split { before: text[..at].trim_end_matches(' ').to_owned(), after: text[at..].to_owned() };
    // Leaving a list or quote: an empty item (just its marker) ends it.
    let leave = |rest: String| {
        if rest.trim().is_empty() {
            Enter::Edit { text: String::new(), caret: 0 }
        } else {
            Enter::Split { before: rest.trim_end().to_owned(), after: String::new() }
        }
    };
    match Kind::of(text) {
        Kind::List => match list_prefix(body) {
            Some(len) if body[len..].trim().is_empty() && at >= from + indent + len => {
                leave(format!("{}{}", &text[..from], &text[to..]))
            }
            Some(len) => {
                let marker = next_marker(&body[..len], body);
                let insert = format!("\n{}{marker}", &line[..indent]);
                let text = format!("{}{insert}{}", &text[..at], &text[at..]);
                Enter::Edit { caret: at + insert.len(), text }
            }
            // A line of an item's own (indented, or carried on).
            None => {
                let text = format!("{}\n{}", &text[..at], &text[at..]);
                Enter::Edit { text, caret: at + 1 }
            }
        },
        Kind::Quote => {
            let marker = if body.starts_with("> ") { 2 } else { usize::from(body.starts_with('>')) };
            if marker > 0 && body[marker..].trim().is_empty() {
                return leave(format!("{}{}", &text[..from], &text[to..]));
            }
            let text = format!("{}\n> {}", &text[..at], &text[at..]);
            Enter::Edit { text, caret: at + 3 }
        }
        // Inside a code block, an equation or a table, Enter is a line
        // break (the browser makes those itself); only at the very end of
        // a finished one does it go on to a new block.
        Kind::Code | Kind::Math | Kind::Table => Enter::Split { before: text.trim_end().to_owned(), after: String::new() },
        Kind::Paragraph | Kind::Heading(_) => split(),
    }
}

/// The marker for the item after one marked `marker`: the same bullet, an
/// unticked box, or the next number.
fn next_marker(marker: &str, line: &str) -> String {
    if task_prefix(line).is_some() {
        return format!("{}[ ] ", &marker[..2]);
    }
    if numbered_prefix(line).is_some() {
        let digits = marker.trim_end_matches([' ', '.', ')']);
        let close = &marker[digits.len()..digits.len() + 1];
        let next = digits.parse::<u64>().map_or(1, |n| n + 1);
        return format!("{next}{close} ");
    }
    marker.to_owned()
}

/// Two blocks made one, Backspace at the start of the second: paragraphs
/// run on as one, anything else goes on the next line. With where the
/// cursor goes (where they meet).
pub fn merge(first: &str, second: &str) -> (String, usize) {
    let first = first.trim_end();
    if first.is_empty() {
        return (second.to_owned(), 0);
    }
    let glue = if Kind::of(first) == Kind::Paragraph && Kind::of(second) == Kind::Paragraph { "" } else { "\n" };
    (format!("{first}{glue}{second}"), first.len() + glue.len())
}

/// Where in `source` to put the cursor for a click on its rendered text,
/// `before` being the rendered text ahead of the click and `rendered` all
/// of it. Markdown's marks aren't in the rendered text, so this looks for
/// the last few characters before the click in the source, taking the
/// match nearest where the click falls proportionally, and goes after it.
pub fn caret_for_click(source: &str, before: &str, rendered: &str) -> usize {
    let total = rendered.chars().count().max(1);
    let ahead = before.chars().count().min(total);
    if ahead >= total {
        return source.len();
    }
    let guess = source.len() * ahead / total;
    let chars: Vec<char> = before.chars().collect();
    for len in [24, 12, 6, 3, 1] {
        if chars.len() < len {
            continue;
        }
        let tail: String = chars[chars.len() - len..].iter().collect();
        if tail.trim().is_empty() {
            continue;
        }
        let best = source.match_indices(&tail).map(|(i, _)| i + tail.len()).min_by_key(|&end| end.abs_diff(guess));
        if let Some(end) = best {
            return end;
        }
    }
    floor_boundary(source, guess)
}

/// Where in `source` some text selected in its rendering is: `before` the
/// rendered text ahead of the selection, `selected` the selection. Marks
/// just inside the start (`**` before a bold word) are left out, so
/// formatting what's selected wraps the words.
pub fn selection_for(source: &str, before: &str, selected: &str, rendered: &str) -> (usize, usize) {
    // Matched without the spaces before it (a bold word's `**` can come
    // between), then on past marks and spaces to where the words start.
    let mut start = caret_for_click(source, before.trim_end(), rendered);
    let end = caret_for_click(source, &format!("{before}{selected}"), rendered).max(start);
    let skip = if selected.starts_with(char::is_whitespace) { "*_~`$" } else { "*_~`$ \t\n" };
    while start < end && source[start..].starts_with(|c: char| skip.contains(c)) {
        start += 1;
    }
    // And on past marks closing ones it opens (`**bold` takes its `**`).
    let mut end = end;
    for mark in ['*', '_', '~', '`', '$'] {
        let inside = &source[start..end];
        let runs = inside.char_indices().filter(|&(i, c)| c == mark && !inside[..i].ends_with(mark)).count();
        if runs % 2 == 1 {
            while source[end..].starts_with(mark) {
                end += 1;
            }
        }
    }
    (start, end)
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// One of the editor's commands, from `/` or a block's + menu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Command {
    pub label: &'static str,
    pub hint: &'static str,
    /// Other words it's found by, after `/`.
    pub keywords: &'static str,
    pub action: Action,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    /// The line becomes plain text, or this kind of line.
    Line(Option<LineKind>),
    /// Marks around a placeholder, which is left selected to type over:
    /// `**bold**`.
    Wrap { mark: &'static str, placeholder: &'static str },
    Link,
    /// A block of its own, with `select` (bytes) selected or the cursor
    /// there.
    Block { text: &'static str, select: (usize, usize) },
    /// A new table (`table::NEW`), opened as a grid.
    Table,
    Divider,
    /// The emoji picker (`super::emoji`), from a `:` put where the command
    /// was, the query typed after it.
    Emoji,
    /// The picker for something on the board to link to
    /// (`models::item`), from an `@` put where the command was, the search
    /// typed after it. Only offered where there's a `LinkSource`.
    ItemLink,
    /// The same picker, for something to show in place (`![](item:…)`, in
    /// a block of its own). Not in a table's cell.
    ItemEmbed,
    /// A table's cell as a checkbox (`[ ]`); only in a cell.
    Checkbox,
    /// A picture: the editor asks for a file, uploads it, and puts it in a
    /// block of its own after this one (`![name](url)`). Only offered where
    /// there's a `PictureTarget`.
    Image,
}

impl Action {
    /// Whether it links to or embeds something on the board: only offered
    /// where that's possible.
    pub fn links(self) -> bool {
        matches!(self, Action::ItemLink | Action::ItemEmbed)
    }
}

const BOLD: Command =
    Command { label: "Bold", hint: "**text**", keywords: "strong", action: Action::Wrap { mark: "**", placeholder: "bold text" } };
const ITALIC: Command =
    Command { label: "Italic", hint: "_text_", keywords: "emphasis em", action: Action::Wrap { mark: "_", placeholder: "italic text" } };
const STRIKE: Command = Command {
    label: "Strikethrough",
    hint: "~~text~~",
    keywords: "strike delete",
    action: Action::Wrap { mark: "~~", placeholder: "struck text" },
};
const CODE: Command =
    Command { label: "Inline code", hint: "`code`", keywords: "monospace", action: Action::Wrap { mark: "`", placeholder: "code" } };
const LINK: Command = Command { label: "Web link", hint: "[text](url)", keywords: "link url href", action: Action::Link };
const ITEM_LINK: Command = Command {
    label: "Link to a page",
    hint: "@",
    keywords: "page diagram deck slides presentation work item task wiki note reference mention",
    action: Action::ItemLink,
};
const ITEM_EMBED: Command = Command {
    label: "Embed",
    hint: "preview",
    keywords: "show preview diagram deck slides presentation page work item task wiki note insert",
    action: Action::ItemEmbed,
};
const EQUATION: Command = Command {
    label: "Inline equation",
    hint: "$x$",
    keywords: "math latex formula tex",
    action: Action::Wrap { mark: "$", placeholder: "x^2" },
};
const EMOJI: Command = Command { label: "Emoji", hint: ":tada:", keywords: "smiley face icon symbol", action: Action::Emoji };
const IMAGE: Command =
    Command { label: "Image", hint: "upload", keywords: "picture photo img upload screenshot figure", action: Action::Image };

pub const COMMANDS: &[Command] = &[
    Command { label: "Text", hint: "Plain paragraph", keywords: "paragraph plain normal", action: Action::Line(None) },
    Command { label: "Heading 1", hint: "#", keywords: "h1 title big", action: Action::Line(Some(LineKind::Heading(1))) },
    Command { label: "Heading 2", hint: "##", keywords: "h2 subtitle", action: Action::Line(Some(LineKind::Heading(2))) },
    Command { label: "Heading 3", hint: "###", keywords: "h3 small", action: Action::Line(Some(LineKind::Heading(3))) },
    Command { label: "Bulleted list", hint: "-", keywords: "ul unordered bullets", action: Action::Line(Some(LineKind::Bullet)) },
    Command { label: "Numbered list", hint: "1.", keywords: "ol ordered numbers", action: Action::Line(Some(LineKind::Numbered)) },
    Command { label: "To-do list", hint: "- [ ]", keywords: "todo task checkbox check", action: Action::Line(Some(LineKind::Task)) },
    Command { label: "Quote", hint: ">", keywords: "blockquote citation", action: Action::Line(Some(LineKind::Quote)) },
    BOLD,
    ITALIC,
    STRIKE,
    CODE,
    ITEM_LINK,
    ITEM_EMBED,
    IMAGE,
    LINK,
    EQUATION,
    EMOJI,
    Command { label: "Block equation", hint: "$$", keywords: "math latex formula tex display", action: Action::Block { text: "$$\n\n$$", select: (3, 3) } },
    Command { label: "Code block", hint: "```", keywords: "pre snippet program", action: Action::Block { text: "```\n\n```", select: (4, 4) } },
    Command { label: "Table", hint: "| a | b |", keywords: "grid columns rows sheet", action: Action::Table },
    Command { label: "Divider", hint: "---", keywords: "rule line separator hr", action: Action::Divider },
];

/// What `/` offers in a table's cell: what fits on one line, and a
/// checkbox (for a cell with nothing else in it).
pub const CELL_COMMANDS: &[Command] = &[
    BOLD,
    ITALIC,
    STRIKE,
    CODE,
    ITEM_LINK,
    LINK,
    EQUATION,
    EMOJI,
    Command { label: "Checkbox", hint: "[ ]", keywords: "todo task check done tick", action: Action::Checkbox },
];

/// The commands `query` (what's typed after `/`) finds, best first: those
/// whose name starts with it, then any with a word that does. `links` says
/// whether things can be linked to here.
pub fn find(query: &str, links: bool) -> Vec<&'static Command> {
    find_in(COMMANDS, query).into_iter().filter(|command| links || !command.action.links()).collect()
}

/// `find`, in a table's cell; `empty` says the cell has nothing else in
/// it, so it can be a checkbox.
pub fn find_in_cell(query: &str, empty: bool, links: bool) -> Vec<&'static Command> {
    find_in(CELL_COMMANDS, query)
        .into_iter()
        .filter(|command| (empty || command.action != Action::Checkbox) && (links || !command.action.links()))
        .collect()
}

fn find_in(commands: &'static [Command], query: &str) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return commands.iter().collect();
    }
    let starts: Vec<_> = commands.iter().filter(|c| c.label.to_lowercase().starts_with(&query)).collect();
    let words = commands.iter().filter(|c| {
        !starts.contains(c)
            && c.label.to_lowercase().split(' ').chain(c.keywords.split(' ')).any(|word| word.starts_with(&query))
    });
    starts.iter().copied().chain(words).collect()
}

/// What a command leaves: the block's text and selection, and any blocks
/// it adds after it, with which of them (0 being the block itself) gets
/// the cursor, and where. With `grid`, that block is a table to open as
/// one, at its first cell, and `select` doesn't count.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Applied {
    pub text: String,
    pub after: Vec<String>,
    pub focus: usize,
    pub select: (usize, usize),
    pub grid: bool,
}

/// `/command` typed in a block: `text` with the `/` at `slash` and the
/// cursor at `caret` (the query between), then the command.
pub fn apply_slash(text: &str, slash: usize, caret: usize, command: &Command) -> Applied {
    let caret = caret.clamp(slash, text.len());
    let rest = format!("{}{}", &text[..slash], &text[caret..]);
    apply_at(&rest, slash, command)
}

/// A command from a block's + menu: an empty block becomes it; otherwise
/// it goes in a new block after.
pub fn apply_new(text: &str, command: &Command) -> Applied {
    let fresh = apply_at("", 0, command);
    if text.trim().is_empty() {
        return fresh;
    }
    let mut after = vec![fresh.text];
    after.extend(fresh.after);
    Applied { text: text.to_owned(), after, focus: fresh.focus + 1, ..fresh }
}

fn apply_at(text: &str, at: usize, command: &Command) -> Applied {
    let here = |text: String, select| Applied { text, after: Vec::new(), focus: 0, select, grid: false };
    match command.action {
        Action::Line(kind) => {
            let (text, caret) = set_line(text, at, kind);
            here(text, (caret, caret))
        }
        Action::Wrap { mark, placeholder } => {
            let text = format!("{}{mark}{placeholder}{mark}{}", &text[..at], &text[at..]);
            let start = at + mark.len();
            here(text, (start, start + placeholder.len()))
        }
        Action::Link => {
            let text = format!("{}[link text](https://){}", &text[..at], &text[at..]);
            here(text, (at + 1, at + 1 + "link text".len()))
        }
        // The `:` the picker searches after; the editor opens it.
        Action::Emoji => {
            let text = format!("{}:{}", &text[..at], &text[at..]);
            here(text, (at + 1, at + 1))
        }
        // Likewise the `@` the link picker searches after.
        Action::ItemLink | Action::ItemEmbed => {
            let text = format!("{}@{}", &text[..at], &text[at..]);
            here(text, (at + 1, at + 1))
        }
        // Only offered in an empty cell (`find_in_cell`), which it fills.
        Action::Checkbox => here("[ ]".to_owned(), (3, 3)),
        // The command goes; the picture comes once it's uploaded.
        Action::Image => here(text.to_owned(), (at, at)),
        Action::Block { text: block, select } if text.trim().is_empty() => here(block.to_owned(), select),
        Action::Block { text: block, select } => {
            Applied { text: text.trim_end().to_owned(), after: vec![block.to_owned()], focus: 1, select, grid: false }
        }
        Action::Table if text.trim().is_empty() => Applied { grid: true, ..here(NEW.to_owned(), (0, 0)) },
        Action::Table => {
            Applied { text: text.trim_end().to_owned(), after: vec![NEW.to_owned()], focus: 1, select: (0, 0), grid: true }
        }
        Action::Divider if text.trim().is_empty() => {
            Applied { text: "---".to_owned(), after: vec![String::new()], focus: 1, select: (0, 0), grid: false }
        }
        Action::Divider => Applied {
            text: text.trim_end().to_owned(),
            after: vec!["---".to_owned(), String::new()],
            focus: 2,
            select: (0, 0),
            grid: false,
        },
    }
}

/// The line holding `at` made plain (`None`) or this kind, whatever it
/// was; and where the cursor goes (the line's end).
fn set_line(text: &str, at: usize, kind: Option<LineKind>) -> (String, usize) {
    let (from, to) = line_span(text, at, at);
    let line = &text[from..to];
    let indent = line.len() - line.trim_start().len();
    let body = &line[indent..];
    let hashes = body.len() - body.trim_start_matches('#').len();
    let marker = if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') {
        hashes + 1
    } else if let Some(len) = list_prefix(body) {
        len
    } else if body.starts_with("> ") {
        2
    } else {
        usize::from(body.starts_with('>'))
    };
    let prefix = kind.map(LineKind::prefix).unwrap_or_default();
    let new_line = format!("{}{prefix}{}", &line[..indent], &body[marker..]);
    let caret = from + new_line.len();
    (format!("{}{new_line}{}", &text[..from], &text[to..]), caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_split_into_blocks_and_join_back() {
        let source = "# Plan\n\nFirst we *go*.\nThen we stop.\n\n- a\n- b\n\n  more about b\n\n```\nx\n\ny\n```\n\n---\n| a | b |\n| - | - |\n| 1 | 2 |\n\n$$\nx^2\n$$\n\n[ref]: https://example.com\n";
        let blocks = split(source);
        assert_eq!(
            blocks,
            [
                "# Plan",
                "First we *go*.\nThen we stop.",
                "- a\n- b\n\n  more about b",
                "```\nx\n\ny\n```",
                "---",
                "| a | b |\n| - | - |\n| 1 | 2 |",
                "$$\nx^2\n$$",
                "[ref]: https://example.com",
            ]
        );
        // Joined, it splits the same again.
        assert_eq!(split(&join(blocks.iter().map(String::as_str))), blocks);
        assert!(split("").is_empty());
        assert!(split("\n\n  \n").is_empty());
        assert_eq!(join(["a", "", "  ", "b  "]), "a\n\nb");
    }

    #[test]
    fn kinds_go_by_the_first_line() {
        assert_eq!(Kind::of("## Sub"), Kind::Heading(2));
        assert_eq!(Kind::of("#hashtag"), Kind::Paragraph);
        assert_eq!(Kind::of("- [ ] task"), Kind::List);
        assert_eq!(Kind::of("3. third"), Kind::List);
        assert_eq!(Kind::of("```rust\n"), Kind::Code);
        assert_eq!(Kind::of("$$\nx\n$$"), Kind::Math);
        assert_eq!(Kind::of("| a |"), Kind::Table);
        assert_eq!(Kind::of("> said"), Kind::Quote);
    }

    fn enter_at(marked: &str) -> Enter {
        let at = marked.find('|').unwrap();
        enter(&marked.replacen('|', "", 1), at)
    }

    fn edited(text: &str, caret: usize) -> String {
        format!("{}|{}", &text[..caret], &text[caret..])
    }

    #[test]
    fn enter_splits_paragraphs_and_headings() {
        assert_eq!(enter_at("one| two"), Enter::Split { before: "one".into(), after: " two".into() });
        assert_eq!(enter_at("# Title|"), Enter::Split { before: "# Title".into(), after: String::new() });
        // At the start: an empty block goes above.
        assert_eq!(enter_at("|text"), Enter::Split { before: String::new(), after: "text".into() });
    }

    #[test]
    fn enter_carries_lists_on() {
        let Enter::Edit { text, caret } = enter_at("- milk|") else { panic!() };
        assert_eq!(edited(&text, caret), "- milk\n- |");
        let Enter::Edit { text, caret } = enter_at("- [x] milk|") else { panic!() };
        assert_eq!(edited(&text, caret), "- [x] milk\n- [ ] |");
        let Enter::Edit { text, caret } = enter_at("1. one\n2. two|") else { panic!() };
        assert_eq!(edited(&text, caret), "1. one\n2. two\n3. |");
        let Enter::Edit { text, caret } = enter_at("- a\n  - nest|ed") else { panic!() };
        assert_eq!(edited(&text, caret), "- a\n  - nest\n  - |ed");
        let Enter::Edit { text, caret } = enter_at("> said|") else { panic!() };
        assert_eq!(edited(&text, caret), "> said\n> |");
    }

    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        assert_eq!(enter_at("- a\n- b\n- |"), Enter::Split { before: "- a\n- b".into(), after: String::new() });
        assert_eq!(enter_at("- |"), Enter::Edit { text: String::new(), caret: 0 });
        assert_eq!(enter_at("> a\n> |"), Enter::Split { before: "> a".into(), after: String::new() });
    }

    #[test]
    fn enter_leaves_finished_code_blocks() {
        assert_eq!(enter_at("```\nx\n```|"), Enter::Split { before: "```\nx\n```".into(), after: String::new() });
    }

    #[test]
    fn backspace_at_the_start_merges() {
        assert_eq!(merge("one", "two"), ("onetwo".into(), 3));
        assert_eq!(merge("# Head", "two"), ("# Head\ntwo".into(), 7));
        assert_eq!(merge("", "two"), ("two".into(), 0));
    }

    #[test]
    fn selections_in_the_rendering_map_to_the_source() {
        let source = "Some **bold** words here.";
        let rendered = "Some bold words here.";
        let (start, end) = selection_for(source, "Some ", "bold", rendered);
        assert_eq!(&source[start..end], "bold");
        let (start, end) = selection_for(source, "Some bold ", "words", rendered);
        assert_eq!(&source[start..end], "words");
        let (start, end) = selection_for(source, "", "Some bold", rendered);
        assert_eq!(&source[start..end], "Some **bold**");
    }

    #[test]
    fn clicks_land_where_the_text_is() {
        let source = "Some **bold** words, and more words.";
        let rendered = "Some bold words, and more words.";
        let at = caret_for_click(source, "Some bold wo", rendered);
        assert_eq!(&source[..at], "Some **bold** wo");
        // Repeated words go to the nearer one.
        let at = caret_for_click(source, "Some bold words, and more wo", rendered);
        assert_eq!(&source[..at], "Some **bold** words, and more wo");
        assert_eq!(caret_for_click(source, rendered, rendered), source.len());
        assert_eq!(caret_for_click("# Title", "", "Title"), 0);
        // Nothing to go on: the same share of the way along.
        assert!(caret_for_click("é".repeat(10).as_str(), "xxxxx", "xxxxxxxxxx") <= 20);
    }

    #[test]
    fn slash_finds_commands() {
        let names = |q| find(q, true).iter().map(|c| c.label).collect::<Vec<_>>();
        assert_eq!(names("head"), ["Heading 1", "Heading 2", "Heading 3"]);
        assert_eq!(names("math")[..2], ["Inline equation", "Block equation"]);
        assert_eq!(names("tab"), ["Table"]);
        assert_eq!(names("").len(), COMMANDS.len());
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn link_finds_links_to_pages_first_where_there_can_be_any() {
        let names = |q, links| find(q, links).iter().map(|c| c.label).collect::<Vec<_>>();
        assert_eq!(names("link", true), ["Link to a page", "Web link"]);
        assert_eq!(names("diagram", true), ["Link to a page", "Embed"]);
        assert_eq!(names("emb", true), ["Embed"]);
        // Nothing to link from: web links only.
        assert_eq!(names("link", false), ["Web link"]);
        assert!(names("emb", false).is_empty());
        assert_eq!(names("", false).len(), COMMANDS.len() - 2);
        let cell = |q, links| find_in_cell(q, true, links).iter().map(|c| c.label).collect::<Vec<_>>();
        assert_eq!(cell("link", true), ["Link to a page", "Web link"]);
        assert_eq!(cell("link", false), ["Web link"]);
        // Nothing shows in place in a cell.
        assert!(cell("emb", true).is_empty());
    }

    #[test]
    fn cells_only_get_what_fits_on_a_line() {
        let names = |q, empty| find_in_cell(q, empty, true).iter().map(|c| c.label).collect::<Vec<_>>();
        assert!(names("", true).iter().all(|label| !label.starts_with("Heading") && *label != "Table"));
        assert_eq!(names("check", true), ["Checkbox"]);
        // Not in a cell with something in it already.
        assert!(names("check", false).is_empty());
        assert_eq!(names("emo", false), ["Emoji"]);
        assert_eq!(names("emo", true), names("emoji", true));
    }

    fn command(label: &str) -> &'static Command {
        COMMANDS.iter().chain(CELL_COMMANDS).find(|c| c.label == label).unwrap()
    }

    #[test]
    fn emoji_leaves_a_colon_to_search_after() {
        let a = apply_slash("Great /emoji", 6, 12, command("Emoji"));
        assert_eq!((a.text.as_str(), a.select), ("Great :", (7, 7)));
        let a = apply_slash("/check", 0, 6, command("Checkbox"));
        assert_eq!(a.text, "[ ]");
        let a = apply_slash("See /link", 4, 9, command("Link to a page"));
        assert_eq!((a.text.as_str(), a.select), ("See @", (5, 5)));
    }

    #[test]
    fn slash_commands_change_the_line() {
        let a = apply_slash("- old /h2", 6, 9, command("Heading 2"));
        assert_eq!((a.text.as_str(), a.select), ("## old ", (7, 7)));
        let a = apply_slash("note /todo", 5, 10, command("To-do list"));
        assert_eq!(a.text, "- [ ] note ");
        let a = apply_slash("# big /text", 6, 11, command("Text"));
        assert_eq!(a.text, "big ");
    }

    #[test]
    fn slash_commands_insert_marks_and_blocks() {
        let a = apply_slash("area /eq", 5, 8, command("Inline equation"));
        assert_eq!((a.text.as_str(), &a.text[a.select.0..a.select.1]), ("area $x^2$", "x^2"));
        let a = apply_slash("/table", 0, 6, command("Table"));
        assert_eq!((a.text.as_str(), a.after.len(), a.grid), (NEW, 0, true));
        let a = apply_slash("Sizes: /tab", 7, 11, command("Table"));
        assert_eq!((a.text.as_str(), a.after.as_slice(), a.focus, a.grid), ("Sizes:", [NEW.to_owned()].as_slice(), 1, true));
        // In a block with something in it, a block goes after.
        let a = apply_slash("text /code", 5, 10, command("Code block"));
        assert_eq!((a.text.as_str(), a.after.as_slice(), a.focus), ("text", ["```\n\n```".to_owned()].as_slice(), 1));
        let a = apply_slash("/div", 0, 4, command("Divider"));
        assert_eq!((a.text.as_str(), a.after.len(), a.focus), ("---", 1, 1));
    }

    #[test]
    fn the_plus_menu_adds_a_block_after() {
        let a = apply_new("Some text", command("Heading 1"));
        assert_eq!((a.text.as_str(), a.after.as_slice(), a.focus, a.select), ("Some text", ["# ".to_owned()].as_slice(), 1, (2, 2)));
        let a = apply_new("", command("Block equation"));
        assert_eq!((a.text.as_str(), a.focus), ("$$\n\n$$", 0));
        let a = apply_new("x", command("Divider"));
        assert_eq!((a.after.as_slice(), a.focus), (["---".to_owned(), String::new()].as_slice(), 2));
        let a = apply_new("x", command("Table"));
        assert_eq!((a.after.as_slice(), a.focus, a.grid), ([NEW.to_owned()].as_slice(), 1, true));
    }
}
