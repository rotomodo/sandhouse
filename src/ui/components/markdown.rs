//! Markdown, rendered to HTML on both sides: board pages and work item
//! descriptions. Anyone on a board can write it and everyone on it reads
//! it, so it's made safe to inject first: raw HTML shows as text, and links
//! and images only keep addresses that can't run script.

use dioxus::prelude::*;
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, html};

/// `source` as HTML, in a `.markdown` block (styled in `markdown.css`).
/// Shows `empty` in its place when there's nothing to show.
#[component]
pub fn Markdown(source: String, #[props(default)] empty: String) -> Element {
    if source.trim().is_empty() {
        return rsx! {
            div { class: "markdown markdown-empty", "{empty}" }
        };
    }
    let html = to_html(&source);
    rsx! {
        div { class: "markdown", dangerous_inner_html: "{html}" }
    }
}

/// CommonMark plus tables, strikethrough and task lists, with raw HTML
/// escaped and unsafe link and image addresses dropped.
pub fn to_html(source: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(source, options).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Link { link_type, dest_url: safe_link(dest_url), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Image { link_type, dest_url: safe_image(dest_url), title, id })
        }
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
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
/// odd (or over plain http, which browsers warn about).
fn safe_image(url: CowStr<'_>) -> CowStr<'_> {
    match scheme(&url).as_deref() {
        Some("https") => url,
        _ => CowStr::Borrowed(""),
    }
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
    fn renders_the_usual_things() {
        let html = to_html("# Plan\n\n- [x] **bold** and ~~old~~\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(html.contains("<h1>Plan</h1>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<del>old</del>"));
        assert!(html.contains("<table>"));
        assert!(html.contains("checkbox"));
    }

    #[test]
    fn raw_html_shows_as_text() {
        let html = to_html("hi <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>");
        assert!(!html.contains("<script"));
        assert!(!html.contains("<img"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn only_safe_links_and_images_survive() {
        assert!(to_html("[ok](https://example.com)").contains(r#"href="https://example.com""#));
        assert!(to_html("[ok](/boards)").contains(r#"href="/boards""#));
        assert!(to_html("[ok](notes/today)").contains(r#"href="notes/today""#));
        assert!(to_html("[mail](mailto:a@b.c)").contains(r#"href="mailto:a@b.c""#));
        assert!(to_html("[x](javascript:alert(1))").contains(r##"href="#""##));
        assert!(to_html("[x](JaVaScript:alert(1))").contains(r##"href="#""##));
        // A tab can't be in a link's address, so that one isn't a link at
        // all; `scheme` still sees through it should one get there.
        assert_eq!(scheme("java\tscript:alert(1)").as_deref(), Some("javascript"));
        assert!(to_html("[x](data:text/html,hi)").contains(r##"href="#""##));
        assert!(to_html("![x](https://example.com/a.png)").contains(r#"src="https://example.com/a.png""#));
        assert!(to_html("![x](http://example.com/a.png)").contains(r#"src="""#));
    }
}
