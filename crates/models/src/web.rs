//! What everything that writes HTML or follows links shares: escaping text
//! for HTML (`html_escape`), reading a URL's scheme as a browser does
//! (`scheme`, `LINK_SCHEMES`), and checking a typed web address (`WebUrl`).
//! The Markdown renderer, the PDF service, mail and the server's own pages
//! all use these, so they agree on what's safe.

use url::Url;

/// `text`, safe inside HTML (or XML) text or a quoted attribute: `&`, `<`,
/// `>`, `"` and `'` as entities.
pub fn html_escape(text: &str) -> String {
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

/// The schemes a link may have, wherever one is shown (`javascript:`,
/// `data:` and the rest go nowhere).
pub const LINK_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// Whether a link with `scheme` (as `scheme` reads it) may be followed.
pub fn is_link_scheme(scheme: &str) -> bool {
    LINK_SCHEMES.contains(&scheme)
}

/// The URL's scheme, lowercased, if it has one: what comes before a `:`
/// that's ahead of any `/`, `?` or `#`. Browsers ignore whitespace and
/// control characters in a scheme (`java\tscript:`), so those are skipped
/// here too, and anything else odd counts as a scheme to refuse.
pub fn scheme(url: &str) -> Option<String> {
    let end = url.find([':', '/', '?', '#'])?;
    if !url[end..].starts_with(':') {
        return None;
    }
    let scheme: String = url[..end].chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    Some(scheme.to_ascii_lowercase())
}

/// A whole web address as someone typed it: `http://` or `https://`, a
/// host, and nothing a browser or an HTML attribute would read another
/// way (spaces, control characters, `"`, `<`, `>`, `` ` ``, `\`). Checked
/// with the `url` crate, but what's kept is the text as typed.
#[derive(Clone, Debug)]
pub struct WebUrl(Url);

impl WebUrl {
    pub fn parse(text: &str) -> Option<WebUrl> {
        let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '`' | '\\');
        if text.chars().any(odd) {
            return None;
        }
        let url = Url::parse(text).ok()?;
        let web = matches!(url.scheme(), "http" | "https") && url.host().is_some();
        web.then_some(WebUrl(url))
    }

    pub fn is_https(&self) -> bool {
        self.0.scheme() == "https"
    }

    pub fn url(&self) -> &Url {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_everything_that_ends_text_or_an_attribute() {
        assert_eq!(
            html_escape(r#"<a href="x">Tom & Jerry's</a>"#),
            "&lt;a href=&quot;x&quot;&gt;Tom &amp; Jerry&#39;s&lt;/a&gt;"
        );
        assert_eq!(html_escape("plain"), "plain");
    }

    #[test]
    fn schemes_read_as_browsers_read_them() {
        assert_eq!(scheme("HTTPS://example.com").as_deref(), Some("https"));
        assert_eq!(scheme("java\tscript:alert(1)").as_deref(), Some("javascript"));
        assert_eq!(scheme("/api/x:y"), None);
        assert_eq!(scheme("#top"), None);
        assert!(is_link_scheme("mailto"));
        assert!(!is_link_scheme("javascript"));
    }

    #[test]
    fn web_urls_are_whole_and_plain() {
        assert!(WebUrl::parse("https://example.com/a.jpg").is_some_and(|url| url.is_https()));
        assert!(WebUrl::parse("http://example.com").is_some_and(|url| !url.is_https()));
        assert!(WebUrl::parse("https://en.wikipedia.org/wiki/Ender's_Game").is_some());
        for text in [
            "https://",
            "https://example.com/a b.jpg",
            "https://example.com/\"onerror=x",
            "https://example.com/\n",
            "javascript:alert(1)",
            "ftp://example.com",
            "example.com",
            "/api/board-files/x",
        ] {
            assert!(WebUrl::parse(text).is_none(), "{text:?}");
        }
    }
}
