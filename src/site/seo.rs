//! `/robots.txt` and `/sitemap.xml` (with the blog and the feature pages),
//! for search engines, and the blog's Atom feed (`/blog/feed.xml`), for
//! feed readers and the crawlers that follow them. Without these the router's catch-all answered them with
//! the "not found" page.
//!
//! robots.txt keeps crawlers off pages that are only for the signed in, and
//! points at the sitemap, which lists everything anyone may read
//! (`db::sitemap`) at the addresses those pages give as canonical
//! (`ui::public_paths`).
use axum::{
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use uuid::Uuid;

use backend::{blog, db, error::ApiError, features, state::AppState};
use models::{blog::BlogPostInfo, post::PostKind, web::html_escape};
use ui::{BLOG_DESCRIPTION, public_paths};

/// Both change as boards and posts do, but needn't be fresh to the minute.
const CACHE: &str = "public, max-age=3600";

pub async fn robots(State(state): State<AppState>) -> Response {
    text("text/plain; charset=utf-8", robots_txt(&state.public_url))
}

pub async fn sitemap(State(state): State<AppState>) -> Result<Response, ApiError> {
    let public = db::sitemap::public(&state.db).await?;
    let mut entries: Vec<(String, Option<DateTime<Utc>>)> =
        public_paths::fixed().into_iter().map(|path| (path, None)).collect();
    entries.extend(public.boards.into_iter().map(|(id, at)| (public_paths::board(id), Some(at))));
    entries.extend(kind_pages(&public.posts).into_iter().map(|(kind, at)| (public_paths::kind(kind), Some(at))));
    entries.extend(public.posts.into_iter().map(|(id, _, at)| (public_paths::post(id), Some(at))));
    entries.extend(
        public.wiki_pages.into_iter().map(|(space, page, at)| (public_paths::wiki_page(space, page), Some(at))),
    );
    entries
        .extend(public.items.into_iter().filter_map(|(kind, id, at)| Some((public_paths::item(kind, id)?, Some(at)))));
    entries.extend(blog_entries());
    entries.extend(feature_entries());
    Ok(text("application/xml; charset=utf-8", sitemap_xml(&state.public_url, &entries)))
}

/// The blog's index (changed when its newest post did) and each post.
fn blog_entries() -> Vec<(String, Option<DateTime<Utc>>)> {
    let posts = blog::posts();
    let newest = posts.iter().map(|post| midnight(post.changed())).max();
    let mut entries = vec![(public_paths::blog(), newest)];
    entries.extend(posts.iter().map(|post| (public_paths::blog_post(&post.slug), Some(midnight(post.changed())))));
    entries
}

/// The feature pages' index and each feature. They change with the
/// release, not on their own, so no `lastmod`.
fn feature_entries() -> Vec<(String, Option<DateTime<Utc>>)> {
    let mut entries = vec![(public_paths::features(), None)];
    entries.extend(features::features().into_iter().map(|feature| (public_paths::feature(&feature.slug), None)));
    entries
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    date.and_time(NaiveTime::MIN).and_utc()
}

pub async fn blog_feed(State(state): State<AppState>) -> Response {
    text("application/atom+xml; charset=utf-8", atom(&state.public_url, &blog::posts()))
}

/// The blog as an Atom feed: each post's title, address, author, dates and
/// description, newest first. The feed's own author is SandHouse, which
/// each entry's overrides.
fn atom(site: &str, posts: &[BlogPostInfo]) -> String {
    let stamp = |date: NaiveDate| midnight(date).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let blog = html_escape(&format!("{site}{}", public_paths::blog()));
    let updated =
        posts.iter().map(BlogPostInfo::changed).max().map(stamp).unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>SandHouse blog</title>
  <subtitle>{}</subtitle>
  <link href="{blog}"/>
  <link rel="self" href="{}"/>
  <id>{blog}</id>
  <updated>{updated}</updated>
  <author><name>SandHouse</name></author>
"#,
        html_escape(BLOG_DESCRIPTION),
        html_escape(&format!("{site}/blog/feed.xml")),
    );
    for post in posts {
        let url = html_escape(&format!("{site}{}", public_paths::blog_post(&post.slug)));
        out.push_str(&format!(
            "  <entry>\n    <title>{}</title>\n    <link href=\"{url}\"/>\n    <id>{url}</id>\n    <author><name>{}</name></author>\n    <published>{}</published>\n    <updated>{}</updated>\n    <summary>{}</summary>\n  </entry>\n",
            html_escape(&post.title),
            html_escape(&post.author),
            stamp(post.published),
            stamp(post.changed()),
            html_escape(&post.description),
        ));
    }
    out.push_str("</feed>\n");
    out
}

/// How many open posts a kind needs before its Discover page is listed: one
/// or two make a thin page, and an empty one is `noindex`.
const KIND_PAGE_POSTS: usize = 3;

/// The kinds with a Discover page worth listing, each with its newest
/// post's time, in `PostKind::OFFERED` order.
fn kind_pages(posts: &[(Uuid, PostKind, DateTime<Utc>)]) -> Vec<(PostKind, DateTime<Utc>)> {
    PostKind::OFFERED
        .into_iter()
        .filter_map(|kind| {
            let times: Vec<_> = posts.iter().filter(|(_, of, _)| *of == kind).map(|(_, _, at)| *at).collect();
            (times.len() >= KIND_PAGE_POSTS).then(|| (kind, times.into_iter().max().unwrap()))
        })
        .collect()
}

