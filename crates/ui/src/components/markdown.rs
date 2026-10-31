//! Markdown, rendered to HTML on both sides: board pages and work item
//! descriptions. Anyone on a board can write it and everyone on it reads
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
//! is ever left in the HTML.
//!
//! Equations (`$…$`, `$$…$$`) render as MathML (`math`). A table cell
//! that's just `[ ]` or `[x]` is a checkbox (`editor::table::Check`):
//! read only here, and in the editor (`to_editor_html`) one to tick.

mod math;

use dioxus::prelude::*;
use pulldown_cmark::{CowStr, Event, LinkType, Parser, Tag, TagEnd, html};

use models::{
    item::ItemRef,
    wiki::{self, Piece},
};

use super::{editor::table::Check, item_links::LinkSource};

/// What a link to something no longer visible says, and its tooltip.
const NOT_VISIBLE: &str = "No longer visible";
const NOT_VISIBLE_HINT: &str = "This was moved, deleted, or made private";

/// `source` as HTML, in a `.markdown` block (styled in `markdown.css`).
/// Shows `empty` in its place when there's nothing to show.
#[component]
pub fn Markdown(source: String, #[props(default)] empty: String) -> Element {
    let items = try_use_context::<LinkSource>().map(|links| links.table());
    if source.trim().is_empty() {
        return rsx! {
            div { class: "markdown markdown-empty", "{empty}" }
        };
    }
    let html = to_html(&source, items.as_ref());
    rsx! {
        div { class: "markdown", dangerous_inner_html: "{html}" }
    }
}

/// A wiki page's Markdown: as `Markdown` renders it, plus heading ids and
/// `[[links]]`, each going where `links` says (`models::wiki::link_table`:
/// title keys and addresses). A link to a title that isn't there shows as
/// its text, marked as missing.
#[component]
pub fn WikiMarkdown(source: String, links: Vec<(String, String)>, #[props(default)] empty: String) -> Element {
    let items = try_use_context::<LinkSource>().map(|links| links.table());
    if source.trim().is_empty() {
        return rsx! {
            div { class: "markdown markdown-empty", "{empty}" }
        };
    }
    let html = to_wiki_html(&source, &links, items.as_ref());
    rsx! {
        div { class: "markdown", dangerous_inner_html: "{html}" }
    }
}

/// How a text's links to other things show: for each one looked up, its
/// title and address, or `None` if it's gone or no longer visible to the
/// text's readers. Links not in it yet show as their own words (or "…").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemLinks(pub Vec<(ItemRef, Option<(String, String)>)>);

/// CommonMark plus tables, strikethrough, task lists and equations, with
/// raw HTML escaped and unsafe link and image addresses dropped. Links to
/// other things show as `items` says; without it, as just their words.
pub fn to_html(source: &str, items: Option<&ItemLinks>) -> String {
    plain_html(source, false, items)
}

/// `to_html`, for a wiki page: headings get the ids `models::wiki::headings`
/// gives them, and `[[links]]` outside code and other links go to the
/// address `links` has for their title.
pub fn to_wiki_html(source: &str, links: &[(String, String)], items: Option<&ItemLinks>) -> String {
    wiki_html(source, links, false, items)
}

/// For the live editor's rendered blocks: as `to_html` (or with `links`,
/// `to_wiki_html`), but a table's checkboxes can be ticked (`editor.js`
/// says so, and the editor rewrites the cell), and links to other things
/// show as `items` says.
pub fn to_editor_html(source: &str, links: Option<&[(String, String)]>, items: Option<&ItemLinks>) -> String {
    match links {
        Some(links) => wiki_html(source, links, true, items),
        None => plain_html(source, true, items),
    }
}

fn plain_html(source: &str, live: bool, items: Option<&ItemLinks>) -> String {
    let events = Parser::new_ext(source, wiki::MARKDOWN).map(safe).map(equations);
    let mut out = String::new();
    html::push_html(&mut out, cell_checks(item_links(events, items), live).into_iter());
    out
}

