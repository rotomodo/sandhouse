//! A page's Markdown as the editor draws it, for the server to send: the
//! same elements and classes CodeMirror makes (`crates/ui/js/src/markdown/
//! editor.js`, `decorate`), read only and without the cursor in it, so the
//! text shows before the editor has loaded and the editor then takes its
//! place without anything moving (`ui::components::editor::code`).
//!
//! A line of the text is a `.cm-line`; headings, quotes and code blocks
//! mark their lines; emphasis, code, links and the like mark their text;
//! the Markdown's own marks (`**`, `[`, `](…)`, `## `) are left out, as
//! the editor hides them with the cursor elsewhere; bullets, task boxes,
//! rules, pictures, equations and links to other things are the editor's
//! widgets, the last three rendered as the editor's Rust renders them
//! (`piece_html`); a table is its grid.
//!
//! What the editor only draws in the browser stays as it reads here: code
//! isn't highlighted (colours only), a Mermaid diagram is its code, and
//! equations are MathML rather than KaTeX. A list item's wrapped rows hang
//! under its text by an estimate of what's before it, which the editor
//! measures.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};

use models::{channel::bare_urls, web::html_escape, wiki};

use crate::{
    ItemLinks, piece_html,
    table::{Align, Check, Table},
};

/// The editor's own marks: `editor.js`'s `LIVE_LINK`, `DIM` and the rest.
const LIVE_LINK: &str = "cm-md-link cm-md-live";
const MISSING: &str = "cm-md-missing";
const DIM: &str = "cm-md-mark";
const DONE: &str = "cm-md-done";
const RENDERED: &str = "cm-md-render cm-md-follows";
const RENDERED_BLOCK: &str = "cm-md-render cm-md-render-block cm-md-follows";

/// `source` as the editor draws it, read only (`read_only`, its table
/// grids too) or not, never focused. `wiki`: a wiki's pages, as
/// `(title_key, href)`, for its `[[links]]`; `None` outside wikis.
pub fn editor_html(
    source: &str,
    wiki: Option<&[(String, String)]>,
    items: Option<&ItemLinks>,
    read_only: bool,
) -> String {
    let mut look = Look::new(source, items, read_only);
    if wiki.is_some() {
        look.anchors = wiki::headings(source).into_iter().map(|heading| heading.anchor).collect::<Vec<_>>().into_iter();
    }
    look.read(wiki);
    look.hangs();
    look.html()
}

/// What `decorate` would give `source`, by byte ranges, and its lines.
struct Look<'a> {
    source: &'a str,
    items: Option<&'a ItemLinks>,
    read_only: bool,
    /// Where each line starts and ends, its line break left out.
    lines: Vec<Range<usize>>,
    /// Each line's own classes (`Decoration.line`).
    line_classes: Vec<Vec<&'static str>>,
    /// Each line's style: a list item's hanging indent.
    line_styles: Vec<Option<String>>,
    /// Each line's id: a wiki heading's anchor, so "On this page" goes to
    /// it before the editor's here.
    line_ids: Vec<Option<String>>,
    /// A wiki's headings' anchors, in order (`wiki::headings`); none
    /// outside wikis.
    anchors: std::vec::IntoIter<String>,
    /// Lines whose text isn't a list's (code blocks, tables): no hang.
    unhung: Vec<bool>,
    /// Lines in a list item.
    listed: Vec<bool>,
    /// Text marked with classes (`Decoration.mark`).
    marks: Vec<(Range<usize>, &'static str)>,
    /// Text left out, or drawn as a widget's HTML in its place
    /// (`Decoration.replace`). Never overlapping: each starts past the
    /// last one's end, as `decorate`'s `replace` has it.
    replaced: Vec<(Range<usize>, Option<String>)>,
    /// Whole lines drawn as a block widget's HTML: the first line, the
    /// last, the HTML.
    blocks: Vec<(usize, usize, String)>,
}

