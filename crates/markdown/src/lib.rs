//! Markdown to HTML, the one renderer the server, PDF export's neighbours
//! and the app share for text shown as HTML (chat, comments, cards, the
//! help centre, pages rendered on the server), and that the editor calls
//! directly in the browser and the apps (`crates/editor-core`, the same
//! code as wasm) for its pieces: pictures, links to other things, tables.
//! No Dioxus here: `ui::components::markdown` draws it.
//!
//! Board pages and work item descriptions: Anyone on a board can write it and everyone on it reads
//! it, so it's made safe to inject first: raw HTML shows as text, and links
//! and images only keep addresses that can't run script.
//!
//! Wiki pages render with a little more (`WikiMarkdown`): ids on headings,
//! for the "On this page" list, and `[[Page title]]` links to the wiki's
//! other pages (see `models::wiki`).
//!
//! Links to other things on boards (`[](item:page/<id>)`, `models::item`)
//! show what `ItemLinks` says, as looked up for whoever's reading
//! (`item_links::LinkSource`, through context): the target's title or the
//! link's own words, linked, or "No longer visible". No `item:` address
//! is ever left in the HTML. An embed (`![](item:…)`) alone on a line of
//! its own at the top level shows the thing in place: the HTML gets a
//! marker there (`EMBED_MARK`), and the components below draw an `Embed`
//! (`ui::components::embed`) where it is. Elsewhere, or past `MAX_EMBEDS`, an
//! embed is a link.
//!
//! Equations (`$…$`, `$$…$$`) render as MathML (`math`). A table cell
//! that's just `[ ]` or `[x]` is a checkbox (`table::Check`),
//! read only here (the editor's grid has its own, to tick). The one bit
//! of raw HTML let through is `<br>`, a line break in a table's cell. A
//! table whose `---` row gives column widths (`table::widths_in`)
//! gets a `<colgroup>` setting them.
//!
//! Chat messages render with `to_chat_html`: the same, but each line break
//! kept, bare web addresses made links, links opening in a new tab with
//! their site's icon before them (`LinkIcon`'s, from `backend::link_icons`),
//! and @mentions of the board's members marked out.
//! A picture in a message is a link to it: chat never loads one from
//! another site.
//!
//! Pages shown through the editor are sent by the server as the editor
//! draws them (`editor_html`), so nothing moves when it takes over.
//!
//! Code blocks come out as `<pre><code class="language-…">`; in the
//! browser, `ui::components::markdown::start_markdown` then highlights
//! them and draws Mermaid diagrams (`crates/ui/js/src/markdown/reader.js`).

mod editor;
#[cfg(feature = "mathml")]
pub mod math;
pub mod table;

pub use editor::editor_html;

use pulldown_cmark::{CowStr, Event, LinkType, Parser, Tag, TagEnd, html as cmark_html};

use models::{
    channel::{bare_urls, mentions_in},
    item::{ItemRef, MAX_EMBEDS},
    user::{link_domain, link_icon_url},
    web::{html_escape, is_link_scheme, scheme},
    wiki::{self, Piece},
};

use table::{Check, widths_in};

/// What a link to something no longer visible says, and its tooltip.
const NOT_VISIBLE: &str = "No longer visible";
const NOT_VISIBLE_HINT: &str = "This was moved, deleted, or made private";

/// Where an embed shows in the HTML: `<!--item-embed:item:kind/id-->`. A
/// comment, which nothing else writes (raw HTML in the text is escaped).
pub const EMBED_MARK: &str = "<!--item-embed:";

/// A piece of rendered Markdown: HTML, or an embed between.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Html(String),
    Embed(ItemRef),
}

/// `html` cut at its embeds' markers.
pub fn split_embeds(html: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(EMBED_MARK) {
        let after = &rest[at + EMBED_MARK.len()..];
        let Some(end) = after.find("-->") else {
            break;
        };
        let Some(item) = ItemRef::parse(&after[..end]) else {
            break;
        };
        if !rest[..at].trim().is_empty() {
            parts.push(Part::Html(rest[..at].to_owned()));
        }
        parts.push(Part::Embed(item));
        rest = after[end + 3..].strip_prefix('\n').unwrap_or(&after[end + 3..]);
    }
    if !rest.trim().is_empty() || parts.is_empty() {
        parts.push(Part::Html(rest.to_owned()));
    }
    parts
}

/// How a text's links to other things show: for each one looked up, its
/// title and address, or `None` if it's gone or no longer visible to the
/// text's readers. Links not in it yet show as their own words (or "…").
/// Crosses to the editor's wasm as JSON (`crates/editor-core`).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ItemLinks(pub Vec<(ItemRef, Option<(String, String)>)>);

/// CommonMark plus tables, strikethrough, task lists and equations, with
/// raw HTML escaped and unsafe link and image addresses dropped. Links to
/// other things show as `items` says; without it, as just their words.
pub fn to_html(source: &str, items: Option<&ItemLinks>) -> String {
    plain_html(source, items)
}

/// `to_html`, for a wiki page: headings get the ids `models::wiki::headings`
/// gives them, and `[[links]]` outside code and other links go to the
/// address `links` has for their title.
pub fn to_wiki_html(source: &str, links: &[(String, String)], items: Option<&ItemLinks>) -> String {
    wiki_html(source, links, items)
}

/// Who a chat message can @mention, for `to_chat_html`: the usernames on
/// the board, and yours, which shows brighter.
#[derive(Clone, Copy, Default)]
pub struct Mentionable<'a> {
    pub names: &'a [String],
    pub me: Option<&'a str>,
}

