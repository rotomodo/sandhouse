//! A page's Markdown as a Typst document.
//!
//! Read with the same parser and options as on screen
//! (`models::wiki::MARKDOWN`), and made safe the same way
//! (`ui::components::markdown`): raw HTML shows as text, links keep only
//! web and mail addresses, `[[links]]` go where the wiki's table says.
//!
//! Anyone on a board writes the Markdown, so none of it reaches Typst as
//! markup: every piece of text goes in as a string (`#"…";`), every
//! address and attribute too, and the structure around them is ours.
//! Equations go through `math`, which builds its Typst the same way.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use models::{
    item::ItemRef,
    pdf::{EquationBox, PdfRequest},
    wiki::{self, Piece},
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};

use crate::math;

/// The Typst for a page, and where in it each equation and picture is, by
/// number in the order they come: if Typst fails on one, `render` turns
/// that one off (`off`) and tries again.
pub struct Document {
    pub source: String,
    pub pieces: Vec<Range<usize>>,
    /// The pieces that are equations placed from LaTeX's PDF
    /// (`PdfRequest::equations`, at `/equations.pdf`), and their pages.
    pub placed: HashMap<usize, u32>,
}

/// The `https://` pictures `body` shows, each once, in order.
pub fn picture_urls(body: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for event in Parser::new_ext(body, wiki::MARKDOWN) {
        if let Event::Start(Tag::Image { dest_url, .. }) = event
            && scheme(&dest_url).as_deref() == Some("https")
            && !urls.iter().any(|url| *url == *dest_url)
        {
            urls.push(dest_url.into_string());
        }
    }
    urls
}

/// The page as a Typst document. `pictures` has the file number of each
/// picture that was fetched, by address; the others show as their alt
/// text, as do pieces in `off`, and equations there show as their LaTeX.
pub fn document(request: &PdfRequest, pictures: &HashMap<String, usize>, off: &HashSet<usize>) -> Document {
    let mut out = String::from(PREAMBLE);
    out.push_str(&format!("#set document(title: {})\n", string(&request.title)));
    out.push_str(&format!("#block(below: 0.5em, text(size: 1.9em, weight: \"bold\", {}))\n", string(&request.title)));
    if !request.byline.is_empty() {
        out.push_str(&format!("#text(size: 0.9em, fill: luma(110), {})\n", string(&request.byline)));
    }
    out.push_str("#v(1.4em)\n\n");

    let set =
        request.equations.iter().flat_map(|set| &set.boxes).map(|set| ((set.display, set.tex.as_str()), set)).collect();
    let mut writer = Writer {
        out,
        request,
        pictures,
        off,
        pieces: Vec::new(),
        set,
        placed: HashMap::new(),
        text: String::new(),
        code: None,
        picture: None,
        links: Vec::new(),
        cell: None,
        lists: 0,
        task_lists: HashSet::new(),
    };
    // An embed of another thing (`![…](item:…)`) prints as a link to it, as
    // the screen shows one that isn't on a line of its own. (Images don't
    // nest, so the next picture end is its end.)
    let mut in_embed = false;
    let mut events = Vec::new();
    for event in Parser::new_ext(&request.body, wiki::MARKDOWN) {
        events.push(match event {
            Event::Start(Tag::Image { link_type, dest_url, title, id }) if ItemRef::parse(&dest_url).is_some() => {
                in_embed = true;
                Event::Start(Tag::Link { link_type, dest_url, title, id })
            }
            Event::End(TagEnd::Image) if in_embed => {
                in_embed = false;
                Event::End(TagEnd::Link)
            }
            event => event,
        });
    }
    writer.task_lists = task_lists(&events);
    for event in events {
        writer.event(event);
    }
    writer.flush();
    Document { source: writer.out, pieces: writer.pieces, placed: writer.placed }
}