impl<'a> Look<'a> {
    fn new(source: &'a str, items: Option<&'a ItemLinks>, read_only: bool) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for (at, _) in source.match_indices('\n') {
            lines.push(start..trim_cr(source, start, at));
            start = at + 1;
        }
        lines.push(start..trim_cr(source, start, source.len()));
        let count = lines.len();
        Look {
            source,
            items,
            read_only,
            lines,
            line_classes: vec![Vec::new(); count],
            line_styles: vec![None; count],
            line_ids: vec![None; count],
            anchors: Vec::new().into_iter(),
            unhung: vec![false; count],
            listed: vec![false; count],
            marks: Vec::new(),
            replaced: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// The line `pos` is on.
    fn line_of(&self, pos: usize) -> usize {
        self.lines.partition_point(|line| line.start <= pos).saturating_sub(1)
    }

    /// The lines `range` covers (a line break at its end doesn't count).
    fn lines_in(&self, range: &Range<usize>) -> Range<usize> {
        let last = if range.end > range.start { range.end - 1 } else { range.start };
        self.line_of(range.start)..self.line_of(last) + 1
    }

    fn line_class(&mut self, range: &Range<usize>, class: &'static str) {
        for line in self.lines_in(range) {
            if !self.line_classes[line].contains(&class) {
                self.line_classes[line].push(class);
            }
        }
    }

    fn mark(&mut self, range: Range<usize>, class: &'static str) {
        if range.end > range.start {
            self.marks.push((range, class));
        }
    }

    /// Leaves out `range`, or draws `html` there; not if it overlaps what's
    /// already replaced, or crosses a line (only a block widget does).
    fn replace(&mut self, range: Range<usize>, html: Option<String>) -> bool {
        if range.start >= range.end || self.line_of(range.start) != self.line_of(range.end - 1) {
            return false;
        }
        if self.replaced.iter().any(|(r, _)| r.start < range.end && range.start < r.end) {
            return false;
        }
        self.replaced.push((range, html));
        true
    }

    fn hide(&mut self, range: Range<usize>) -> bool {
        self.replace(range, None)
    }

    /// `range` and the space after it, if there's one.
    fn with_space(&self, range: Range<usize>) -> Range<usize> {
        let after = usize::from(self.source[range.end..].starts_with(' '));
        range.start..range.end + after
    }

    /// Lines `range` covers whole, if it starts and ends with them.
    fn whole_lines(&self, range: &Range<usize>) -> Option<(usize, usize)> {
        let lines = self.lines_in(range);
        let (first, last) = (lines.start, lines.end - 1);
        let end = range.end.min(self.source.len());
        let ends_line = end == self.lines[last].end || self.source[self.lines[last].end..end].trim().is_empty();
        (range.start == self.lines[first].start && ends_line).then_some((first, last))
    }

    /// `range` drawn as `piece_html` renders it: a block of its own if it's
    /// on lines of its own and `block`, else inline.
    fn rendered(&mut self, range: Range<usize>, block: bool) -> bool {
        let html = piece_html(&self.source[range.clone()], self.items);
        if block && let Some((first, last)) = self.whole_lines(&range) {
            self.blocks.push((first, last, format!(r#"<div class="{RENDERED_BLOCK}">{html}</div>"#)));
            return true;
        }
        self.replace(range, Some(format!(r#"<span class="{RENDERED}">{html}</span>"#)))
    }

    /// Walks the Markdown, as `decorate` walks CodeMirror's tree.
    fn read(&mut self, wiki_links: Option<&[(String, String)]>) {
        let source = self.source;
        // Inside a link or picture, whose insides `decorate` doesn't look
        // at: how deep.
        let mut skip = 0usize;
        let mut in_code = false;
        let mut quotes = 0usize;
        // Each open list: bulleted or not.
        let mut lists: Vec<bool> = Vec::new();
        // An item's marker, till it's known whether a task box follows.
        let mut marker: Option<(Range<usize>, bool)> = None;
        // Text in a row, unbroken, which `[[links]]` and addresses are
        // looked for in whole (the parser splits it at brackets).
        let mut run: Option<Range<usize>> = None;

        for (event, range) in Parser::new_ext(source, wiki::MARKDOWN).into_offset_iter() {
            if skip > 0 {
                match event {
                    Event::Start(_) => skip += 1,
                    Event::End(_) => skip -= 1,
                    _ => {}
                }
                continue;
            }
            if let Event::Text(_) = event
                && !in_code
            {
                run = match run {
                    Some(text) if text.end == range.start => Some(text.start..range.end),
                    Some(text) => {
                        self.text(text, wiki_links);
                        Some(range)
                    }
                    None => Some(range),
                };
                continue;
            }
            if let Some(text) = run.take() {
                self.text(text, wiki_links);
            }
            if let Some(pending) = marker.take() {
                match event {
                    Event::TaskListMarker(checked) => {
                        self.task(pending.0, range, checked);
                        continue;
                    }
                    Event::Start(Tag::Paragraph) => {
                        marker = Some(pending);
                        continue;
                    }
                    _ => self.list_mark(pending.0, pending.1),
                }
            }
            match event {
                Event::Start(Tag::Heading { level, .. }) => self.heading(range, level as usize),
                Event::Start(Tag::Emphasis) => self.emphasis(range, "cm-md-em", 1),
                Event::Start(Tag::Strong) => self.emphasis(range, "cm-md-strong", 2),
                Event::Start(Tag::Strikethrough) => {
                    let tildes = source[range.clone()].chars().take_while(|c| *c == '~').count().clamp(1, 2);
                    self.emphasis(range, "cm-md-strike", tildes);
                }
                Event::Code(_) => self.code(range),
                Event::InlineMath(_) => {
                    self.rendered(range, false);
                }
                Event::DisplayMath(_) => {
                    self.rendered(range, true);
                }
                Event::Start(Tag::Image { .. }) => {
                    self.rendered(range, false);
                    skip = 1;
                }
                Event::Start(Tag::Link { link_type, dest_url, .. }) => {
                    if dest_url.starts_with("item:") {
                        self.rendered(range, false);
                    } else {
                        match link_type {
                            LinkType::Inline => self.link(range),
                            LinkType::Autolink | LinkType::Email => self.mark(range, LIVE_LINK),
                            // A reference link is just text to the app's
                            // renderer, and to the editor.
                            _ => {}
                        }
                    }
                    skip = 1;
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    quotes += 1;
                    self.line_class(&range, "cm-md-quote");
                    if quotes == 1 {
                        self.quote_marks(&range);
                    }
                }
                Event::End(TagEnd::BlockQuote(_)) => quotes = quotes.saturating_sub(1),
                Event::Start(Tag::List(first)) => lists.push(first.is_none()),
                Event::End(TagEnd::List(_)) => {
                    lists.pop();
                }
                Event::Start(Tag::Item) => {
                    for line in self.lines_in(&range) {
                        self.listed[line] = true;
                    }
                    marker = self.item_marker(range.start).map(|at| (at, lists.last().copied().unwrap_or(true)));
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    in_code = true;
                    self.code_block(&range, matches!(kind, CodeBlockKind::Fenced(_)));
                }
                Event::End(TagEnd::CodeBlock) => in_code = false,
                Event::Rule => {
                    let line = self.lines[self.line_of(range.start)].clone();
                    let text = &source[line.clone()];
                    let start = line.start + (text.len() - text.trim_start().len());
                    let end = line.start + text.trim_end().len();
                    self.replace(start..end, Some(r#"<span class="cm-md-rule"></span>"#.to_owned()));
                }
                Event::Start(Tag::Table(_)) => {
                    self.table(&range);
                    skip = 1;
                }
                _ => {}
            }
        }
        if let Some(text) = run {
            self.text(text, wiki_links);
        }
        if let Some((at, bulleted)) = marker {
            self.list_mark(at, bulleted);
        }
    }

    fn heading(&mut self, range: Range<usize>, level: usize) {
        let class = ["cm-md-h1", "cm-md-h2", "cm-md-h3", "cm-md-h4", "cm-md-h5", "cm-md-h6"][level.clamp(1, 6) - 1];
        self.line_class(&range, "cm-md-h");
        self.line_class(&range, class);
        let lines = self.lines_in(&range);
        self.line_ids[lines.start] = self.anchors.next();
        let first = self.lines[lines.start].clone();
        let text = &self.source[first.clone()];
        let indent = text.len() - text.trim_start().len();
        if text.trim_start().starts_with('#') {
            // `## ` (the space too), and a closing `##` the same way.
            let hashes = text[indent..].chars().take_while(|c| *c == '#').count();
            let open = first.start + indent..first.start + indent + hashes;
            let open = self.with_space(open);
            self.hide(open.clone());
            let trimmed = text.trim_end();
            let closing = trimmed.len() - trimmed.trim_end_matches('#').len();
            let before = trimmed[..trimmed.len() - closing].chars().next_back();
            if closing > 0 && first.start + trimmed.len() - closing >= open.end && before.is_none_or(|c| c == ' ') {
                let end = first.start + trimmed.len();
                self.hide(end - closing..end);
            }
        } else if lines.end - lines.start > 1 {
            // A setext heading's underline, dimmed.
            let under = self.lines[lines.end - 1].clone();
            let text = &self.source[under.clone()];
            let start = under.start + (text.len() - text.trim_start().len());
            self.mark(start..under.start + text.trim_end().len(), DIM);
        }
    }

    /// Emphasis, strong or struck through: marked, its `marks` characters
    /// at each end left out.
    fn emphasis(&mut self, range: Range<usize>, class: &'static str, marks: usize) {
        if range.end - range.start < marks * 2 {
            return;
        }
        self.mark(range.clone(), class);
        self.hide(range.start..range.start + marks);
        self.hide(range.end - marks..range.end);
    }

    fn code(&mut self, range: Range<usize>) {
        let text = &self.source[range.clone()];
        let open = text.chars().take_while(|c| *c == '`').count();
        let close = text.len() - text.trim_end_matches('`').len();
        self.mark(range.clone(), "cm-md-code");
        if open > 0 && close > 0 && open + close <= text.len() {
            self.hide(range.start..range.start + open);
            self.hide(range.end - close..range.end);
        }
    }

    /// `[text](url "title")`: the text as a link, the rest left out.
    fn link(&mut self, range: Range<usize>) {
        let text = &self.source[range.clone()];
        let Some(close) = closing_bracket(text) else { return };
        let close = range.start + close;
        self.mark(range.start + 1..close, LIVE_LINK);
        self.hide(range.start..range.start + 1);
        self.hide(close..range.end);
    }

    /// Text: its `[[links]]` in a wiki, and its web addresses.
    fn text(&mut self, range: Range<usize>, wiki_links: Option<&[(String, String)]>) {
        let text = &self.source[range.clone()];
        let mut links = Vec::new();
        if let Some(pages) = wiki_links {
            for (at, inner) in wiki_links_in(text) {
                let from = range.start + at;
                let to = from + inner.len() + 4;
                let (target, label_at) = match inner.find('|') {
                    Some(pipe) => (&inner[..pipe], from + 2 + pipe + 1),
                    None => (inner, from + 2),
                };
                let key = wiki::title_key(target);
                let look = if pages.iter().any(|(title, _)| *title == key) { LIVE_LINK } else { MISSING };
                self.mark(label_at..to - 2, look);
                self.hide(from..label_at);
                self.hide(to - 2..to);
                links.push(from..to);
            }
        }
        for found in bare_urls(text) {
            let found = range.start + found.start..range.start + found.end;
            if !links.iter().any(|link| link.start < found.end && found.start < link.end) {
                self.mark(found, LIVE_LINK);
            }
        }
    }

    /// Each `>` on the quote's lines left out, with the space after it.
    fn quote_marks(&mut self, range: &Range<usize>) {
        for line in self.lines_in(range) {
            let line = self.lines[line].clone();
            let bytes = self.source.as_bytes();
            let mut at = line.start;
            loop {
                while at < line.end && bytes[at] == b' ' {
                    at += 1;
                }
                if at >= line.end || bytes[at] != b'>' {
                    break;
                }
                let mark = self.with_space(at..at + 1);
                at = mark.end;
                self.hide(mark);
            }
        }
    }

    /// The marker of the list item starting at `start`: `-`, `*`, `+`, or
    /// a number and `.` or `)`.
    fn item_marker(&self, start: usize) -> Option<Range<usize>> {
        let rest = &self.source[start..];
        let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let rest = &rest[indent..];
        let at = start + indent;
        if rest.starts_with(['-', '*', '+']) {
            return Some(at..at + 1);
        }
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        (digits > 0 && rest[digits..].starts_with(['.', ')'])).then(|| at..at + digits + 1)
    }

    /// A bullet as the editor's dot; a number dimmed.
    fn list_mark(&mut self, at: Range<usize>, bulleted: bool) {
        if !bulleted || !self.replace(at.clone(), Some(r#"<span class="cm-md-bullet">•</span>"#.to_owned())) {
            self.mark(at, "cm-md-listmark");
        }
    }

    /// `- [ ] ` as a box to tick; a ticked one's text struck through.
    fn task(&mut self, marker: Range<usize>, task: Range<usize>, checked: bool) {
        if checked {
            let line = self.lines[self.line_of(task.end)].clone();
            let end = line.start + self.source[line].trim_end().len();
            self.mark(task.end..end.max(task.end), DONE);
        }
        let (tick, label) = if checked { (" checked", "Done") } else { ("", "To do") };
        let html = format!(r#"<input type="checkbox" class="cm-md-check"{tick} aria-label="{label}">"#);
        let box_at = self.with_space(marker.start..task.end);
        if !self.replace(box_at, Some(html)) {
            self.mark(marker, "cm-md-listmark");
        }
    }

    /// A code block's lines; a fenced one's fences (and language) dimmed.
    fn code_block(&mut self, range: &Range<usize>, fenced: bool) {
        self.line_class(range, "cm-md-codeblock");
        let lines = self.lines_in(range);
        for line in lines.clone() {
            self.unhung[line] = true;
        }
        if !fenced {
            return;
        }
        let first = self.lines[lines.start].clone();
        let text = &self.source[first.clone()];
        let indent = text.len() - text.trim_start().len();
        let fence = text[indent..].chars().next().filter(|c| matches!(c, '`' | '~'));
        self.mark(first.start + indent..first.start + text.trim_end().len(), DIM);
        let Some(fence) = fence else { return };
        if lines.end - lines.start > 1 {
            let last = self.lines[lines.end - 1].clone();
            let text = &self.source[last.clone()];
            let trimmed = text.trim();
            if !trimmed.is_empty() && trimmed.chars().all(|c| c == fence) {
                let start = last.start + (text.len() - text.trim_start().len());
                self.mark(start..start + trimmed.len(), DIM);
            }
        }
    }

    /// A table as the editor's grid; its Markdown if the grid can't show
    /// it, or the app's renderer reads it as more of the list item or quote
    /// it's right under.
    fn table(&mut self, range: &Range<usize>) {
        let lines = self.lines_in(range);
        for line in lines.clone() {
            self.unhung[line] = true;
        }
        let (first, last) = (lines.start, lines.end - 1);
        let src = &self.source[self.lines[first].start..self.lines[last].end];
        let lazy = first > 0
            && !self.source[self.lines[first - 1].clone()].trim().is_empty()
            && (self.listed[first - 1] || self.line_classes[first - 1].contains(&"cm-md-quote"));
        match Table::parse(src).filter(|_| !lazy) {
            Some(table) => {
                let html = self.grid(&table);
                self.blocks.push((first, last, html));
            }
            None => self.line_class(range, "cm-md-table"),
        }
    }

    /// `table.js`'s `TableWidget`, as its `build` makes it.
    fn grid(&self, table: &Table) -> String {
        let read_only = if self.read_only { " cm-md-grid-readonly" } else { "" };
        let sized = if table.widths.is_some() { " cm-md-grid-sized" } else { "" };
        let editable = if self.read_only { "false" } else { "plaintext-only" };
        let mut html = format!(
            r#"<div class="cm-md-grid-wrap{read_only}"><div class="cm-md-grid-scroll"><table class="cm-md-grid{sized}">"#
        );
        for (r, row) in table.rows.iter().enumerate() {
            let (cell, section) = if r == 0 { ("th", "<thead>") } else { ("td", "") };
            if r == 0 {
                html.push_str(section);
            } else if r == 1 {
                html.push_str("</thead><tbody>");
            }
            html.push_str("<tr>");
            if r == 0 {
                html.push_str(r#"<th class="cm-md-grid-handle"></th>"#);
            } else {
                html.push_str(r#"<td class="cm-md-grid-handle" title="Drag to move the row">⋮⋮</td>"#);
            }
            for (col, text) in row.iter().enumerate() {
                let mut style = String::new();
                match table.align.get(col) {
                    Some(Align::Left) => style.push_str("text-align: left;"),
                    Some(Align::Center) => style.push_str("text-align: center;"),
                    Some(Align::Right) => style.push_str("text-align: right;"),
                    _ => {}
                }
                if r == 0
                    && let Some(width) = table.widths.as_ref().and_then(|widths| widths.get(col))
                {
                    style.push_str(&format!(" width: {width}ch; min-width: {width}ch; max-width: {width}ch;"));
                }
                let style = if style.is_empty() { String::new() } else { format!(r#" style="{}""#, style.trim()) };
                html.push_str(&format!(r#"<{cell} class="cm-md-grid-cell" data-row="{r}" data-col="{col}"{style}>"#));
                match Check::of(text) {
                    Some(check) => {
                        let tick = if check == Check::Checked { " checked" } else { "" };
                        let off = if self.read_only { " disabled" } else { "" };
                        html.push_str(&format!(r#"<input type="checkbox" class="cm-md-grid-check"{tick}{off}>"#));
                        html.push_str(&format!(
                            r#"<div class="cm-md-grid-text cm-md-follows" contenteditable="{editable}" hidden></div>"#
                        ));
                    }
                    None => {
                        // Only what has Markdown in it is rendered, as `fillCell` has it.
                        let shown = if text.contains(['*', '_', '`', '$', '[', ']', '!', '~', '<', '&', '\\']) {
                            piece_html(text, self.items)
                        } else {
                            html_escape(text)
                        };
                        html.push_str(&format!(
                            r#"<div class="cm-md-grid-text cm-md-follows" contenteditable="{editable}">{shown}</div>"#
                        ));
                    }
                }
                if r == 0 {
                    html.push_str(
                        r#"<div class="cm-md-grid-resize" title="Drag to resize the column" aria-hidden="true"></div>"#,
                    );
                    html.push_str(
                        r#"<button type="button" class="cm-md-grid-menu-button" title="Column menu" aria-label="Column menu">▾</button>"#,
                    );
                }
                html.push_str(&format!("</{cell}>"));
            }
            html.push_str("</tr>");
        }
        html.push_str(if table.rows.len() > 1 { "</tbody>" } else { "</thead>" });
        html.push_str("</table></div>");
        html.push_str(r#"<button type="button" class="cm-md-grid-add cm-md-grid-add-col" title="Add a column" aria-label="Add a column">+</button>"#);
        html.push_str(
            r#"<button type="button" class="cm-md-grid-add cm-md-grid-add-row" title="Add a row" aria-label="Add a row">+</button>"#,
        );
        html.push_str("</div>");
        html
    }

    /// A list item's lines hang under their text (`editor.js`'s
    /// `hangingIndents`, which measures it; estimated here).
    fn hangs(&mut self) {
        for line in 0..self.lines.len() {
            if !self.listed[line] || self.unhung[line] {
                continue;
            }
            let range = self.lines[line].clone();
            let text = &self.source[range.clone()];
            let lead = list_lead(text);
            if lead.len == 0 || lead.len >= text.len() {
                continue;
            }
            // What shows before the text: the indent, the bullet (its
            // dot, 1ch) or number, or the task's box (13px and its 8px
            // margin), and the spaces after.
            let task = self.replaced.iter().any(|(r, html)| {
                r.start >= range.start
                    && r.start < range.start + lead.len
                    && html.as_deref().is_some_and(|h| h.contains("cm-md-check"))
            });
            let (em, px, ch) = match lead.marker {
                _ if task => (0.28 * lead.indent as f32, 21.0, 0.0),
                Some(Marker::Bullet) => (0.28 * (lead.indent + lead.after) as f32, 0.0, 1.0),
                Some(Marker::Number(len)) => (0.28 * (lead.indent + lead.after) as f32 + 0.55 * len as f32, 0.0, 0.0),
                None => (0.28 * lead.indent as f32, 0.0, 0.0),
            };
            self.line_classes[line].push("cm-md-hang");
            self.line_styles[line] = Some(format!("--hang: calc({em:.2}em + {px}px + {ch}ch)"));
        }
    }

    fn html(&self) -> String {
        let mut out = String::with_capacity(self.source.len() * 2 + 128);
        out.push_str(
            r#"<div class="cm-editor le-ssr"><div class="cm-scroller"><div class="cm-content cm-lineWrapping">"#,
        );
        let mut line = 0;
        while line < self.lines.len() {
            if let Some((_, last, html)) = self.blocks.iter().find(|(first, ..)| *first == line) {
                out.push_str(html);
                line = last + 1;
                continue;
            }
            self.line_html(&mut out, line);
            line += 1;
        }
        out.push_str("</div></div></div>");
        out
    }

    fn line_html(&self, out: &mut String, line: usize) {
        let range = self.lines[line].clone();
        out.push_str(r#"<div class="cm-line"#);
        for class in &self.line_classes[line] {
            out.push(' ');
            out.push_str(class);
        }
        out.push('"');
        if let Some(id) = &self.line_ids[line] {
            out.push_str(&format!(r#" id="{}""#, html_escape(id)));
        }
        if let Some(style) = &self.line_styles[line] {
            out.push_str(&format!(r#" style="{style}""#));
        }
        out.push('>');

        let marks: Vec<&(Range<usize>, &str)> =
            self.marks.iter().filter(|(r, _)| r.start < range.end && range.start < r.end).collect();
        let replaced: Vec<&(Range<usize>, Option<String>)> =
            self.replaced.iter().filter(|(r, _)| r.start >= range.start && r.end <= range.end).collect();
        let mut cuts = vec![range.start, range.end];
        for (r, _) in &marks {
            cuts.extend([r.start.max(range.start), r.end.min(range.end)]);
        }
        for (r, _) in &replaced {
            cuts.extend([r.start, r.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();

        let mut shown = false;
        for piece in cuts.windows(2) {
            let (from, to) = (piece[0], piece[1]);
            if let Some((r, html)) = replaced.iter().find(|(r, _)| r.start <= from && from < r.end) {
                if r.start == from
                    && let Some(html) = html
                {
                    out.push_str(html);
                    shown = true;
                }
                continue;
            }
            let text = &self.source[from..to];
            if text.is_empty() {
                continue;
            }
            shown = true;
            let mut classes: Vec<&str> = Vec::new();
            for (r, class) in &marks {
                if r.start <= from && to <= r.end && !classes.contains(class) {
                    classes.push(class);
                }
            }
            if classes.is_empty() {
                out.push_str(&html_escape(text));
            } else {
                out.push_str(&format!(r#"<span class="{}">{}</span>"#, classes.join(" "), html_escape(text)));
            }
        }
        // An empty line still takes its height, as CodeMirror has it.
        if !shown {
            out.push_str("<br>");
        }
        out.push_str("</div>");
    }
}

/// Where a line ends, a `\r` before its break left out.
fn trim_cr(source: &str, start: usize, end: usize) -> usize {
    if end > start && source.as_bytes()[end - 1] == b'\r' { end - 1 } else { end }
}

/// In `[text](…)`, where the `]` closing the text is.
fn closing_bracket(link: &str) -> Option<usize> {
    let bytes = link.as_bytes();
    let mut depth = 0usize;
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'[' => depth += 1,
            b']' if depth == 0 => return Some(at),
            b']' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    None
}

/// `[[…]]`s in `text`, each where it starts and what's between the
/// brackets: not empty, on one line.
fn wiki_links_in(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("[[").map(|at| at + from) {
        let Some(close) = text[open + 2..].find("]]").map(|at| at + open + 2) else { break };
        let inner = &text[open + 2..close];
        if inner.trim().is_empty() || inner.contains('\n') || inner.contains("[[") {
            from = open + 1;
            continue;
        }
        found.push((open, inner));
        from = close + 2;
    }
    found
}

enum Marker {
    Bullet,
    /// A number and its `.` or `)`, so many characters.
    Number(usize),
}

/// What's before a list line's text: `editor.js`'s `LIST_LEAD`.
struct Lead {
    len: usize,
    indent: usize,
    marker: Option<Marker>,
    /// Spaces after the marker (and task box).
    after: usize,
}

fn list_lead(text: &str) -> Lead {
    let bytes = text.as_bytes();
    let blank = |b: u8| b == b' ' || b == b'\t';
    let indent = bytes.iter().take_while(|b| blank(**b)).count();
    let plain = Lead { len: indent, indent, marker: None, after: 0 };
    let mut at = indent;
    let marker = match bytes.get(at) {
        Some(b'-' | b'*' | b'+') => {
            at += 1;
            Marker::Bullet
        }
        _ => {
            let digits = bytes[at..].iter().take_while(|b| b.is_ascii_digit()).count();
            if !(1..=9).contains(&digits) || !matches!(bytes.get(at + digits), Some(b'.' | b')')) {
                return plain;
            }
            at += digits + 1;
            Marker::Number(digits + 1)
        }
    };
    // A task's `[ ]`, after at least one space.
    let spaces = bytes[at..].iter().take_while(|b| blank(**b)).count();
    if spaces > 0
        && bytes.get(at + spaces) == Some(&b'[')
        && matches!(bytes.get(at + spaces + 1), Some(b' ' | b'x' | b'X'))
        && bytes.get(at + spaces + 2) == Some(&b']')
    {
        at += spaces + 3;
    }
    let after = bytes[at..].iter().take_while(|b| blank(**b)).count();
    if after == 0 && at < bytes.len() {
        return plain;
    }
    Lead { len: at + after, indent, marker: Some(marker), after }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(html: &str) -> Vec<&str> {
        let inner = html
            .strip_prefix(
                r#"<div class="cm-editor le-ssr"><div class="cm-scroller"><div class="cm-content cm-lineWrapping">"#,
            )
            .and_then(|rest| rest.strip_suffix("</div></div></div>"))
            .expect("wrapped");
        inner.split_inclusive("</div>").collect()
    }

    fn look(source: &str) -> String {
        editor_html(source, None, None, true)
    }

    #[test]
    fn each_line_is_a_line_and_an_empty_one_keeps_its_height() {
        assert_eq!(
            lines(&look("one\n\ntwo")),
            [
                r#"<div class="cm-line">one</div>"#,
                r#"<div class="cm-line"><br></div>"#,
                r#"<div class="cm-line">two</div>"#
            ]
        );
    }

    #[test]
    fn headings_mark_their_line_and_hide_their_hashes() {
        assert_eq!(lines(&look("## Title ##")), [r#"<div class="cm-line cm-md-h cm-md-h2">Title </div>"#]);
        assert_eq!(
            lines(&look("Title\n===")),
            [
                r#"<div class="cm-line cm-md-h cm-md-h1">Title</div>"#,
                r#"<div class="cm-line cm-md-h cm-md-h1"><span class="cm-md-mark">===</span></div>"#
            ]
        );
    }

    #[test]
    fn inline_marks_show_without_their_markdown() {
        assert_eq!(
            lines(&look("a **b** _c_ `d` ~~e~~")),
            [concat!(
                r#"<div class="cm-line">a <span class="cm-md-strong">b</span> <span class="cm-md-em">c</span> "#,
                r#"<span class="cm-md-code">d</span> <span class="cm-md-strike">e</span></div>"#
            )]
        );
    }

    #[test]
    fn links_show_their_words_and_addresses_are_links() {
        assert_eq!(
            lines(&look("[site](https://a.io \"t\") and https://b.io")),
            [concat!(
                r#"<div class="cm-line"><span class="cm-md-link cm-md-live">site</span> and "#,
                r#"<span class="cm-md-link cm-md-live">https://b.io</span></div>"#
            )]
        );
        // Nothing inside a link is looked at, as in the editor.
        assert!(look("[**a**](https://a.io)").contains(r#"<span class="cm-md-link cm-md-live">**a**</span>"#));
    }

    #[test]
    fn wiki_links_link_to_pages_or_say_none_is_there() {
        let pages = [("home".to_owned(), "/w/x/1".to_owned())];
        let html = editor_html("See [[Home|the start]] and [[Nope]].", Some(&pages), None, true);
        assert_eq!(
            lines(&html),
            [concat!(
                r#"<div class="cm-line">See <span class="cm-md-link cm-md-live">the start</span> and "#,
                r#"<span class="cm-md-missing">Nope</span>.</div>"#
            )]
        );
        // Outside a wiki, just text.
        assert!(look("[[Home]]").contains("[[Home]]"));
        // Its headings have their anchors.
        let html = editor_html("# One\n\n## Two", Some(&pages), None, true);
        assert!(html.contains(r#"<div class="cm-line cm-md-h cm-md-h1" id="h-one">One</div>"#), "{html}");
        assert!(html.contains(r#"id="h-two">Two</div>"#), "{html}");
    }

    #[test]
    fn lists_show_bullets_numbers_and_boxes() {
        assert_eq!(
            lines(&look("- one\n1. two\n- [x] done")),
            [
                r#"<div class="cm-line cm-md-hang" style="--hang: calc(0.28em + 0px + 1ch)"><span class="cm-md-bullet">•</span> one</div>"#,
                r#"<div class="cm-line cm-md-hang" style="--hang: calc(1.38em + 0px + 0ch)"><span class="cm-md-listmark">1.</span> two</div>"#,
                concat!(
                    r#"<div class="cm-line cm-md-hang" style="--hang: calc(0.00em + 21px + 0ch)">"#,
                    r#"<input type="checkbox" class="cm-md-check" checked aria-label="Done"><span class="cm-md-done">done</span></div>"#
                ),
            ]
        );
    }

    #[test]
    fn quotes_hide_their_marks() {
        assert_eq!(lines(&look("> said")), [r#"<div class="cm-line cm-md-quote">said</div>"#]);
    }

    #[test]
    fn code_blocks_mark_their_lines_and_dim_their_fences() {
        assert_eq!(
            lines(&look("```rust\nlet a = 1;\n```")),
            [
                r#"<div class="cm-line cm-md-codeblock"><span class="cm-md-mark">```rust</span></div>"#,
                r#"<div class="cm-line cm-md-codeblock">let a = 1;</div>"#,
                r#"<div class="cm-line cm-md-codeblock"><span class="cm-md-mark">```</span></div>"#,
            ]
        );
        // Markdown in code is code.
        assert!(look("```\n**a** [[b]]\n```").contains("**a** [[b]]"));
    }

    #[test]
    fn rules_and_tables_are_the_editor_s_widgets() {
        assert_eq!(lines(&look("---")), [r#"<div class="cm-line"><span class="cm-md-rule"></span></div>"#]);
        let html = look("| a | b |\n| --- | :---: |\n| [x] | *c* |");
        assert!(html.contains(r#"<div class="cm-md-grid-wrap cm-md-grid-readonly">"#), "{html}");
        assert!(html.contains(r#"<input type="checkbox" class="cm-md-grid-check" checked disabled>"#), "{html}");
        assert!(html.contains(r#"style="text-align: center;""#), "{html}");
        assert!(html.contains("<em>c</em>"), "{html}");
        assert!(!html.contains(r#"class="cm-line"#), "{html}");
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(lines(&look("<b>&")), [r#"<div class="cm-line">&lt;b&gt;&amp;</div>"#]);
    }

    #[test]
    fn list_leads_read_as_the_editor_reads_them() {
        assert_eq!(list_lead("  - [ ] x").len, 8);
        assert_eq!(list_lead("12. x").len, 4);
        assert_eq!(list_lead("    more").len, 4);
        assert_eq!(list_lead("-x").len, 0);
    }
}
