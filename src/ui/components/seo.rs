//! What a page tells search engines and link previews about itself, in the
//! server-rendered `<head>`: its title and description, its one address
//! (`rel="canonical"`, so `/p/<id>/` and `/p/<id>` count as one page), Open
//! Graph tags, and whether to leave it out of results. `Missing` is the same
//! for a page whose thing isn't there, and makes the response a 404.
//!
//! Dioxus doesn't merge `<meta>` tags, so the app sets no description of its
//! own: a page without `PageMeta` has none, rather than two.

use dioxus::prelude::*;

/// Where the site lives (`server::public_url`), without a trailing slash,
/// for the absolute addresses canonical links and Open Graph need.
#[derive(Clone, PartialEq)]
struct SiteUrl(String);

/// Shares the site's address with every page. Called once, by `App`; the
/// server reads it and the browser gets the server's answer.
pub fn use_site_url_provider() {
    let url = use_server_cached(site_url);
    use_context_provider(|| SiteUrl(url));
}

fn site_url() -> String {
    #[cfg(feature = "server")]
    return crate::server::public_url();
    // The native apps have no server rendering to hand them the value.
    #[cfg(all(feature = "native", not(feature = "server")))]
    return crate::ui::native::server_url().to_owned();
    // Never runs: `use_server_cached` hands the browser the server's value.
    #[cfg(not(any(feature = "server", feature = "native")))]
    String::new()
}

/// `path` on this site, or `path` itself if it's already a full URL (an
/// avatar from Google, say).
fn absolute(site: &str, path: &str) -> String {
    if path.starts_with("https://") || path.starts_with("http://") { path.to_owned() } else { format!("{site}{path}") }
}

/// How long a description gets before it's cut, about what results show.
pub const DESCRIPTION_CHARS: usize = 155;

#[component]
pub fn PageMeta(
    /// The tab's title, and the link preview's.
    title: String,
    /// Plain text, at most `DESCRIPTION_CHARS` (see `wiki::excerpt`); none
    /// when empty.
    #[props(default)]
    description: String,
    /// The page's own address, from `ui::address`, whatever address it was
    /// reached by.
    path: String,
    /// The link preview's picture, if there's one worth showing.
    #[props(default)]
    image: Option<String>,
    /// Keep it out of search results (private boards, searches).
    #[props(default)]
    noindex: bool,
    /// Open Graph's type: "website", "article" or "profile".
    #[props(default = "website")]
    kind: &'static str,
    /// What a shared link's preview says, when it should be shorter than
    /// what search results get: `(title, description)`. Discover's is the
    /// name and the tagline, while results get the full description.
    #[props(default)]
    share: Option<(String, String)>,
) -> Element {
    let site = use_context::<SiteUrl>().0;
    let url = absolute(&site, &path);
    let image = image.map(|image| absolute(&site, &image));
    let card = if image.is_some() { "summary_large_image" } else { "summary" };
    let (share_title, share_description) = share.unwrap_or_else(|| (title.clone(), description.clone()));
    rsx! {
        document::Title { "{title}" }
        document::Link { rel: "canonical", href: "{url}" }
        if !description.is_empty() {
            document::Meta { name: "description", content: "{description}" }
        }
        if !share_description.is_empty() {
            document::Meta { property: "og:description", content: "{share_description}" }
        }
        document::Meta { property: "og:title", content: "{share_title}" }
        document::Meta { property: "og:url", content: "{url}" }
        document::Meta { property: "og:type", content: kind }
        document::Meta { property: "og:site_name", content: "SandHouse" }
        if let Some(image) = image {
            document::Meta { property: "og:image", content: "{image}" }
        }
        document::Meta { name: "twitter:card", content: card }
        if noindex {
            document::Meta { name: "robots", content: "noindex" }
        }
    }
}

/// What SandHouse is, as schema.org data search engines read for the site's
/// name and logo: `Organization` and `WebSite`. On Discover only, since
/// it's the home page (`/` redirects there).
#[component]
pub fn StructuredData() -> Element {
    let site = use_context::<SiteUrl>().0;
    let json = site_json(&site, &absolute(&site, &super::LOGO.to_string()));
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

fn site_json(site: &str, logo: &str) -> String {
    let home = format!("{site}/");
    let org = json_string(&format!("{home}#organization"));
    let web = json_string(&format!("{home}#website"));
    let (home, logo) = (json_string(&home), json_string(logo));
    let (name, description) = (json_string("SandHouse"), json_string(super::DESCRIPTION));
    let parent = json_string("Rotomodo");
    format!(
        r#"{{"@context":"https://schema.org","@graph":[{{"@type":"Organization","@id":{org},"name":{name},"url":{home},"logo":{logo},"description":{description},"parentOrganization":{{"@type":"Organization","name":{parent}}}}},{{"@type":"WebSite","@id":{web},"name":{name},"url":{home},"description":{description},"publisher":{{"@id":{org}}}}}]}}"#
    )
}

/// `text` as a JSON string, safe inside `<script>`: Dioxus writes a
/// script's contents as they are, so `<` is escaped too, or a `</script>`
/// in it would end the tag.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// For a page whose thing isn't there (a deleted post, a mistyped
/// address): its title, kept out of results, and a 404 so search engines
/// drop the address instead of indexing "not here" as a page.
#[component]
pub fn Missing(title: String) -> Element {
    // Read once the page's data has loaded (streaming is off), so a
    // branch rendered after a lookup still sets it. The browser has no
    // response to change.
    #[cfg(feature = "server")]
    dioxus::fullstack::FullstackContext::commit_http_status(StatusCode::NOT_FOUND, None);
    rsx! {
        document::Title { "{title}" }
        document::Meta { name: "robots", content: "noindex" }
    }
}

#[cfg(test)]
mod tests {
    use super::{absolute, json_string, site_json};

    #[test]
    fn site_data_is_json_that_cant_end_its_script() {
        assert_eq!(json_string("a\"b\\c</script>\n"), r#""a\"b\\c\u003c/script>\u000a""#);
        let json = site_json("https://sandhouse.app", "https://sandhouse.app/assets/logo.svg");
        assert!(json.contains(r#""@id":"https://sandhouse.app/#organization""#));
        assert!(json.contains(r#""url":"https://sandhouse.app/""#));
        assert!(json.contains(r#""publisher":{"@id":"https://sandhouse.app/#organization"}"#));
        #[cfg(feature = "server")]
        serde_json::from_str::<serde_json::Value>(&json).expect("valid JSON");
    }

    #[test]
    fn paths_get_the_site_and_full_urls_stay() {
        assert_eq!(absolute("https://sandhouse.app", "/p/1"), "https://sandhouse.app/p/1");
        assert_eq!(absolute("https://sandhouse.app", "https://lh3.example/a.png"), "https://lh3.example/a.png");
    }
}