/// How every page looks: A4, Libertinus for the text, New Computer Modern
/// for equations (Typst's default), DejaVu Sans Mono for code, all bundled
/// with Typst (`typst-assets`), and Noto Emoji for emoji (`render::FONTS`).
/// `check` draws a task's or a table's box.
const PREAMBLE: &str = r##"#set page(paper: "a4", margin: (x: 20mm, y: 22mm), numbering: "1 / 1")
#set text(font: ("Libertinus Serif", "DejaVu Sans Mono", "Noto Emoji"), size: 11pt, lang: "en")
#set par(leading: 0.65em, spacing: 1.1em)
#show heading: set text(weight: "semibold")
#show heading: set block(above: 1.5em, below: 0.8em)
#show heading.where(level: 1): set text(size: 1.5em)
#show heading.where(level: 2): set text(size: 1.3em)
#show heading.where(level: 3): set text(size: 1.15em)
#show raw: set text(font: "DejaVu Sans Mono", size: 0.85em)
#show raw.where(block: true): block.with(width: 100%, fill: luma(246), inset: 9pt, radius: 3pt)
#show link: set text(fill: rgb("#1d4ed8"))
#show quote.where(block: true): it => block(stroke: (left: 2pt + luma(200)), inset: (left: 12pt, y: 3pt), it.body)
#set table(stroke: 0.5pt + luma(190), inset: 6pt)
#show table.cell.where(y: 0): strong
#show figure: set block(breakable: true)
#let check(on) = box(width: 0.85em, height: 0.85em, baseline: 0.12em, stroke: 0.6pt + luma(90), radius: 1.5pt,
  if on { place(center + horizon, text(font: "DejaVu Sans Mono", size: 0.8em, "✓")) })
"##;

/// The text's size and the width between the margins (A4 less 2 × 20mm),
/// in points, as `PREAMBLE` sets them.
const TEXT_SIZE: f64 = 11.0;
const TEXT_WIDTH: f64 = 481.9;

/// What a link to something no longer visible says, as on screen.
const NOT_VISIBLE: &str = "No longer visible";

struct Writer<'a> {
    out: String,
    request: &'a PdfRequest,
    pictures: &'a HashMap<String, usize>,
    off: &'a HashSet<usize>,
    pieces: Vec<Range<usize>>,
    /// The equations LaTeX set (`PdfRequest::equations`), by whether
    /// they're on their own and their LaTeX.
    set: HashMap<(bool, &'a str), &'a EquationBox>,
    /// Which pieces are placed from `set`, and from which page.
    placed: HashMap<usize, u32>,
    /// Text not written yet: the parser splits it at brackets, and
    /// `[[links]]` need it whole.
    text: String,
    /// Inside a code block: its language and text so far.
    code: Option<(String, String)>,
    /// Inside a picture: its address and alt text so far.
    picture: Option<(String, String)>,
    /// For each link we're inside, whether it was written as one (an
    /// unsafe or relative address only keeps its text), and for a link to
    /// another thing, where its text starts in `out` and what to write if
    /// it has none (its title).
    links: Vec<(bool, Option<(usize, String)>)>,
    /// Inside a table cell: where it starts in `out`, its text, and
    /// whether it's only text (so `[ ]` and `[x]` make a box).
    cell: Option<(usize, String, bool)>,
    /// Lists started so far, and which (by that count) are all tasks.
    lists: usize,
    task_lists: HashSet<usize>,
}

