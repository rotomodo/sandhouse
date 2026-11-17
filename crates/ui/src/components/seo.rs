//! What a page tells search engines and link previews about itself, in the
//! server-rendered `<head>`: its title and description, its one address
//! (`rel="canonical"`, so `/p/<id>/` and `/p/<id>` count as one page), Open
//! Graph tags, and whether to leave it out of results. `Missing` is the same
//! for a page whose thing isn't there, and makes the response a 404.
//!
//! Dioxus doesn't merge `<meta>` tags, so the app sets no description of its
//! own: a page without `PageMeta` has none, rather than two.

use dioxus::prelude::*;
use serde_json::{Value, json};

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

/// Schema.org data, as the `<script type="application/ld+json">` search
/// engines read.
#[component]
fn JsonLd(data: Value) -> Element {
    let json = script_json(&data);
    rsx! {
        document::Script { r#type: "application/ld+json", "{json}" }
    }
}

/// `data` as JSON safe inside `<script>`: Dioxus writes a script's contents
/// as they are, so `<` is escaped too (it's only ever inside a string), or
/// a `</script>` in one would end the tag.
fn script_json(data: &Value) -> String {
    data.to_string().replace('<', "\\u003c")
}

/// Where a page sits, as a `BreadcrumbList`: `(name, url)` from the top.
#[cfg(not(feature = "native"))]
fn breadcrumbs(id: Option<String>, crumbs: &[(&str, &str)]) -> Value {
    let items: Vec<Value> = crumbs
        .iter()
        .enumerate()
        .map(|(at, (name, url))| json!({ "@type": "ListItem", "position": at + 1, "name": name, "item": url }))
        .collect();
    let mut list = json!({ "@type": "BreadcrumbList", "itemListElement": items });
    if let Some(id) = id {
        list["@id"] = json!(id);
    }
    list
}

/// What SandHouse is, as schema.org data search engines read for the site's
/// name and logo: `Organization` and `WebSite`. On Discover only, since
/// it's the home page (`/` redirects there).
#[component]
pub fn StructuredData() -> Element {
    let site = use_context::<SiteUrl>().0;
    rsx! {
        JsonLd { data: site_json(&site, &absolute(&site, &super::LOGO.to_string())) }
    }
}

fn site_json(site: &str, logo: &str) -> Value {
    let home = format!("{site}/");
    let org = format!("{home}#organization");
    json!({
        "@context": "https://schema.org",
        "@graph": [
            {
                "@type": "Organization",
                "@id": org,
                "name": "SandHouse",
                "url": home,
                "logo": logo,
                "description": super::DESCRIPTION,
                "parentOrganization": { "@type": "Organization", "name": "Rotomodo" },
            },
            {
                "@type": "WebSite",
                "@id": format!("{home}#website"),
                "name": "SandHouse",
                "url": home,
                "description": super::DESCRIPTION,
                "publisher": { "@id": org },
            },
        ],
    })
}

/// A blog post as schema.org data (`BlogPosting`, and where it sits:
/// `BreadcrumbList`), for its dates, author and publisher, which answer
/// engines weigh when choosing what to cite.
#[cfg(not(feature = "native"))]
#[component]
pub fn BlogPostData(post: BlogPostInfo) -> Element {
    let site = use_context::<SiteUrl>().0;
    rsx! {
        JsonLd { data: blog_post_json(&site, &absolute(&site, &super::LOGO.to_string()), &post) }
    }
}

/// The blog's index as schema.org data: a `Blog` and its posts.
#[cfg(not(feature = "native"))]
#[component]
pub fn BlogData(posts: Vec<BlogPostInfo>) -> Element {
    let site = use_context::<SiteUrl>().0;
    rsx! {
        JsonLd { data: blog_json(&site, &absolute(&site, &super::LOGO.to_string()), &posts) }
    }
}

/// SandHouse as the publisher, the same `@id` as on Discover
/// (`site_json`), with its logo, which `BlogPosting` asks for.
#[cfg(not(feature = "native"))]
fn publisher_json(site: &str, logo: &str) -> Value {
    json!({
        "@type": "Organization",
        "@id": format!("{site}/#organization"),
        "name": "SandHouse",
        "url": format!("{site}/"),
        "logo": { "@type": "ImageObject", "url": logo },
    })
}

/// One post's headline, address and dates, as a `BlogPosting`.
#[cfg(not(feature = "native"))]
fn blog_posting(site: &str, post: &BlogPostInfo) -> Value {
    json!({
        "@type": "BlogPosting",
        "headline": post.title,
        "url": absolute(site, &crate::public_paths::blog_post(&post.slug)),
        "datePublished": post.published.format("%Y-%m-%d").to_string(),
        "dateModified": post.changed().format("%Y-%m-%d").to_string(),
    })
}

#[cfg(not(feature = "native"))]
fn blog_post_json(site: &str, logo: &str, post: &BlogPostInfo) -> Value {
    let path = crate::public_paths::blog_post(&post.slug);
    let page = absolute(site, &path);
    let blog = absolute(site, &crate::public_paths::blog());
    let home = format!("{site}/");
    let mut posting = blog_posting(site, post);
    posting["@id"] = json!(absolute(site, &format!("{path}#article")));
    posting["description"] = json!(post.description);
    posting["mainEntityOfPage"] = json!(page);
    posting["inLanguage"] = json!("en");
    posting["author"] = json!({ "@type": "Person", "name": post.author });
    posting["publisher"] = publisher_json(site, logo);
    posting["isPartOf"] =
        json!({ "@type": "Blog", "@id": format!("{blog}#blog"), "name": "SandHouse blog", "url": blog });
    json!({
        "@context": "https://schema.org",
        "@graph": [posting, breadcrumbs(None, &[("SandHouse", home.as_str()), ("Blog", blog.as_str()), (post.title.as_str(), page.as_str())])],
    })
}

#[cfg(not(feature = "native"))]
fn blog_json(site: &str, logo: &str, posts: &[BlogPostInfo]) -> Value {
    let blog = absolute(site, &crate::public_paths::blog());
    let entries: Vec<Value> = posts.iter().map(|post| blog_posting(site, post)).collect();
    json!({
        "@context": "https://schema.org",
        "@type": "Blog",
        "@id": format!("{blog}#blog"),
        "name": "SandHouse blog",
        "url": blog,
        "description": BLOG_DESCRIPTION,
        "inLanguage": "en",
        "publisher": publisher_json(site, logo),
        "blogPost": entries,
    })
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
    rsx! {
        JsonLd { data: features_json(&site, &features) }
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
    rsx! {
        JsonLd { data: feature_json(&site, &feature) }
    }
}

/// SandHouse as a free app: `applicationCategory` is one Google reads, and
/// `features` (names) its `featureList`, when there's a list to give.
#[cfg(not(feature = "native"))]
fn app_json(site: &str, id: &str, category: &str, description: &str, features: &[String]) -> Value {
    let mut app = json!({
        "@type": "SoftwareApplication",
        "@id": id,
        "name": "SandHouse",
        "url": format!("{site}/"),
        "applicationCategory": category,
        "operatingSystem": "Web, macOS, Windows, Linux",
        "description": description,
        "offers": { "@type": "Offer", "price": "0", "priceCurrency": "USD" },
        "publisher": { "@id": format!("{site}/#organization") },
    });
    if !features.is_empty() {
        app["featureList"] = json!(features);
    }
    app
}

#[cfg(not(feature = "native"))]
fn features_json(site: &str, features: &[FeatureInfo]) -> Value {
    let page = absolute(site, &crate::public_paths::features());
    let list_id = format!("{page}#list");
    let items: Vec<Value> = features
        .iter()
        .enumerate()
        .map(|(at, info)| {
            json!({
                "@type": "ListItem",
                "position": at + 1,
                "name": info.name,
                "url": absolute(site, &crate::public_paths::feature(&info.slug)),
            })
        })
        .collect();
    let names: Vec<String> = features.iter().map(|info| info.name.clone()).collect();
    let app = app_json(site, &format!("{site}/#app"), "SocialNetworkingApplication", super::DESCRIPTION, &names);
    json!({
        "@context": "https://schema.org",
        "@graph": [
            {
                "@type": "CollectionPage",
                "@id": format!("{page}#page"),
                "url": page,
                "name": "SandHouse features",
                "description": FEATURES_DESCRIPTION,
                "inLanguage": "en",
                "isPartOf": { "@id": format!("{site}/#website") },
                "mainEntity": { "@id": list_id },
            },
            { "@type": "ItemList", "@id": list_id, "itemListElement": items },
            app,
        ],
    })
}

#[cfg(not(feature = "native"))]
fn feature_json(site: &str, feature: &Feature) -> Value {
    let info = &feature.info;
    let page = absolute(site, &crate::public_paths::feature(&info.slug));
    let (app_id, crumbs_id) = (format!("{page}#app"), format!("{page}#breadcrumb"));
    let home = format!("{site}/");
    let index = absolute(site, &crate::public_paths::features());
    let mut graph = vec![
        json!({
            "@type": "WebPage",
            "@id": format!("{page}#page"),
            "url": page,
            "name": info.title,
            "description": info.description,
            "inLanguage": "en",
            "isPartOf": { "@id": format!("{site}/#website") },
            "about": { "@id": app_id },
            "breadcrumb": { "@id": crumbs_id },
        }),
        app_json(site, &app_id, &feature.category, &info.description, &[]),
        breadcrumbs(
            Some(crumbs_id),
            &[("SandHouse", home.as_str()), ("Features", index.as_str()), (info.name.as_str(), page.as_str())],
        ),
    ];
    if !feature.questions.is_empty() {
        let questions: Vec<Value> = feature
            .questions
            .iter()
            .map(|question| {
                json!({
                    "@type": "Question",
                    "name": question.question,
                    "acceptedAnswer": { "@type": "Answer", "text": question.answer },
                })
            })
            .collect();
        graph.push(json!({ "@type": "FAQPage", "@id": format!("{page}#questions"), "mainEntity": questions }));
    }
    json!({ "@context": "https://schema.org", "@graph": graph })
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
    use serde_json::{Value, json};

    use super::{BLOG_DESCRIPTION, DESCRIPTION_CHARS, absolute, script_json, site_json};

    /// What a page writes, read back: the same data, and no `</script>`.
    fn written(data: &Value) -> Value {
        let json = script_json(data);
        assert!(!json.contains('<'));
        serde_json::from_str(&json).expect("valid JSON")
    }

    #[test]
    fn data_is_json_that_cant_end_its_script() {
        let data = json!({ "name": "a\"b\\c</script>\n" });
        assert_eq!(script_json(&data), r#"{"name":"a\"b\\c\u003c/script>\n"}"#);
        assert_eq!(written(&data), data);
    }

    #[test]
    fn site_data_has_the_organization_and_website() {
        let data = site_json("https://sandhouse.app", "https://sandhouse.app/assets/logo.svg");
        let graph = &data["@graph"];
        assert_eq!(graph[0]["@id"], "https://sandhouse.app/#organization");
        assert_eq!(graph[0]["url"], "https://sandhouse.app/");
        assert_eq!(graph[1]["publisher"], json!({ "@id": "https://sandhouse.app/#organization" }));
        assert_eq!(written(&data), data);
    }

    // The blog isn't in the apps (`pages::website`).
    #[cfg(not(feature = "native"))]
    #[test]
    fn blog_data_has_dates_and_where_the_post_is() {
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
        let article = &one["@graph"][0];
        assert_eq!(article["@type"], "BlogPosting");
        assert_eq!(article["@id"], "https://sandhouse.app/blog/how-to#article");
        assert_eq!(article["datePublished"], "2026-11-02");
        assert_eq!(article["dateModified"], "2026-12-01");
        assert_eq!(article["author"], json!({ "@type": "Person", "name": "Ray Malgioglio" }));
        assert_eq!(article["publisher"]["@id"], "https://sandhouse.app/#organization");
        let crumbs = &one["@graph"][1]["itemListElement"];
        assert_eq!(
            crumbs[2],
            json!({ "@type": "ListItem", "position": 3, "name": post.title, "item": article["url"] })
        );
        let all = blog_json("https://sandhouse.app", logo, &[post.clone(), post]);
        assert_eq!(all["@id"], "https://sandhouse.app/blog#blog");
        for data in [one, all] {
            assert_eq!(written(&data), data);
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
    fn feature_data_has_a_free_app_and_its_questions() {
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
        let graph = &one["@graph"];
        assert_eq!(graph[0]["@type"], "WebPage");
        assert_eq!(graph[0]["@id"], "https://sandhouse.app/features/diagrams#page");
        assert_eq!(graph[1]["applicationCategory"], "DesignApplication");
        assert_eq!(graph[1]["offers"], json!({ "@type": "Offer", "price": "0", "priceCurrency": "USD" }));
        assert_eq!(graph[2]["@id"], "https://sandhouse.app/features/diagrams#breadcrumb");
        assert_eq!(
            graph[2]["itemListElement"][1],
            json!({ "@type": "ListItem", "position": 2, "name": "Features", "item": "https://sandhouse.app/features" })
        );
        assert_eq!(
            graph[3]["mainEntity"][0],
            json!({ "@type": "Question", "name": "Free?", "acceptedAnswer": { "@type": "Answer", "text": "Yes." } })
        );
        let all = features_json("https://sandhouse.app", &[info]);
        assert_eq!(
            all["@graph"][1]["itemListElement"][0],
            json!({
                "@type": "ListItem",
                "position": 1,
                "name": "Diagrams",
                "url": "https://sandhouse.app/features/diagrams",
            })
        );
        assert_eq!(all["@graph"][2]["featureList"], json!(["Diagrams"]));
        for data in [one, all] {
            assert_eq!(written(&data), data);
        }
    }

    #[test]
    fn paths_get_the_site_and_full_urls_stay() {
        assert_eq!(absolute("https://sandhouse.app", "/p/1"), "https://sandhouse.app/p/1");
        assert_eq!(absolute("https://sandhouse.app", "https://lh3.example/a.png"), "https://lh3.example/a.png");
    }
}