fn text(content_type: &'static str, body: String) -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
        (header::CACHE_CONTROL, HeaderValue::from_static(CACHE)),
    ];
    (headers, body).into_response()
}

/// Pages only for the signed in, or only useful to them. They'd show a
/// crawler a sign-in prompt at best. `$` ends a pattern, so `/post$` is
/// the composer and not `/posts…`.
const DISALLOW: &[&str] = &[
    "/account",
    "/admin",
    "/api/auth/",
    "/api/health",
    "/boards/new",
    "/forgot",
    "/friends",
    "/inbox",
    "/mcp",
    "/messages",
    "/oauth/",
    "/post$",
    "/post?",
    "/reset",
    "/signin",
    "/signup",
    "/welcome",
];

fn robots_txt(site: &str) -> String {
    let mut out = String::from("User-agent: *\n");
    for path in DISALLOW {
        out.push_str(&format!("Disallow: {path}\n"));
    }
    out.push_str(&format!("\nSitemap: {site}/sitemap.xml\n"));
    out
}

/// One `<url>` per `(path, last changed)`, at `site`.
fn sitemap_xml(site: &str, entries: &[(String, Option<DateTime<Utc>>)]) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
"#,
    );
    for (path, changed) in entries {
        out.push_str(&format!("  <url><loc>{}</loc>", html_escape(&format!("{site}{path}"))));
        if let Some(changed) = changed {
            out.push_str(&format!("<lastmod>{}</lastmod>", changed.format("%Y-%m-%dT%H:%M:%SZ")));
        }
        out.push_str("</url>\n");
    }
    out.push_str("</urlset>\n");
    out
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn robots_points_at_the_sitemap_and_leaves_public_pages_open() {
        let robots = robots_txt("https://sandhouse.app");
        assert!(robots.contains("Sitemap: https://sandhouse.app/sitemap.xml"));
        assert!(robots.contains("Disallow: /messages\n"));
        for public in ["/p/", "/boards/", "/w/", "/discover", "/docs", "/u/"] {
            assert!(!robots.lines().any(|line| line == format!("Disallow: {public}")), "{public} stays crawlable");
        }
    }

    #[test]
    fn kinds_are_listed_once_they_have_a_few_posts() {
        let at = |hour| Utc.with_ymd_and_hms(2026, 10, 27, hour, 0, 0).unwrap();
        let posts: Vec<_> = [
            (PostKind::Game, 1),
            (PostKind::Game, 3),
            (PostKind::Game, 2),
            (PostKind::Art, 1),
            (PostKind::App, 1),
            (PostKind::App, 2),
        ]
        .into_iter()
        .map(|(kind, hour)| (Uuid::new_v4(), kind, at(hour)))
        .collect();
        // Two apps aren't enough, and art isn't offered.
        assert_eq!(kind_pages(&posts), [(PostKind::Game, at(3))]);
        assert_eq!(public_paths::kind(PostKind::Game), "/discover?kind=game");
    }

    #[test]
    fn the_blog_is_in_the_sitemap_and_its_feed() {
        let paths: Vec<String> = blog_entries().into_iter().map(|(path, _)| path).collect();
        assert_eq!(paths[0], "/blog");
        let posts = blog::posts();
        assert_eq!(paths.len(), posts.len() + 1);
        let feed = atom("https://sandhouse.app", &posts);
        assert!(feed.contains(r#"<link rel="self" href="https://sandhouse.app/blog/feed.xml"/>"#));
        for post in &posts {
            assert!(feed.contains(&format!("<id>https://sandhouse.app/blog/{}</id>", post.slug)));
        }
        assert!(feed.trim_end().ends_with("</feed>"));
    }

    #[test]
    fn the_feature_pages_are_in_the_sitemap() {
        let paths: Vec<String> = feature_entries().into_iter().map(|(path, _)| path).collect();
        assert_eq!(paths[0], "/features");
        assert_eq!(paths.len(), features::features().len() + 1);
        assert!(paths.contains(&"/features/flash-cards".to_owned()));
    }

    /// A post's or feature page's links to the site go to pages that are
    /// there: Discover, the help centre's articles, About, the policies,
    /// the downloads, a post, a feature, or signing up.
    #[test]
    fn blog_and_feature_links_go_somewhere() {
        let mut known = public_paths::fixed();
        known.extend(blog_entries().into_iter().map(|(path, _)| path));
        known.extend(feature_entries().into_iter().map(|(path, _)| path));
        known.extend(["/signup".to_owned(), "/signin".to_owned()]);
        for (slug, body) in blog::bodies().chain(features::bodies()) {
            for piece in body.split("](/").skip(1) {
                let link = format!("/{}", &piece[..piece.find(')').unwrap()]);
                let path = link.split(['#', '?']).next().unwrap();
                assert!(known.iter().any(|known| known == path), "{slug}: {link} isn't a page");
            }
        }
    }

    #[test]
    fn sitemaps_list_full_addresses_escaped_with_dates_when_known() {
        let at = Utc.with_ymd_and_hms(2026, 10, 27, 3, 31, 27).unwrap();
        let xml =
            sitemap_xml("https://sandhouse.app", &[("/discover".into(), None), ("/p/1?a=b&c=d".into(), Some(at))]);
        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
        assert!(xml.contains("<url><loc>https://sandhouse.app/discover</loc></url>"));
        assert!(
            xml.contains("<loc>https://sandhouse.app/p/1?a=b&amp;c=d</loc><lastmod>2026-10-27T03:31:27Z</lastmod>")
        );
        assert!(xml.trim_end().ends_with("</urlset>"));
    }
}