impl Writer<'_> {
    fn event(&mut self, event: Event<'_>) {
        if let Some((_, code)) = &mut self.code {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => self.end_code(),
                _ => {}
            }
            return;
        }
        if let Some((_, alt)) = &mut self.picture {
            match event {
                Event::Text(text) | Event::Code(text) | Event::InlineMath(text) | Event::DisplayMath(text) => {
                    alt.push_str(&text);
                }
                Event::End(TagEnd::Image) => self.end_picture(),
                _ => {}
            }
            return;
        }
        if let Some((_, text, plain)) = &mut self.cell {
            match &event {
                Event::Text(piece) => text.push_str(piece),
                Event::End(TagEnd::TableCell) => {}
                _ => *plain = false,
            }
        }
        match event {
            // A `<br>` (a table cell's line break) breaks the line, as on
            // screen; other raw HTML shows as text.
            Event::InlineHtml(raw) if models::wiki::is_line_break(&raw) => {
                self.flush();
                self.write("#linebreak();");
                return;
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.text.push_str(&text);
                return;
            }
            _ => self.flush(),
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Code(code) => self.write(&format!("#raw({});", string(&code))),
            Event::InlineMath(tex) => self.equation(&tex, false),
            Event::DisplayMath(tex) => self.equation(&tex, true),
            Event::SoftBreak => self.write(" "),
            Event::HardBreak => self.write("#linebreak();"),
            Event::Rule => self.write("#line(length: 100%, stroke: 0.5pt + luma(190));\n\n"),
            Event::TaskListMarker(done) => self.write(&format!("#check({done}); ")),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => self.write(&format!("#heading(level: {})[", level as u8)),
            Tag::BlockQuote(_) => self.write("#quote(block: true)["),
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(kind) => {
                // A list of tasks shows just their boxes, as on screen.
                let tasks = if self.task_lists.contains(&self.lists) { "marker: [], body-indent: 0pt, " } else { "" };
                self.lists += 1;
                match kind {
                    Some(start) => self.write(&format!("#enum(start: {start}, {tasks}")),
                    None => self.write(&format!("#list({tasks}")),
                }
            }
            Tag::Item => self.write("["),
            Tag::Table(alignments) => {
                let align: Vec<&str> = alignments
                    .iter()
                    .map(|align| match align {
                        Alignment::Center => "center",
                        Alignment::Right => "right",
                        Alignment::Left | Alignment::None => "left",
                    })
                    .collect();
                self.write(&format!("#table(columns: {}, align: ({},), ", align.len().max(1), align.join(", ")));
            }
            Tag::TableHead => self.write("table.header("),
            Tag::TableCell => {
                self.write("[");
                self.cell = Some((self.out.len(), String::new(), true));
            }
            Tag::Emphasis => self.write("#emph["),
            Tag::Strong => self.write("#strong["),
            Tag::Strikethrough => self.write("#strike["),
            Tag::Link { dest_url, .. } if ItemRef::parse(&dest_url).is_some() => {
                let found = self.request.item_links.iter().find(|link| *link.href == *dest_url);
                match found.and_then(|link| link.target.clone()) {
                    Some((_, url)) => self.write(&format!("#link({})[", string(&url))),
                    // Gone or no longer visible: greyed, as on screen.
                    None => self.write("#text(fill: luma(120))["),
                }
                let fallback =
                    found.and_then(|link| link.target.clone()).map_or(NOT_VISIBLE.to_owned(), |(title, _)| title);
                self.links.push((true, Some((self.out.len(), fallback))));
            }
            Tag::Link { link_type, dest_url, .. } => {
                let href =
                    if link_type == LinkType::Email { format!("mailto:{dest_url}") } else { self.href(&dest_url) };
                let linked = !href.is_empty();
                if linked {
                    self.write(&format!("#link({})[", string(&href)));
                }
                self.links.push((linked, None));
            }
            Tag::Image { dest_url, .. } => self.picture = Some((dest_url.into_string(), String::new())),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.write("\n\n"),
            TagEnd::Heading(_) | TagEnd::BlockQuote(_) => self.close("];\n\n"),
            TagEnd::List(_) => self.close(");\n\n"),
            TagEnd::Item => self.close("], "),
            TagEnd::Table => self.close(");\n\n"),
            TagEnd::TableHead => self.close("), "),
            TagEnd::TableCell => {
                if let Some((start, text, plain)) = self.cell.take()
                    && plain
                    && let Some(done) = check(&text)
                {
                    self.out.truncate(start);
                    self.write(&format!("#check({done});"));
                }
                self.close("], ");
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => self.close("];"),
            TagEnd::Link => {
                let Some((linked, fallback)) = self.links.pop() else { return };
                // A link to another thing with no text of its own shows its
                // title.
                if let Some((start, text)) = fallback
                    && self.out.len() == start
                {
                    self.write(&format!("#{};", string(&text)));
                }
                if linked {
                    self.close("];");
                }
            }
            _ => {}
        }
    }

    fn write(&mut self, typst: &str) {
        self.out.push_str(typst);
    }

    /// Ends a block or call: no trailing space inside it.
    fn close(&mut self, typst: &str) {
        let kept = self.out.trim_end().len();
        self.out.truncate(kept);
        self.out.push_str(typst);
    }

    /// Writes the text held back, its `[[links]]` made links on a wiki page
    /// (not inside another link).
    fn flush(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        let links = match &self.request.wiki_links {
            Some(links) if self.links.is_empty() => links,
            _ => {
                self.write(&format!("#{};", string(&text)));
                return;
            }
        };
        let mut typst = String::new();
        for piece in wiki::split_links(&text) {
            match piece {
                Piece::Text(text) => typst.push_str(&format!("#{};", string(text))),
                Piece::Link { target, label } => {
                    let key = wiki::title_key(target);
                    match links.iter().find(|(title, _)| *title == key) {
                        Some((_, href)) => {
                            typst.push_str(&format!("#link({}, {});", string(href), string(label)));
                        }
                        // No page by that title: its text, greyed, as on screen.
                        None => typst.push_str(&format!("#text(fill: luma(120), {});", string(label))),
                    }
                }
            }
        }
        self.write(&typst);
    }

    fn end_code(&mut self) {
        let Some((lang, code)) = self.code.take() else { return };
        let code = code.strip_suffix('\n').unwrap_or(&code);
        let lang = if lang.is_empty() { String::new() } else { format!("lang: {}, ", string(&lang)) };
        self.write(&format!("#raw(block: true, {lang}{});\n\n", string(code)));
    }

    fn end_picture(&mut self) {
        let Some((url, alt)) = self.picture.take() else { return };
        // Its name, never where it's kept.
        let alt = models::files::picture_alt(&alt);
        let piece = self.pieces.len();
        let start = self.out.len();
        match self.pictures.get(&url) {
            Some(file) if !self.off.contains(&piece) => {
                self.write(&format!("#box(image({}, alt: {}));", string(&format!("/pictures/{file}")), string(&alt)));
            }
            // Not fetched (or not from `https://`), or Typst couldn't read it.
            _ => {
                let label =
                    if alt.trim().is_empty() { "[Picture]".to_owned() } else { format!("[Picture: {}]", alt.trim()) };
                let label = format!("text(fill: luma(110), style: \"italic\", {})", string(&label));
                if scheme(&url).as_deref() == Some("https") {
                    self.write(&format!("#link({}, {label});", string(&url)));
                } else {
                    self.write(&format!("#{label};"));
                }
            }
        }
        self.pieces.push(start..self.out.len());
    }

    fn equation(&mut self, tex: &str, display: bool) {
        let piece = self.pieces.len();
        let start = self.out.len();
        if !self.off.contains(&piece)
            && let Some(set) = self.set.get(&(display, tex)).copied()
        {
            self.place(set);
            self.placed.insert(piece, set.page);
            self.pieces.push(start..self.out.len());
            return;
        }
        let typst = if self.off.contains(&piece) { None } else { math::to_typst(tex) };
        match (typst, display) {
            (Some(typst), false) => self.write(&format!("${}$", typst.trim())),
            (Some(typst), true) => self.write(&format!("$ {} $", typst.trim())),
            // As on screen: an equation that doesn't read shows its LaTeX.
            (None, false) => self.write(&format!("#raw({});", string(&format!("${tex}$")))),
            (None, true) => self.write(&format!("#raw(block: true, {});", string(&format!("$${tex}$$")))),
        }
        self.pieces.push(start..self.out.len());
    }

    /// An equation as LaTeX set it: its page of `/equations.pdf`, at its
    /// size in ems of the text around it (11pt, as LaTeX set it), so it
    /// grows with a heading's. One in a line sits on the line by its depth;
    /// one on its own is centred, and no wider than the page.
    fn place(&mut self, set: &EquationBox) {
        let em = |points: f64| format!("{:.4}em", points / TEXT_SIZE);
        let image = |width: String| {
            format!("image(\"/equations.pdf\", page: {}, width: {width}, alt: {})", set.page.max(1), string(&set.tex))
        };
        if set.display {
            let width = if set.width > TEXT_WIDTH { "100%".to_owned() } else { em(set.width) };
            self.write(&format!("#align(center, {});", image(width)));
        } else {
            self.write(&format!("#box(baseline: {}, {});", em(set.depth), image(em(set.width))));
        }
    }

    /// Where a link goes in the file: web and mail addresses as they are,
    /// addresses on the site made whole; anything else (`javascript:`,
    /// `#…`, relative) nowhere, so empty.
    fn href(&self, url: &str) -> String {
        match scheme(url).as_deref() {
            Some("http" | "https" | "mailto") => url.to_owned(),
            Some(_) => String::new(),
            None if url.starts_with('/') && !url.starts_with("//") => format!("{}{url}", self.request.site),
            None => String::new(),
        }
    }
}