/// A chat message's Markdown (`ui::components::chat`; `glyph`, the icon
/// for a link to a site without one of its own): as `to_html`, but
/// a line break is a line break, bare `https://` and `http://` addresses
/// are links, links to the web (and pictures, which chat shows as links)
/// open in a new tab with their site's icon, and @mentions of `people`
/// are marked out. Links to other things show as their words.
pub fn to_chat_html(source: &str, people: Mentionable<'_>, glyph: &str) -> String {
    let events = item_links(parse(source), None);
    let mut out = String::new();
    cmark_html::push_html(&mut out, chat_events(events, people, glyph).into_iter());
    out
}

/// A diagram's text, in a shape or on an arrow (`ui`'s diagram canvas): as
/// `to_html`, links to other things as their words, but each line break
/// kept, as the box it's typed in shows it (the editor: a line is a line).
/// What was written before boxes took Markdown, plain lines, reads as it
/// did.
pub fn to_diagram_html(source: &str) -> String {
    let events = cell_checks(item_links(parse(source), None))
        .into_iter()
        .map(|event| if event == Event::SoftBreak { Event::HardBreak } else { event });
    let mut out = String::new();
    cmark_html::push_html(&mut out, events);
    out
}

/// What `to_chat_html` does to `to_html`'s events.
fn chat_events<'a>(events: Vec<Event<'a>>, people: Mentionable<'_>, glyph: &str) -> Vec<Event<'a>> {
    let mut out = Vec::with_capacity(events.len());
    // Text waits here until something else comes, so an address the
    // parser split (it does at some punctuation) arrives whole.
    let mut text = String::new();
    let mut in_code = 0usize;
    // For each link or picture open: whether it was made a web link here,
    // so its end closes that.
    let mut links: Vec<bool> = Vec::new();
    for event in events {
        if let Event::Text(piece) = &event {
            text.push_str(piece);
            continue;
        }
        push_chat_text(&mut out, std::mem::take(&mut text), in_code > 0 || !links.is_empty(), people, glyph);
        match event {
            Event::SoftBreak => out.push(Event::HardBreak),
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code += 1;
                out.push(Event::Start(Tag::CodeBlock(kind)));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = in_code.saturating_sub(1);
                out.push(Event::End(TagEnd::CodeBlock));
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. })
                if matches!(scheme(&dest_url).as_deref(), Some("http" | "https")) =>
            {
                out.push(Event::InlineHtml(web_link_open(&dest_url, glyph).into()));
                links.push(true);
            }
            // A picture from elsewhere (`safe` left it no address): its words.
            Event::Start(Tag::Image { .. }) => links.push(false),
            event @ Event::Start(Tag::Link { .. }) => {
                links.push(false);
                out.push(event);
            }
            Event::End(TagEnd::Link) => match links.pop() {
                Some(true) => out.push(Event::InlineHtml("</a>".into())),
                _ => out.push(Event::End(TagEnd::Link)),
            },
            Event::End(TagEnd::Image) => {
                if links.pop() == Some(true) {
                    out.push(Event::InlineHtml("</a>".into()));
                }
            }
            other => out.push(other),
        }
    }
    push_chat_text(&mut out, text, in_code > 0 || !links.is_empty(), people, glyph);
    out
}

/// `text`, with its bare web addresses made links and its @mentions marked
/// out, unless it's in a link already (or in code).
fn push_chat_text<'a>(out: &mut Vec<Event<'a>>, text: String, plain: bool, people: Mentionable<'_>, glyph: &str) {
    if text.is_empty() {
        return;
    }
    if plain {
        out.push(Event::Text(text.into()));
        return;
    }
    let mut from = 0;
    for range in bare_urls(&text) {
        push_mentions(out, &text[from..range.start], people);
        let url = &text[range.clone()];
        let shown = url.split_once("://").map_or(url, |(_, rest)| rest);
        out.push(Event::InlineHtml(format!("{}{}</a>", web_link_open(url, glyph), html_escape(shown)).into()));
        from = range.end;
    }
    push_mentions(out, &text[from..], people);
}