fn wiki_html(source: &str, links: &[(String, String)], live: bool, items: Option<&ItemLinks>) -> String {
    let mut anchors = wiki::headings(source).into_iter().map(|heading| heading.anchor);
    let mut events: Vec<Event<'_>> = Vec::new();
    // The parser splits text at brackets; it's joined back up here, so
    // links arrive whole.
    let mut text = String::new();
    let (mut in_code, mut in_link) = (0usize, 0usize);
    for event in Parser::new_ext(source, wiki::MARKDOWN).map(safe).map(equations) {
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
    html::push_html(&mut out, cell_checks(item_links(events, items), live).into_iter());
    out
}

/// Links to other things (kept as they were by `safe`) made into what
/// `items` says: a link to the target, its title in it if the link has no
/// words of its own; or, gone, those words (or "No longer visible")
/// greyed. Without `items` (nothing to look them up with), their words
/// alone; not looked up yet, those words or "…". An embed (`![…](item:…)`)
/// shows as a link for now.
fn item_links<'a>(events: impl IntoIterator<Item = Event<'a>>, items: Option<&ItemLinks>) -> Vec<Event<'a>> {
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
                    (format!(r#"<a class="item-link" href="{}">"#, escape(href)), "</a>", title.clone())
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

/// Table cells holding just `[ ]` or `[x]` as checkboxes, disabled unless
/// `live`. The parser splits text at brackets, so a cell's text is joined
/// up to look at it.
fn cell_checks<'a>(events: impl IntoIterator<Item = Event<'a>>, live: bool) -> Vec<Event<'a>> {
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
                    let text: String =
                        held.iter().map(|event| if let Event::Text(text) = event { text.as_ref() } else { "" }).collect();
                    match Check::of(&text).filter(|_| held.iter().all(|event| matches!(event, Event::Text(_)))) {
                        Some(check) => out.push(Event::InlineHtml(checkbox(check, live).into())),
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

fn checkbox(check: Check, live: bool) -> String {
    let checked = if check == Check::Checked { " checked" } else { "" };
    let state = if live { r#" title="Tick or untick""# } else { " disabled" };
    format!(r#"<input type="checkbox" class="md-check"{checked}{state}>"#)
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
                            escape(target),
                            escape(label)
                        )
                        .into(),
                    )),
                }
            }
        }
    }
}