/// The lists (by the order they start in) whose every item is a task.
fn task_lists(events: &[Event<'_>]) -> HashSet<usize> {
    let mut found = HashSet::new();
    // For each list we're in: its number, its items, and its tasks.
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    let mut lists = 0;
    for event in events {
        match event {
            Event::Start(Tag::List(_)) => {
                open.push((lists, 0, 0));
                lists += 1;
            }
            Event::Start(Tag::Item) => {
                if let Some(list) = open.last_mut() {
                    list.1 += 1;
                }
            }
            Event::TaskListMarker(_) => {
                if let Some(list) = open.last_mut() {
                    list.2 += 1;
                }
            }
            Event::End(TagEnd::List(_)) => {
                if let Some((list, items, tasks)) = open.pop()
                    && items > 0
                    && items == tasks
                {
                    found.insert(list);
                }
            }
            _ => {}
        }
    }
    found
}

/// A table cell that's just `[ ]` or `[x]`: whether it's ticked
/// (`ui::components::editor::table::Check`).
fn check(cell: &str) -> Option<bool> {
    match cell.trim() {
        "[ ]" => Some(false),
        "[x]" | "[X]" => Some(true),
        _ => None,
    }
}

/// `text` as a Typst string literal: whatever it holds stays text.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The URL's scheme, lowercased, if it has one, read as browsers do
/// (`ui::components::markdown::scheme`).
fn scheme(url: &str) -> Option<String> {
    let end = url.find([':', '/', '?', '#'])?;
    if !url[end..].starts_with(':') {
        return None;
    }
    let scheme: String = url[..end].chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    Some(scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::pdf::PdfItemLink;

    fn request(body: &str) -> PdfRequest {
        PdfRequest {
            title: "Notes".into(),
            byline: "Edited today".into(),
            body: body.into(),
            wiki_links: None,
            site: "https://sandhouse.app".into(),
            item_links: Vec::new(),
            equations: None,
            uploads: Vec::new(),
        }
    }

    fn typst(request: &PdfRequest) -> String {
        document(request, &HashMap::new(), &HashSet::new()).source
    }

    #[test]
    fn text_goes_in_as_strings() {
        let out = typst(&request("Hi #read(\"x\") *there* `code` \\\"quoted\""));
        assert!(out.contains(r##"#"Hi #read(\"x\") ";"##), "{out}");
        assert!(out.contains(r##"#emph[#"there";];"##), "{out}");
        assert!(out.contains(r##"#raw("code");"##), "{out}");
    }

    #[test]
    fn links_to_other_things_show_their_title_or_that_theyre_gone() {
        let (plan, gone) =
            ("item:page/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f", "item:diagram/1b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f");
        let mut req = request(&format!("[]({plan}) and [the plan]({plan}) and []({gone}) and [](item:page/nope)"));
        req.item_links = vec![
            PdfItemLink {
                href: plan.into(),
                target: Some(("Launch \"plan\"".into(), "https://sandhouse.app/boards/1/pages/2".into())),
            },
            PdfItemLink { href: gone.into(), target: None },
        ];
        let out = typst(&req);
        assert!(out.contains(r#"#link("https://sandhouse.app/boards/1/pages/2")[#"Launch \"plan\"";]"#), "{out}");
        assert!(out.contains(r#"#link("https://sandhouse.app/boards/1/pages/2")[#"the plan";]"#), "{out}");
        assert!(out.contains(r#"#text(fill: luma(120))[#"No longer visible";]"#), "{out}");
        // Not an item address after all: like any other link it can't follow.
        assert_eq!(out.matches("#link(").count(), 2, "{out}");
        assert!(!out.contains("item:"), "{out}");
    }

    #[test]
    fn embeds_print_as_links() {
        let map = "item:diagram/2b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        let mut req = request(&format!("![]({map})\n\n![the map]({map})"));
        req.item_links = vec![PdfItemLink { href: map.into(), target: Some(("Map".into(), "https://x/m".into())) }];
        let out = typst(&req);
        assert!(out.contains(r#"#link("https://x/m")[#"Map";]"#), "{out}");
        assert!(out.contains(r#"#link("https://x/m")[#"the map";]"#), "{out}");
        assert!(!out.contains("item:"), "{out}");
    }

    #[test]
    fn links_keep_safe_addresses_only() {
        let out = typst(&request("[a](https://x.org) [b](javascript:alert(1)) [c](/boards/1) [d](#top)"));
        assert!(out.contains(r#"#link("https://x.org")"#), "{out}");
        assert!(out.contains(r#"#link("https://sandhouse.app/boards/1")"#), "{out}");
        assert!(!out.contains("javascript"), "{out}");
        assert_eq!(out.matches("#link(").count(), 2, "{out}");
    }

    #[test]
    fn wiki_links_go_where_the_table_says() {
        let mut request = request("See [[Home|the start]] and [[Nowhere]]. `[[Home]]`");
        request.wiki_links = Some(vec![("home".into(), "https://sandhouse.app/w/1/2".into())]);
        let out = typst(&request);
        assert!(out.contains(r#"#link("https://sandhouse.app/w/1/2", "the start");"#), "{out}");
        assert!(out.contains(r#"#text(fill: luma(120), "Nowhere");"#), "{out}");
        assert!(out.contains(r#"#raw("[[Home]]");"#), "{out}");
    }

    #[test]
    fn pictures_not_fetched_show_their_alt_text() {
        let request = request("![a cat](https://x.org/cat.png) ![](javascript:x)");
        assert_eq!(picture_urls(&request.body), vec!["https://x.org/cat.png".to_owned()]);
        let out = typst(&request);
        assert!(out.contains("[Picture: a cat]"), "{out}");
        let fetched = HashMap::from([("https://x.org/cat.png".to_owned(), 0)]);
        let out = document(&request, &fetched, &HashSet::new()).source;
        assert!(out.contains(r#"#box(image("/pictures/0", alt: "a cat"));"#), "{out}");
        // Turned off after Typst couldn't read it.
        let out = document(&request, &fetched, &HashSet::from([0])).source;
        assert!(out.contains("[Picture: a cat]"), "{out}");
    }

    #[test]
    fn lists_of_tasks_show_just_their_boxes() {
        let out = typst(&request("- [ ] one\n- [x] two\n\nThen:\n\n- [ ] task\n- plain\n  - [x] nested"));
        assert_eq!(out.matches("#list(marker: [], body-indent: 0pt, ").count(), 2, "{out}");
        assert!(out.contains("#list([#check(false);"), "{out}");
    }

    #[test]
    fn tables_and_their_checkboxes() {
        let out = typst(&request("| Done | Task |\n|:---:|---|\n| [x] | Ship |\n| [ ] | *Test* |"));
        assert!(out.contains("#table(columns: 2, align: (center, left,), table.header("), "{out}");
        assert!(out.contains("[#check(true);]"), "{out}");
        assert!(out.contains("[#check(false);]"), "{out}");
    }

    #[test]
    fn line_breaks_in_cells_break_and_other_html_is_text() {
        let out = typst(&request("| Steps |\n| --- |\n| one<br>two<BR />three |\n| <b>bold</b> |"));
        assert!(out.contains(r#"[#"one";#linebreak();#"two";#linebreak();#"three";]"#), "{out}");
        assert!(!out.contains("<br"), "{out}");
        assert!(out.contains("<b>"), "{out}");
    }

    #[test]
    fn equations_that_dont_read_show_their_latex() {
        let out = typst(&request("$x^2$ and $\\frac{$"));
        assert!(out.contains("$attach("), "{out}");
        let doc = document(&request("$x^2$"), &HashMap::new(), &HashSet::from([0]));
        assert!(doc.source.contains(r#"#raw("$x^2$");"#), "{}", doc.source);
        assert_eq!(doc.pieces.len(), 1);
    }

    #[test]
    fn equations_latex_set_are_placed() {
        let mut req = request("# Big $a$\n\n$a$ and $b$\n\n$$\\argmin_x$$\n\n$$wide$$");
        let set = |tex: &str, display, page, width| EquationBox {
            tex: tex.into(),
            display,
            page,
            width,
            height: 7.0,
            depth: 2.2,
        };
        req.equations = Some(models::pdf::SetEquations {
            pdf: String::new(),
            boxes: vec![set("a", false, 1, 5.5), set("\\argmin_x", true, 2, 30.0), set("wide", true, 3, 600.0)],
        });
        let doc = document(&req, &HashMap::new(), &HashSet::new());
        let out = &doc.source;
        // Both `$a$`s, from the one page; `$b$` isn't there, so it's Typst's.
        assert_eq!(
            out.matches(r#"#box(baseline: 0.2000em, image("/equations.pdf", page: 1, width: 0.5000em, alt: "a"));"#)
                .count(),
            2,
            "{out}"
        );
        assert!(out.contains("$b$"), "{out}");
        assert!(
            out.contains(r#"#align(center, image("/equations.pdf", page: 2, width: 2.7273em, alt: "\\argmin_x"));"#),
            "{out}"
        );
        assert!(
            out.contains(r#"#align(center, image("/equations.pdf", page: 3, width: 100%, alt: "wide"));"#),
            "{out}"
        );
        assert_eq!(doc.placed, HashMap::from([(0, 1), (1, 1), (3, 2), (4, 3)]));
        // One turned off shows its LaTeX, as before.
        let doc = document(&req, &HashMap::new(), &HashSet::from([1]));
        assert!(!doc.placed.contains_key(&1) && doc.placed.contains_key(&0));
    }
}