/// `text` with the @mentions of `people` marked out: yours as `mention-me`.
fn push_mentions<'a>(out: &mut Vec<Event<'a>>, text: &str, people: Mentionable<'_>) {
    let mut from = 0;
    for range in mentions_in(text) {
        let name = &text[range.start + 1..range.end];
        let Some(known) = people.names.iter().find(|known| known.eq_ignore_ascii_case(name)) else {
            continue;
        };
        if range.start > from {
            out.push(Event::Text(text[from..range.start].to_owned().into()));
        }
        let mine = people.me.is_some_and(|me| me.eq_ignore_ascii_case(name));
        let class = if mine { "mention mention-me" } else { "mention" };
        out.push(Event::InlineHtml(format!(r#"<span class="{class}">@{}</span>"#, html_escape(known)).into()));
        from = range.end;
    }
    if from < text.len() {
        out.push(Event::Text(text[from..].to_owned().into()));
    }
}

/// A web link's opening tag, to a new tab, and its site's icon (the
/// generic glyph for plain http, which has none).
fn web_link_open(url: &str, glyph: &str) -> String {
    let icon = link_domain(url).map_or_else(|| glyph.to_owned(), |domain| link_icon_url(&domain));
    format!(
        r#"<a class="chat-link" href="{}" target="_blank" rel="noopener noreferrer nofollow"><img class="link-icon" src="{}" alt="" width="14" height="14" loading="lazy">"#,
        html_escape(url),
        html_escape(&icon),
    )
}

/// `source`'s events, made safe (`safe`), with equations as MathML and
/// each table's column widths, if it gives them, just inside its start.
fn parse(source: &str) -> Vec<Event<'_>> {
    let events = Parser::new_ext(source, wiki::MARKDOWN).into_offset_iter().flat_map(move |(event, range)| {
        let cols = match &event {
            Event::Start(Tag::Table(_)) => source.get(range).and_then(widths_in).map(colgroup),
            _ => None,
        };
        // After `safe`, which would make it text.
        [Some(equations(safe(event))), cols.map(|cols| Event::Html(cols.into()))].into_iter().flatten()
    });
    picture_names(events)
}

/// Pictures' alt text and titles as `models::files::picture_alt` has them:
/// the file's name (and size), never the folders, bucket or key an
/// assistant or an import may have written there. Not embeds
/// (`![…](item:…)`), whose words are the thing's title. One whose alt text
/// gives its size (`photo.jpg|800x600`, `models::files::picture_size`)
/// gets it as its `width` and `height`, so the page keeps its place before
/// it loads.
fn picture_names<'a>(events: impl Iterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    // Inside a picture: where it goes, its title, and its alt text so far.
    let mut open: Option<(LinkType, CowStr<'a>, CowStr<'a>, CowStr<'a>)> = None;
    let mut alt = String::new();
    for event in events {
        match event {
            Event::Start(Tag::Image { link_type, dest_url, title, id })
                if open.is_none() && ItemRef::parse(&dest_url).is_none() =>
            {
                let title = if title.is_empty() { title } else { CowStr::from(models::files::picture_alt(&title)) };
                open = Some((link_type, dest_url, title, id));
                alt.clear();
            }
            Event::End(TagEnd::Image) if open.is_some() => {
                let Some((link_type, dest_url, title, id)) = open.take() else { continue };
                let (words, size) = models::files::picture_size(&alt);
                let words = models::files::picture_alt(words);
                match size {
                    Some((width, height)) if !dest_url.is_empty() => {
                        let title = if title.is_empty() {
                            String::new()
                        } else {
                            format!(r#" title="{}""#, html_escape(&title))
                        };
                        out.push(Event::InlineHtml(
                            format!(
                                r#"<img src="{}" alt="{}"{title} width="{width}" height="{height}">"#,
                                html_escape(&dest_url),
                                html_escape(&words),
                            )
                            .into(),
                        ));
                    }
                    _ => {
                        out.push(Event::Start(Tag::Image { link_type, dest_url, title, id }));
                        if !words.is_empty() {
                            out.push(Event::Text(words.into()));
                        }
                        out.push(Event::End(TagEnd::Image));
                    }
                }
            }
            Event::Text(piece) | Event::Code(piece) if open.is_some() => alt.push_str(&piece),
            // Anything else in the brackets (emphasis, …) only counts for
            // its words.
            _ if open.is_some() => {}
            other => out.push(other),
        }
    }
    out
}

/// Column widths in ch, as a table's `<colgroup>`.
fn colgroup(widths: Vec<usize>) -> String {
    let cols: String = widths.iter().map(|width| format!(r#"<col style="width:{width}ch">"#)).collect();
    format!("<colgroup>{cols}</colgroup>")
}

fn plain_html(source: &str, items: Option<&ItemLinks>) -> String {
    let events = parse(source);
    let mut out = String::new();
    cmark_html::push_html(&mut out, cell_checks(item_links(events, items)).into_iter());
    out
}

fn wiki_html(source: &str, links: &[(String, String)], items: Option<&ItemLinks>) -> String {
    let mut anchors = wiki::headings(source).into_iter().map(|heading| heading.anchor);
    let mut events: Vec<Event<'_>> = Vec::new();
    // The parser splits text at brackets; it's joined back up here, so
    // links arrive whole.
    let mut text = String::new();
    let (mut in_code, mut in_link) = (0usize, 0usize);
    for event in parse(source) {
        if let Event::Text(piece) = &event
            && in_code == 0
            && in_link == 0
        {
            text.push_str(piece);
            continue;
        }
        push_linked(&mut events, std::mem::take(&mut text), links);
        let event = match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code += 1;
                Event::Start(Tag::CodeBlock(kind))
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = in_code.saturating_sub(1);
                Event::End(TagEnd::CodeBlock)
            }
            Event::Start(tag @ (Tag::Link { .. } | Tag::Image { .. })) => {
                in_link += 1;
                Event::Start(tag)
            }
            Event::End(end @ (TagEnd::Link | TagEnd::Image)) => {
                in_link = in_link.saturating_sub(1);
                Event::End(end)
            }
            Event::Start(Tag::Heading { level, id: _, classes, attrs }) => {
                Event::Start(Tag::Heading { level, id: anchors.next().map(CowStr::from), classes, attrs })
            }
            other => other,
        };
        events.push(event);
    }
    push_linked(&mut events, text, links);
    let mut out = String::new();
    cmark_html::push_html(&mut out, cell_checks(item_links(events, items)).into_iter());
    out
}

/// Links to other things (kept as they were by `safe`) made into what
/// `items` says: a link to the target, its title in it if the link has no
/// words of its own; or, gone, those words (or "No longer visible")
/// greyed. Without `items` (nothing to look them up with), their words
/// alone; not looked up yet, those words or "…". An embed (`![…](item:…)`)
/// shows as a link for now.
fn item_links<'a>(events: impl IntoIterator<Item = Event<'a>>, items: Option<&ItemLinks>) -> Vec<Event<'a>> {
    let events: Vec<Event<'a>> = events.into_iter().collect();
    let events = match items {
        Some(_) => embed_marks(events),
        None => events,
    };
    let mut out = Vec::new();
    // For each link to another thing we're inside: how it closes, where
    // its words start in `out`, and what to show if it has none.
    let mut open: Vec<(&'static str, usize, String)> = Vec::new();
    for event in events {
        let start = match &event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => ItemRef::parse(dest_url),
            _ => None,
        };
        if let Some(item) = start {
            let found = items.map(|items| items.0.iter().find(|(linked, _)| *linked == item).map(|(_, target)| target));
            let (html, close, fallback) = match found {
                Some(Some(Some((title, href)))) => {
                    (format!(r#"<a class="item-link" href="{}">"#, html_escape(href)), "</a>", title.clone())
                }
                Some(Some(None)) => (
                    format!(r#"<span class="item-gone" title="{NOT_VISIBLE_HINT}">"#),
                    "</span>",
                    NOT_VISIBLE.to_owned(),
                ),
                Some(None) => (r#"<span class="item-pending">"#.to_owned(), "</span>", "…".to_owned()),
                None => (r#"<span class="item-unlooked">"#.to_owned(), "</span>", "linked item".to_owned()),
            };
            out.push(Event::InlineHtml(html.into()));
            open.push((close, out.len(), fallback));
            continue;
        }
        if matches!(event, Event::End(TagEnd::Link | TagEnd::Image))
            && let Some((close, words, fallback)) = open.pop()
        {
            if out.len() == words {
                out.push(Event::Text(fallback.into()));
            }
            out.push(Event::InlineHtml(close.into()));
            continue;
        }
        out.push(event);
    }
    out
}

/// Table cells holding just `[ ]` or `[x]` as checkboxes, disabled. The
/// parser splits text at brackets, so a cell's text is joined
/// up to look at it.
fn cell_checks<'a>(events: impl IntoIterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    // The open cell's events, while they might still be a checkbox.
    let mut cell: Option<Vec<Event<'a>>> = None;
    for event in events {
        match event {
            Event::Start(Tag::TableCell) => {
                out.push(event);
                cell = Some(Vec::new());
            }
            Event::End(TagEnd::TableCell) => {
                if let Some(held) = cell.take() {
                    let text: String = held
                        .iter()
                        .map(|event| if let Event::Text(text) = event { text.as_ref() } else { "" })
                        .collect();
                    match Check::of(&text).filter(|_| held.iter().all(|event| matches!(event, Event::Text(_)))) {
                        Some(check) => out.push(Event::InlineHtml(checkbox(check).into())),
                        None => out.extend(held),
                    }
                }
                out.push(event);
            }
            event => match cell.as_mut() {
                Some(held) => held.push(event),
                None => out.push(event),
            },
        }
    }
    out
}

fn checkbox(check: Check) -> String {
    let checked = if check == Check::Checked { " checked" } else { "" };
    format!(r#"<input type="checkbox" class="md-check"{checked} disabled>"#)
}

/// `text`, with its `[[links]]` made into links (or marked missing), onto
/// `events`.
fn push_linked(events: &mut Vec<Event<'_>>, text: String, links: &[(String, String)]) {
    if text.is_empty() {
        return;
    }
    let pieces = wiki::split_links(&text);
    if !pieces.iter().any(|piece| matches!(piece, Piece::Link { .. })) {
        events.push(Event::Text(text.into()));
        return;
    }
    for piece in pieces {
        match piece {
            Piece::Text(text) => events.push(Event::Text(text.to_owned().into())),
            Piece::Link { target, label } => {
                let key = wiki::title_key(target);
                match links.iter().find(|(title, _)| *title == key) {
                    Some((_, href)) => {
                        events.push(Event::Start(Tag::Link {
                            link_type: LinkType::Inline,
                            dest_url: safe_link(href.clone().into()),
                            title: CowStr::Borrowed(""),
                            id: CowStr::Borrowed(""),
                        }));
                        events.push(Event::Text(label.to_owned().into()));
                        events.push(Event::End(TagEnd::Link));
                    }
                    None => events.push(Event::InlineHtml(
                        format!(
                            r#"<span class="wiki-missing" title="No page is called &quot;{}&quot; yet">{}</span>"#,
                            html_escape(target),
                            html_escape(label)
                        )
                        .into(),
                    )),
                }
            }
        }
    }
}

/// One event, made safe to render: raw HTML as text, and unsafe link and
/// image addresses dropped.
fn safe(event: Event<'_>) -> Event<'_> {
    match event {
        Event::InlineHtml(raw) if wiki::is_line_break(&raw) => Event::InlineHtml(CowStr::Borrowed("<br>")),
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        // Links to other things are kept for `item_links`, which never
        // leaves their address in.
        event @ Event::Start(Tag::Link { .. } | Tag::Image { .. }) if is_item_link(&event) => event,
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Link { link_type, dest_url: safe_link(dest_url), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Image { link_type, dest_url: safe_image(dest_url), title, id })
        }
        other => other,
    }
}

/// Top-level paragraphs that are just an embed (`![…](item:…)`), the first
/// `MAX_EMBEDS` of them, made `EMBED_MARK`s. Only at the top level, so the
/// HTML can be cut there and every piece still closes what it opens.
fn embed_marks(events: Vec<Event<'_>>) -> Vec<Event<'_>> {
    let mut out = Vec::with_capacity(events.len());
    let (mut depth, mut marked) = (0usize, 0usize);
    let mut i = 0;
    while i < events.len() {
        if depth == 0
            && marked < MAX_EMBEDS
            && let Some((item, len)) = lone_embed(&events[i..])
        {
            out.push(Event::Html(format!("{EMBED_MARK}{}-->\n", item.href()).into()));
            marked += 1;
            i += len;
            continue;
        }
        match &events[i] {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        out.push(events[i].clone());
        i += 1;
    }
    out
}

/// If `events` starts with a paragraph holding only an embed: the item,
/// and how many events the paragraph is.
fn lone_embed(events: &[Event<'_>]) -> Option<(ItemRef, usize)> {
    let [Event::Start(Tag::Paragraph), Event::Start(Tag::Image { dest_url, .. }), rest @ ..] = events else {
        return None;
    };
    let item = ItemRef::parse(dest_url)?;
    // Its words, then its end and the paragraph's.
    let end = rest.iter().position(|event| matches!(event, Event::End(TagEnd::Image)))?;
    if rest[..end].iter().any(|event| matches!(event, Event::Start(_))) {
        return None;
    }
    matches!(rest.get(end + 1), Some(Event::End(TagEnd::Paragraph))).then_some((item, end + 4))
}

fn is_item_link(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) if ItemRef::parse(dest_url).is_some())
}

/// Equations as MathML, with their LaTeX for KaTeX (see `math`), which is
/// markup of our own making, so after `safe`.
fn equations(event: Event<'_>) -> Event<'_> {
    match event {
        Event::InlineMath(tex) => Event::InlineHtml(equation(&tex, false).into()),
        Event::DisplayMath(tex) => Event::InlineHtml(equation(&tex, true).into()),
        other => other,
    }
}

#[cfg(feature = "mathml")]
fn equation(tex: &str, display: bool) -> String {
    math::to_html(tex, display)
}

/// Without MathML, the span KaTeX sets (`math::to_html`'s), around the LaTeX.
#[cfg(not(feature = "mathml"))]
fn equation(tex: &str, display: bool) -> String {
    let class = if display { "md-math md-math-block" } else { "md-math" };
    format!(r#"<span class="{class}" data-tex="{}">{}</span>"#, html_escape(tex), html_escape(tex))
}

/// Web and mail links, and links within the site (`/…`, `#…`, relative);
/// anything else (`javascript:`, `data:`, …) goes nowhere.
fn safe_link(url: CowStr<'_>) -> CowStr<'_> {
    match scheme(&url) {
        None => url,
        Some(scheme) if is_link_scheme(&scheme) => url,
        Some(_) => CowStr::Borrowed("#"),
    }
}

/// Images only from https, so a page can't be made to load from anywhere
/// odd (or over plain http, which browsers warn about), and pictures put
/// on flash cards (`/api/card-images/<id>`, exactly: nothing else on the
/// site gets fetched by an image).
fn safe_image(url: CowStr<'_>) -> CowStr<'_> {
    match scheme(&url).as_deref() {
        Some("https") => url,
        None if is_card_image(&url) => url,
        _ => CowStr::Borrowed(""),
    }
}

fn is_card_image(url: &str) -> bool {
    models::study::card_image_id(url).is_some()
}

/// `src`, a piece of a page's Markdown (an equation, a picture, a link to
/// something on the board), as rendered Markdown shows it (the editor's
/// pieces, through `crates/editor-core`), without the
/// paragraph around it. An embed shows as a link to what it embeds, here.
pub fn piece_html(src: &str, items: Option<&ItemLinks>) -> String {
    let src = match src.strip_prefix('!') {
        Some(link) if link.contains("](item:") => link,
        _ => src,
    };
    let html = to_html(src, items);
    let html = html.trim_end();
    html.strip_prefix("<p>").and_then(|inner| inner.strip_suffix("</p>")).unwrap_or(html).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_named_by_their_file_alone() {
        let id = "0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        let html = to_html(
            &format!(
                "![Bucket: dropbox-files, Key: users/123/files/photo.jpg, Size: 4.2 MB](/api/card-images/{id} \"users/123/files/photo.jpg\")"
            ),
            None,
        );
        assert!(html.contains(r#"alt="photo.jpg · 4.2 MB""#), "{html}");
        assert!(html.contains(r#"title="photo.jpg""#), "{html}");
        assert!(!html.contains("dropbox") && !html.contains("users/123"), "{html}");
        // A description with no file in it stays.
        assert!(to_html("![A *chart* of sales](https://x.io/a.png)", None).contains(r#"alt="A chart of sales""#));
    }

    #[test]
    fn card_pictures_show_but_nothing_else_on_the_site() {
        let id = "0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        assert!(
            to_html(&format!("![x](/api/card-images/{id})"), None).contains(&format!("src=\"/api/card-images/{id}\""))
        );
        assert!(!to_html("![x](/api/card-images/../auth/signout)", None).contains("signout"));
        assert!(!to_html("![x](/api/account/avatar)", None).contains("avatar"));
        assert!(!to_html(&format!("![x](/api/card-images/{id}?x=1)"), None).contains("card-images"));
    }

    fn to_chat_html_plain(source: &str) -> String {
        to_chat_html(source, Mentionable::default(), "/link.svg")
    }

    #[test]
    fn chat_marks_out_mentions_of_people_on_the_board() {
        let names = ["Ana".to_owned(), "ben".to_owned()];
        let html = to_chat_html(
            "@ana and @BEN, not @chi or `@ana`",
            Mentionable { names: &names, me: Some("ben") },
            "/link.svg",
        );
        let marked = r#"<span class="mention">@Ana</span> and <span class="mention mention-me">@ben</span>, not @chi"#;
        assert!(html.contains(marked), "{html}");
        assert!(html.contains("<code>@ana</code>"), "{html}");
    }

    #[test]
    fn chat_keeps_line_breaks_and_links_bare_addresses() {
        let html = to_chat_html_plain("one\ntwo https://github.com/a/b.");
        assert!(html.contains("one<br />"), "{html}");
        assert!(html.contains(r#"<a class="chat-link" href="https://github.com/a/b" target="_blank""#), "{html}");
        assert!(html.contains(r#"src="/api/link-icons/github.com""#), "{html}");
        assert!(html.contains(">github.com/a/b</a>."), "{html}");
        // Not in code, and not twice in a link.
        assert!(!to_chat_html_plain("`https://a.io`").contains("<a "));
        assert!(!to_chat_html_plain("```\nhttps://a.io\n```").contains("<a "));
        let linked = to_chat_html_plain("[docs](https://docs.rs/x)");
        assert_eq!(linked.matches("<a ").count(), 1, "{linked}");
        assert!(linked.contains(">docs</a>"), "{linked}");
    }

    #[test]
    fn chat_shows_pictures_as_links_and_escapes_the_rest() {
        let html = to_chat_html_plain("![cat](https://cats.io/a.png) <b>hi</b> https://x.io/?a=\"1\"");
        assert!(!html.contains("<img src=\"https://cats.io"), "{html}");
        assert!(html.contains(r#"href="https://cats.io/a.png""#), "{html}");
        assert!(html.contains("&lt;b&gt;"), "{html}");
        assert!(!html.contains("javascript"));
        assert!(!to_chat_html_plain("[x](javascript:alert(1))").contains("javascript"));
    }

    #[test]
    fn diagram_text_keeps_its_lines_and_takes_markdown() {
        // Plain lines, as boxes held before, read as they did.
        assert_eq!(to_diagram_html("Load balancer\nport 443"), "<p>Load balancer<br />\nport 443</p>\n");
        let html = to_diagram_html("**API** gateway\n- one\n- two\n\n$E = mc^2$");
        assert!(html.contains("<strong>API</strong>"), "{html}");
        assert!(html.contains("<li>one</li>"), "{html}");
        assert!(html.contains(r#"<span class="md-math" data-tex="E = mc^2">"#), "{html}");
        let html = to_diagram_html("$$\n\\frac{a}{b}\n$$");
        assert!(html.contains("md-math md-math-block"), "{html}");
        // As safe as pages: no raw HTML, no script addresses, and links to
        // other things only as their words.
        let html = to_diagram_html(
            "<img src=x onerror=a()> [x](javascript:a()) [](item:page/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f)",
        );
        assert!(html.contains("&lt;img"), "{html}");
        assert!(!html.contains("javascript"), "{html}");
        assert!(!html.contains("item:"), "{html}");
        assert!(!html.contains(EMBED_MARK), "{html}");
        let html = to_diagram_html("![](item:diagram/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f)");
        assert!(!html.contains(EMBED_MARK) && !html.contains("item:"), "{html}");
    }

    #[test]
    fn renders_the_usual_things() {
        let html = to_html("# Plan\n\n- [x] **bold** and ~~old~~\n\n| a | b |\n|---|---|\n| 1 | 2 |", None);
        assert!(html.contains("<h1>Plan</h1>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<del>old</del>"));
        assert!(html.contains("<table>"));
        assert!(html.contains("checkbox"));
    }

    #[test]
    fn line_breaks_are_the_only_html_let_through() {
        let html = to_html("| a |\n| --- |\n| one<br>two<BR/>three<br />four |", None);
        assert!(html.contains("one<br>two<br>three<br>four"), "{html}");
        let html = to_html("x <br onclick=\"a()\"> <b>y</b> <br><script>", None);
        assert!(html.contains("&lt;br onclick"), "{html}");
        assert!(html.contains("&lt;b&gt;y&lt;/b&gt;"), "{html}");
        assert!(html.contains("<br>&lt;script&gt;"), "{html}");
    }

    #[test]
    fn tables_with_widths_get_their_columns() {
        let html = to_html("| a | b |\n| :------ | ------------ |\n| 1 | 2 |", None);
        assert!(
            html.contains(r#"<table><colgroup><col style="width:6ch"><col style="width:12ch"></colgroup>"#),
            "{html}"
        );
        // Plain or even dashes: no widths.
        assert!(!to_html("| a | b |\n| --- | --- |", None).contains("colgroup"));
        assert!(!to_html("| a | b |\n|------|------|", None).contains("colgroup"));
        let wiki = to_wiki_html("| a | b |\n| ---- | -------- |", &[], None);
        assert!(wiki.contains(r#"<col style="width:8ch">"#), "{wiki}");
    }

    #[test]
    fn table_checkboxes_render_as_boxes() {
        let html = to_html("| Book | Read |\n| --- | --- |\n| A | [x] |\n| B | [ ] |\n| C | [x] later |", None);
        assert!(html.contains(r#"<input type="checkbox" class="md-check" checked disabled>"#), "{html}");
        assert!(html.contains(r#"<input type="checkbox" class="md-check" disabled>"#), "{html}");
        // Anything more in the cell keeps it text.
        assert!(html.contains("[x] later"), "{html}");
        // Outside tables, brackets are brackets.
        assert!(to_html("[x] alone", None).contains("[x] alone"));
        let wiki = to_wiki_html("| R |\n| --- |\n| [X] |", &[], None);
        assert!(wiki.contains("checked disabled"), "{wiki}");
    }

    #[test]
    fn equations_render_inline_and_on_their_own() {
        let html = to_html("Area $\\pi r^2$, and:\n\n$$\n\\sum_i x_i\n$$\n\nCosts $5 and $6.", None);
        assert!(html.contains(r#"<math display="inline">"#), "{html}");
        assert!(html.contains(r#"<math display="block">"#), "{html}");
        // Prices aren't equations.
        assert!(html.contains("Costs $5 and $6."), "{html}");
        // Nor is anything in code.
        assert!(to_html("`$x$`", None).contains("<code>$x$</code>"));
        assert!(to_wiki_html("$x$ and [[Home]]", &[], None).contains("<math"));
    }

    #[test]
    fn raw_html_shows_as_text() {
        let html = to_html("hi <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>", None);
        assert!(!html.contains("<script"));
        assert!(!html.contains("<img"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn only_safe_links_and_images_survive() {
        assert!(to_html("[ok](https://example.com)", None).contains(r#"href="https://example.com""#));
        assert!(to_html("[ok](/boards)", None).contains(r#"href="/boards""#));
        assert!(to_html("[ok](notes/today)", None).contains(r#"href="notes/today""#));
        assert!(to_html("[mail](mailto:a@b.c)", None).contains(r#"href="mailto:a@b.c""#));
        assert!(to_html("[x](javascript:alert(1))", None).contains(r##"href="#""##));
        assert!(to_html("[x](JaVaScript:alert(1))", None).contains(r##"href="#""##));
        // A tab can't be in a link's address, so that one isn't a link at
        // all; `scheme` still sees through it should one get there.
        assert_eq!(scheme("java\tscript:alert(1)").as_deref(), Some("javascript"));
        assert!(to_html("[x](data:text/html,hi)", None).contains(r##"href="#""##));
        assert!(to_html("![x](https://example.com/a.png)", None).contains(r#"src="https://example.com/a.png""#));
        assert!(to_html("![x](http://example.com/a.png)", None).contains(r#"src="""#));
    }

    fn table() -> Vec<(String, String)> {
        vec![("setup".into(), "/w/s/1".into()), ("rules".into(), "/w/s/2".into())]
    }

    #[test]
    fn wiki_links_go_to_their_pages() {
        let html = to_wiki_html("See [[Setup]] and [[ rules |the rules]].", &table(), None);
        assert!(html.contains(r#"<a href="/w/s/1">Setup</a>"#), "{html}");
        assert!(html.contains(r#"<a href="/w/s/2">the rules</a>"#), "{html}");
    }

    #[test]
    fn missing_wiki_links_are_marked_and_escaped() {
        let html = to_wiki_html("[[<b>Gone</b>|<i>x</i>]]", &table(), None);
        assert!(html.contains(r#"<span class="wiki-missing""#), "{html}");
        assert!(html.contains("&lt;i&gt;x&lt;/i&gt;</span>"), "{html}");
        assert!(!html.contains("<b>") && !html.contains("<i>"), "{html}");
        let html = to_wiki_html(r#"[[a" onmouseover="x]]"#, &table(), None);
        assert!(!html.contains(r#"" onmouseover"#), "{html}");
    }

    #[test]
    fn wiki_links_stay_text_in_code_and_other_links() {
        let html =
            to_wiki_html("`[[Setup]]`\n\n```\n[[Setup]]\n```\n\n[see [[Setup]]](https://example.com)", &table(), None);
        assert!(!html.contains("/w/s/1"), "{html}");
        assert_eq!(html.matches("[[Setup]]").count(), 3, "{html}");
    }

    #[test]
    fn wiki_headings_get_their_anchors() {
        let html = to_wiki_html("# Getting started\n\n## Install `ant`\n\n## Getting started", &[], None);
        assert!(html.contains(r#"<h1 id="h-getting-started">"#), "{html}");
        assert!(html.contains(r#"<h2 id="h-install-ant">"#), "{html}");
        assert!(html.contains(r#"<h2 id="h-getting-started-2">"#), "{html}");
    }

    fn plan() -> ItemRef {
        ItemRef::new(models::item::ItemKind::Page, uuid::Uuid::from_u128(1))
    }

    fn gone() -> ItemRef {
        ItemRef::new(models::item::ItemKind::Diagram, uuid::Uuid::from_u128(2))
    }

    fn looked_up() -> ItemLinks {
        ItemLinks(vec![(plan(), Some(("Plan <b>A</b>".into(), r#"/boards/1/pages/1?x="y""#.into()))), (gone(), None)])
    }

    #[test]
    fn links_to_other_things_show_their_title_and_go_to_it() {
        let html = to_html(&format!("{} and [our plan]({})", plan().markdown(), plan().href()), Some(&looked_up()));
        assert!(
            html.contains(
                r#"<a class="item-link" href="/boards/1/pages/1?x=&quot;y&quot;">Plan &lt;b&gt;A&lt;/b&gt;</a>"#
            ),
            "{html}"
        );
        assert!(
            html.contains(r#"<a class="item-link" href="/boards/1/pages/1?x=&quot;y&quot;">our plan</a>"#),
            "{html}"
        );
        assert!(!html.contains("item:"), "{html}");
    }

    #[test]
    fn links_to_whats_gone_say_so_without_its_title() {
        let html = to_html(&format!("{} and [the map]({})", gone().markdown(), gone().href()), Some(&looked_up()));
        assert!(
            html.contains(
                r#"<span class="item-gone" title="This was moved, deleted, or made private">No longer visible</span>"#
            ),
            "{html}"
        );
        // The link's own words are the writer's, so they stay.
        assert!(html.contains(r#"title="This was moved, deleted, or made private">the map</span>"#), "{html}");
        assert!(!html.contains("<a") && !html.contains("item:"), "{html}");
    }

    #[test]
    fn links_not_looked_up_show_their_words_or_wait() {
        let unknown = ItemRef::new(models::item::ItemKind::Deck, uuid::Uuid::from_u128(3));
        let text = format!("{} and [the deck]({})", unknown.markdown(), unknown.href());
        let waiting = to_html(&text, Some(&looked_up()));
        assert!(waiting.contains(r#"<span class="item-pending">…</span>"#), "{waiting}");
        assert!(waiting.contains(r#"<span class="item-pending">the deck</span>"#), "{waiting}");
        let nothing = to_html(&text, None);
        assert!(nothing.contains(r#"<span class="item-unlooked">linked item</span>"#), "{nothing}");
        assert!(!nothing.contains("item:") && !waiting.contains("item:"));
    }

    #[test]
    fn links_to_other_things_work_in_wikis() {
        let text = format!("[see [[Setup]]]({}) and [[Setup]]", plan().href());
        let html = to_wiki_html(&text, &table(), Some(&looked_up()));
        // The words inside a link aren't made a link again.
        assert_eq!(html.matches("<a ").count(), 2, "{html}");
        assert!(html.contains(r#"class="item-link""#) && html.contains(r#"href="/w/s/1""#), "{html}");
        let plain = to_html(&plan().markdown(), Some(&looked_up()));
        assert!(plain.contains("Plan &lt;b&gt;A&lt;/b&gt;</a>"), "{plain}");
    }

    #[test]
    fn embeds_on_their_own_line_show_in_place() {
        let text = format!("Before.\n\n{}\n\nAfter.", plan().embed_markdown());
        let html = to_html(&text, Some(&looked_up()));
        assert_eq!(
            split_embeds(&html),
            [Part::Html("<p>Before.</p>\n".into()), Part::Embed(plan()), Part::Html("<p>After.</p>\n".into())],
            "{html}"
        );
        // Alone, with nothing around it.
        assert_eq!(split_embeds(&to_html(&gone().embed_markdown(), Some(&looked_up()))), [Part::Embed(gone())]);
    }

    #[test]
    fn embeds_anywhere_else_are_links() {
        let looked = looked_up();
        let mid = to_html(&format!("See {} here.", plan().embed_markdown()), Some(&looked));
        let quoted = to_html(&format!("> {}", plan().embed_markdown()), Some(&looked));
        let listed = to_html(&format!("- {}", plan().embed_markdown()), Some(&looked));
        for html in [&mid, &quoted, &listed] {
            assert!(!html.contains(EMBED_MARK), "{html}");
            assert!(html.contains(r#"class="item-link""#), "{html}");
        }
        // Nothing to look it up with: its words.
        let alone = to_html(&plan().embed_markdown(), None);
        assert!(!alone.contains(EMBED_MARK) && alone.contains("item-unlooked"), "{alone}");
        // Past the most a text shows in place.
        let many: Vec<String> = (0..MAX_EMBEDS + 2).map(|_| plan().embed_markdown()).collect();
        let html = to_html(&many.join("\n\n"), Some(&looked));
        assert_eq!(html.matches(EMBED_MARK).count(), MAX_EMBEDS);
        assert_eq!(html.matches(r#"class="item-link""#).count(), 2);
    }

    #[test]
    fn embed_marks_cant_be_forged() {
        let html =
            to_html(&format!("<!--item-embed:{}-->\n\n`<!--item-embed:x-->`", plan().href()), Some(&looked_up()));
        assert_eq!(split_embeds(&html).len(), 1, "{html}");
    }

    #[test]
    fn wiki_rendering_is_as_safe_as_the_rest() {
        let html = to_wiki_html("hi <script>alert(1)</script> [[Setup]]\n\n[x](javascript:alert(1))", &table(), None);
        assert!(!html.contains("<script"));
        assert!(html.contains(r##"href="#""##));
        assert!(html.contains(r#"href="/w/s/1""#));
    }

    #[test]
    fn a_picture_given_its_size_keeps_its_place() {
        let html = to_html("![photo.jpg|800x600](https://example.com/p.jpg \"a <b>\")", None);
        assert!(
            html.contains(
                r#"<img src="https://example.com/p.jpg" alt="photo.jpg" title="a &lt;b&gt;" width="800" height="600">"#
            ),
            "{html}"
        );
        let unsafe_one = to_html("![x|8x6](javascript:alert(1))", None);
        assert!(!unsafe_one.contains("javascript") && !unsafe_one.contains("width"), "{unsafe_one}");
    }

    #[test]
    fn pieces_render_as_a_page_does_without_their_paragraph() {
        let math = piece_html("$x^2$", None);
        assert!(math.starts_with(r#"<span class="md-math""#) && !math.contains("<p>"), "{math}");
        let display = piece_html("$$\\frac{a}{b}$$", None);
        assert!(display.contains(r#"display="block""#), "{display}");
        let picture = piece_html("![A cat](https://example.com/cat.png)", None);
        assert!(picture.starts_with("<img") && picture.contains(r#"alt="A cat""#), "{picture}");
    }

    #[test]
    fn unsafe_pictures_are_dropped_and_embeds_are_links() {
        assert!(!piece_html("![x](javascript:alert(1))", None).contains("javascript"));
        let embed = piece_html("![](item:page/6fbd1ffb-2261-4a17-8d27-3cd7f4f12f4a)", None);
        assert!(!embed.contains("<!--") && !embed.contains("item:"), "{embed}");
    }
}
