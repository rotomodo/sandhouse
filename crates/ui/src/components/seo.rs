//! What a page tells search engines and link previews about itself, in the
//! server-rendered `<head>`: its title and description, its one address
//! (`rel="canonical"`, so `/p/<id>/` and `/p/<id>` count as one page), Open
//! Graph tags, and whether to leave it out of results. `Missing` is the same
//! for a page whose thing isn't there, and makes the response a 404.
//!
//! Dioxus doesn't merge `<meta>` tags, so the app sets no description of its
//! own: a page without `PageMeta` has none, rather than two.

use dioxus::prelude::*;

#[cfg(not(feature = "native"))]
use models::{
    blog::BlogPostInfo,
    feature::{Feature, FeatureInfo},
};

/// Where the site lives (`api::public_url`), without a trailing slash,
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
    return api::public_url();
    // The native apps have no server rendering to hand them the value.
    #[cfg(all(feature = "native", not(feature = "server")))]
    return crate::native::server_url().to_owned();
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

/// A blog post as schema.org data (`BlogPosting`, and where it sits:
/// `BreadcrumbList`), for its dates, author and publisher, which answer
/// engines weigh when choosing what to cite.
#[cfg(not(feature = "native"))]
#[component]
pub fn BlogPostData(post: BlogPostInfo) -> Element {
    let site = use_context::<SiteUrl>().0;
    let json = blog_post_json(&site, &absolute(&site, &super::LOGO.to_string()), &post);
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

/// The blog's index as schema.org data: a `Blog` and its posts.
#[cfg(not(feature = "native"))]
#[component]
pub fn BlogData(posts: Vec<BlogPostInfo>) -> Element {
    let site = use_context::<SiteUrl>().0;
    let json = blog_json(&site, &absolute(&site, &super::LOGO.to_string()), &posts);
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

/// SandHouse as the publisher, the same `@id` as on Discover
/// (`site_json`), with its logo, which `BlogPosting` asks for.
#[cfg(not(feature = "native"))]
fn publisher_json(site: &str, logo: &str) -> String {
    let id = json_string(&format!("{site}/#organization"));
    let (home, logo) = (json_string(&format!("{site}/")), json_string(logo));
    format!(r#"{{"@type":"Organization","@id":{id},"name":"SandHouse","url":{home},"logo":{{"@type":"ImageObject","url":{logo}}}}}"#)
}

/// One post's headline, address and dates, as `BlogPosting` fields.
#[cfg(not(feature = "native"))]
fn post_fields(site: &str, post: &BlogPostInfo) -> String {
    let url = json_string(&absolute(site, &crate::public_paths::blog_post(&post.slug)));
    let headline = json_string(&post.title);
    let (published, changed) = (post.published.format("%Y-%m-%d"), post.changed().format("%Y-%m-%d"));
    format!(r#""headline":{headline},"url":{url},"datePublished":"{published}","dateModified":"{changed}""#)
}

#[cfg(not(feature = "native"))]
fn blog_post_json(site: &str, logo: &str, post: &BlogPostInfo) -> String {
    let path = crate::public_paths::blog_post(&post.slug);
    let id = json_string(&absolute(site, &format!("{path}#article")));
    let page = json_string(&absolute(site, &path));
    let blog = json_string(&absolute(site, &crate::public_paths::blog()));
    let blog_id = json_string(&absolute(site, &format!("{}#blog", crate::public_paths::blog())));
    let home = json_string(&format!("{site}/"));
    let description = json_string(&post.description);
    let author = json_string(&post.author);
    let (fields, publisher, title) = (post_fields(site, post), publisher_json(site, logo), json_string(&post.title));
    format!(
        r#"{{"@context":"https://schema.org","@graph":[{{"@type":"BlogPosting","@id":{id},{fields},"description":{description},"mainEntityOfPage":{page},"inLanguage":"en","author":{{"@type":"Person","name":{author}}},"publisher":{publisher},"isPartOf":{{"@type":"Blog","@id":{blog_id},"name":"SandHouse blog","url":{blog}}}}},{{"@type":"BreadcrumbList","itemListElement":[{{"@type":"ListItem","position":1,"name":"SandHouse","item":{home}}},{{"@type":"ListItem","position":2,"name":"Blog","item":{blog}}},{{"@type":"ListItem","position":3,"name":{title},"item":{page}}}]}}]}}"#
    )
}

#[cfg(not(feature = "native"))]
fn blog_json(site: &str, logo: &str, posts: &[BlogPostInfo]) -> String {
    let blog = json_string(&absolute(site, &crate::public_paths::blog()));
    let blog_id = json_string(&absolute(site, &format!("{}#blog", crate::public_paths::blog())));
    let description = json_string(BLOG_DESCRIPTION);
    let entries: Vec<String> = posts.iter().map(|post| format!(r#"{{"@type":"BlogPosting",{}}}"#, post_fields(site, post))).collect();
    let (entries, publisher) = (entries.join(","), publisher_json(site, logo));
    format!(
        r#"{{"@context":"https://schema.org","@type":"Blog","@id":{blog_id},"name":"SandHouse blog","url":{blog},"description":{description},"inLanguage":"en","publisher":{publisher},"blogPost":[{entries}]}}"#
    )
}

/// What the blog is, for its index's description and its data.
pub const BLOG_DESCRIPTION: &str = "Guides from SandHouse on finding collaborators and cofounders, and on working on projects together: research papers, apps, games and AI assistants.";

/// What the feature pages are, for their index's description and its data.
#[cfg(not(feature = "native"))]
pub const FEATURES_DESCRIPTION: &str = "Everything in SandHouse, free: Discover, boards with chat and voice, live co-edited pages and wikis, todos, flash cards, diagrams, slides, LaTeX and MCP.";

/// The feature pages' index as schema.org data: the page, the list of
/// features on it, and SandHouse as a free `SoftwareApplication` with
/// every feature in its `featureList`.
#[cfg(not(feature = "native"))]
#[component]
pub fn FeaturesData(features: Vec<FeatureInfo>) -> Element {
    let site = use_context::<SiteUrl>().0;
    let json = features_json(&site, &features);
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

/// A feature's page as schema.org data: the `WebPage`, SandHouse as a free
/// `SoftwareApplication` in the feature's category, where the page sits
/// (`BreadcrumbList`), and its questions (`FAQPage`), which answer engines
/// quote.
#[cfg(not(feature = "native"))]
#[component]
pub fn FeatureData(feature: Feature) -> Element {
    let site = use_context::<SiteUrl>().0;
    let json = feature_json(&site, &feature);
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

/// SandHouse as a free app: `applicationCategory` is one Google reads, and
/// `features` (names) its `featureList`, when there's a list to give.
#[cfg(not(feature = "native"))]
fn app_json(site: &str, id: &str, category: &str, description: &str, features: &[String]) -> String {
    let (id, home) = (json_string(id), json_string(&format!("{site}/")));
    let org = json_string(&format!("{site}/#organization"));
    let (category, description) = (json_string(category), json_string(description));
    let list = if features.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = features.iter().map(|name| json_string(name)).collect();
        format!(r#","featureList":[{}]"#, names.join(","))
    };
    format!(
        r#"{{"@type":"SoftwareApplication","@id":{id},"name":"SandHouse","url":{home},"applicationCategory":{category},"operatingSystem":"Web, macOS, Windows, Linux","description":{description},"offers":{{"@type":"Offer","price":"0","priceCurrency":"USD"}},"publisher":{{"@id":{org}}}{list}}}"#
    )
}

#[cfg(not(feature = "native"))]
fn features_json(site: &str, features: &[FeatureInfo]) -> String {
    let path = crate::public_paths::features();
    let page = absolute(site, &path);
    let (page_id, list_id) = (json_string(&format!("{page}#page")), json_string(&format!("{page}#list")));
    let website = json_string(&format!("{site}/#website"));
    let description = json_string(FEATURES_DESCRIPTION);
    let items: Vec<String> = features
        .iter()
        .enumerate()
        .map(|(at, feature)| {
            let url = json_string(&absolute(site, &crate::public_paths::feature(&feature.slug)));
            format!(r#"{{"@type":"ListItem","position":{},"name":{},"url":{url}}}"#, at + 1, json_string(&feature.name))
        })
        .collect();
    let names: Vec<String> = features.iter().map(|feature| feature.name.clone()).collect();
    let app = app_json(site, &format!("{site}/#app"), "SocialNetworkingApplication", super::DESCRIPTION, &names);
    let (page, items) = (json_string(&page), items.join(","));
    format!(
        r#"{{"@context":"https://schema.org","@graph":[{{"@type":"CollectionPage","@id":{page_id},"url":{page},"name":"SandHouse features","description":{description},"inLanguage":"en","isPartOf":{{"@id":{website}}},"mainEntity":{{"@id":{list_id}}}}},{{"@type":"ItemList","@id":{list_id},"itemListElement":[{items}]}},{app}]}}"#
    )
}

#[cfg(not(feature = "native"))]
fn feature_json(site: &str, feature: &Feature) -> String {
    let info = &feature.info;
    let page = absolute(site, &crate::public_paths::feature(&info.slug));
    let (page_id, app_id) = (format!("{page}#page"), format!("{page}#app"));
    let crumbs_id = json_string(&format!("{page}#breadcrumb"));
    let website = json_string(&format!("{site}/#website"));
    let app = app_json(site, &app_id, &feature.category, &info.description, &[]);
    let (page_id, app_id) = (json_string(&page_id), json_string(&app_id));
    let index = json_string(&absolute(site, &crate::public_paths::features()));
    let home = json_string(&format!("{site}/"));
    let (title, name, description) =
        (json_string(&info.title), json_string(&info.name), json_string(&info.description));
    let questions: Vec<String> = feature
        .questions
        .iter()
        .map(|question| {
            format!(
                r#"{{"@type":"Question","name":{},"acceptedAnswer":{{"@type":"Answer","text":{}}}}}"#,
                json_string(&question.question),
                json_string(&question.answer)
            )
        })
        .collect();
    let faq = if questions.is_empty() {
        String::new()
    } else {
        format!(
            r#",{{"@type":"FAQPage","@id":{},"mainEntity":[{}]}}"#,
            json_string(&format!("{page}#questions")),
            questions.join(",")
        )
    };
    let page = json_string(&page);
    format!(
        r#"{{"@context":"https://schema.org","@graph":[{{"@type":"WebPage","@id":{page_id},"url":{page},"name":{title},"description":{description},"inLanguage":"en","isPartOf":{{"@id":{website}}},"about":{{"@id":{app_id}}},"breadcrumb":{{"@id":{crumbs_id}}}}},{app},{{"@type":"BreadcrumbList","@id":{crumbs_id},"itemListElement":[{{"@type":"ListItem","position":1,"name":"SandHouse","item":{home}}},{{"@type":"ListItem","position":2,"name":"Features","item":{index}}},{{"@type":"ListItem","position":3,"name":{name},"item":{page}}}]}}{faq}]}}"#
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
    use super::{BLOG_DESCRIPTION, DESCRIPTION_CHARS, absolute, json_string, site_json};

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

    // The blog isn't in the apps (`pages::website`).
    #[cfg(not(feature = "native"))]
    #[test]
    fn blog_data_is_json_with_dates_and_where_the_post_is() {
        use chrono::NaiveDate;
        use models::blog::BlogPostInfo;

        use super::{blog_json, blog_post_json};

        let post = BlogPostInfo {
            slug: "how-to".into(),
            title: "How to \"quote\" </script>".into(),
            author: "Ray Malgioglio".into(),
            description: "Steps.".into(),
            published: NaiveDate::from_ymd_opt(2026, 11, 2).unwrap(),
            updated: NaiveDate::from_ymd_opt(2026, 12, 1),
        };
        let logo = "https://sandhouse.app/assets/logo.svg";
        let one = blog_post_json("https://sandhouse.app", logo, &post);
        assert!(one.contains(r#""@type":"BlogPosting","@id":"https://sandhouse.app/blog/how-to#article""#));
        assert!(one.contains(r#""datePublished":"2026-11-02","dateModified":"2026-12-01""#));
        assert!(one.contains(r#""author":{"@type":"Person","name":"Ray Malgioglio"}"#));
        assert!(one.contains(r#""publisher":{"@type":"Organization","@id":"https://sandhouse.app/#organization""#));
        assert!(!one.contains("</script>"));
        let all = blog_json("https://sandhouse.app", logo, &[post.clone(), post]);
        assert!(all.contains(r#""@id":"https://sandhouse.app/blog#blog""#));
        #[cfg(feature = "server")]
        for json in [one, all] {
            serde_json::from_str::<serde_json::Value>(&json).expect("valid JSON");
        }
    }

    #[test]
    fn the_blogs_description_fits() {
        assert!(BLOG_DESCRIPTION.chars().count() <= DESCRIPTION_CHARS);
    }

    #[cfg(not(feature = "native"))]
    #[test]
    fn the_feature_pages_description_fits() {
        assert!(super::FEATURES_DESCRIPTION.chars().count() <= DESCRIPTION_CHARS);
    }

    // The feature pages aren't in the apps either.
    #[cfg(not(feature = "native"))]
    #[test]
    fn feature_data_is_json_with_a_free_app_and_its_questions() {
        use models::feature::{Feature, FeatureInfo, Question};

        use super::{feature_json, features_json};

        let info = FeatureInfo {
            slug: "diagrams".into(),
            name: "Diagrams".into(),
            title: "Free \"diagram\" editor </script>".into(),
            description: "Draw.".into(),
        };
        let feature = Feature {
            info: info.clone(),
            heading: "Draw".into(),
            lead: "Together.".into(),
            category: "DesignApplication".into(),
            body: "## Draw".into(),
            questions: vec![Question { question: "Free?".into(), answer: "Yes.".into() }],
            previous: None,
            next: None,
        };
        let one = feature_json("https://sandhouse.app", &feature);
        assert!(one.contains(r#""@type":"WebPage","@id":"https://sandhouse.app/features/diagrams#page""#));
        assert!(one.contains(r#""applicationCategory":"DesignApplication""#));
        assert!(one.contains(r#""offers":{"@type":"Offer","price":"0","priceCurrency":"USD"}"#));
        assert!(one.contains(r#""@type":"Question","name":"Free?","acceptedAnswer":{"@type":"Answer","text":"Yes."}"#));
        assert!(one.contains(r#""name":"Features","item":"https://sandhouse.app/features""#));
        assert!(!one.contains("</script>"));
        let all = features_json("https://sandhouse.app", &[info]);
        assert!(all.contains(
            r#""@type":"ListItem","position":1,"name":"Diagrams","url":"https://sandhouse.app/features/diagrams""#
        ));
        assert!(all.contains(r#""featureList":["Diagrams"]"#));
        #[cfg(feature = "server")]
        for json in [one, all] {
            serde_json::from_str::<serde_json::Value>(&json).expect("valid JSON");
        }
    }

    #[test]
    fn paths_get_the_site_and_full_urls_stay() {
        assert_eq!(absolute("https://sandhouse.app", "/p/1"), "https://sandhouse.app/p/1");
        assert_eq!(absolute("https://sandhouse.app", "https://lh3.example/a.png"), "https://lh3.example/a.png");
    }
}