/// `text`, safe inside HTML text or a quoted attribute.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// One event, made safe to render: raw HTML as text, and unsafe link and
/// image addresses dropped.
fn safe(event: Event<'_>) -> Event<'_> {
    match event {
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

fn is_item_link(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) if ItemRef::parse(dest_url).is_some())
}

/// Equations as MathML (see `math`), which is markup of our own making, so
/// after `safe`.
fn equations(event: Event<'_>) -> Event<'_> {
    match event {
        Event::InlineMath(tex) => Event::InlineHtml(math::to_mathml(&tex, false).into()),
        Event::DisplayMath(tex) => Event::InlineHtml(math::to_mathml(&tex, true).into()),
        other => other,
    }
}

/// Web and mail links, and links within the site (`/…`, `#…`, relative);
/// anything else (`javascript:`, `data:`, …) goes nowhere.
fn safe_link(url: CowStr<'_>) -> CowStr<'_> {
    match scheme(&url) {
        None => url,
        Some(scheme) if ["http", "https", "mailto"].contains(&scheme.as_str()) => url,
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
    url.strip_prefix(models::study::CARD_IMAGE_PATH)
        .is_some_and(|id| id.len() == 36 && uuid::Uuid::parse_str(id).is_ok())
}

/// The URL's scheme, lowercased, if it has one: what comes before a `:`
/// that's ahead of any `/`, `?` or `#`. Browsers ignore whitespace and
/// control characters in a scheme (`java\tscript:`), so those are skipped
/// here too, and anything else odd counts as a scheme to refuse.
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

    #[test]
    fn card_pictures_show_but_nothing_else_on_the_site() {
        let id = "0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        assert!(to_html(&format!("![x](/api/card-images/{id})"), None).contains(&format!("src=\"/api/card-images/{id}\"")));
        assert!(!to_html("![x](/api/card-images/../auth/signout)", None).contains("signout"));
        assert!(!to_html("![x](/api/account/avatar)", None).contains("avatar"));
        assert!(!to_html(&format!("![x](/api/card-images/{id}?x=1)"), None).contains("card-images"));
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
    fn table_checkboxes_render_as_boxes() {
        let html = to_html("| Book | Read |\n| --- | --- |\n| A | [x] |\n| B | [ ] |\n| C | [x] later |", None);
        assert!(html.contains(r#"<input type="checkbox" class="md-check" checked disabled>"#), "{html}");
        assert!(html.contains(r#"<input type="checkbox" class="md-check" disabled>"#), "{html}");
        // Anything more in the cell keeps it text.
        assert!(html.contains("[x] later"), "{html}");
        // Outside tables, brackets are brackets.
        assert!(to_html("[x] alone", None).contains("[x] alone"));
        let live = to_editor_html("| R |\n| --- |\n| [ ] |", None, None);
        assert!(live.contains("md-check") && !live.contains("disabled"), "{live}");
        let wiki = to_editor_html("| R |\n| --- |\n| [X] |", Some(&[]), None);
        assert!(wiki.contains("checked") && !wiki.contains("disabled"), "{wiki}");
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
        let html = to_wiki_html("`[[Setup]]`\n\n```\n[[Setup]]\n```\n\n[see [[Setup]]](https://example.com)", &table(), None);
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
        ItemLinks(vec![
            (plan(), Some(("Plan <b>A</b>".into(), r#"/boards/1/pages/1?x="y""#.into()))),
            (gone(), None),
        ])
    }

    #[test]
    fn links_to_other_things_show_their_title_and_go_to_it() {
        let html = to_html(&format!("{} and [our plan]({})", plan().markdown(), plan().href()), Some(&looked_up()));
        assert!(html.contains(r#"<a class="item-link" href="/boards/1/pages/1?x=&quot;y&quot;">Plan &lt;b&gt;A&lt;/b&gt;</a>"#), "{html}");
        assert!(html.contains(r#"<a class="item-link" href="/boards/1/pages/1?x=&quot;y&quot;">our plan</a>"#), "{html}");
        assert!(!html.contains("item:"), "{html}");
    }

    #[test]
    fn links_to_whats_gone_say_so_without_its_title() {
        let html = to_html(&format!("{} and [the map]({})", gone().markdown(), gone().href()), Some(&looked_up()));
        assert!(html.contains(r#"<span class="item-gone" title="This was moved, deleted, or made private">No longer visible</span>"#), "{html}");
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
    fn links_to_other_things_work_in_wikis_and_the_editor() {
        let text = format!("[see [[Setup]]]({}) and [[Setup]]", plan().href());
        let html = to_wiki_html(&text, &table(), Some(&looked_up()));
        // The words inside a link aren't made a link again.
        assert_eq!(html.matches("<a ").count(), 2, "{html}");
        assert!(html.contains(r#"class="item-link""#) && html.contains(r#"href="/w/s/1""#), "{html}");
        let live = to_editor_html(&plan().markdown(), None, Some(&looked_up()));
        assert!(live.contains("Plan &lt;b&gt;A&lt;/b&gt;</a>"), "{live}");
    }

    #[test]
    fn wiki_rendering_is_as_safe_as_the_rest() {
        let html = to_wiki_html("hi <script>alert(1)</script> [[Setup]]\n\n[x](javascript:alert(1))", &table(), None);
        assert!(!html.contains("<script"));
        assert!(html.contains(r##"href="#""##));
        assert!(html.contains(r#"href="/w/s/1""#));
    }
}
