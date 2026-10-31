//! `/robots.txt` and `/sitemap.xml`, for search engines. Without these the
//! router's catch-all answered both with the "not found" page.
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
use chrono::{DateTime, Utc};
use uuid::Uuid;

use models::post::PostKind;
use backend::{db, error::ApiError, state::AppState};
use ui::public_paths;

/// Both change as boards and posts do, but needn't be fresh to the minute.
const CACHE: &str = "public, max-age=3600";

pub async fn robots(State(state): State<AppState>) -> Response {
    text("text/plain; charset=utf-8", robots_txt(&state.public_url))
}

pub async fn sitemap(State(state): State<AppState>) -> Result<Response, ApiError> {
    let public = db::sitemap::public(&state.db).await?;
    let mut entries: Vec<(String, Option<DateTime<Utc>>)> = public_paths::fixed().into_iter().map(|path| (path, None)).collect();
    entries.extend(public.boards.into_iter().map(|(id, at)| (public_paths::board(id), Some(at))));
    entries.extend(kind_pages(&public.posts).into_iter().map(|(kind, at)| (public_paths::kind(kind), Some(at))));
    entries.extend(public.posts.into_iter().map(|(id, _, at)| (public_paths::post(id), Some(at))));
    entries.extend(public.wiki_pages.into_iter().map(|(space, page, at)| (public_paths::wiki_page(space, page), Some(at))));
    entries.extend(public.items.into_iter().filter_map(|(kind, id, at)| Some((public_paths::item(kind, id)?, Some(at)))));
    Ok(text("application/xml; charset=utf-8", sitemap_xml(&state.public_url, &entries)))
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
    let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
"#);
    for (path, changed) in entries {
        out.push_str(&format!("  <url><loc>{}</loc>", escape(&format!("{site}{path}"))));
        if let Some(changed) = changed {
            out.push_str(&format!("<lastmod>{}</lastmod>", changed.format("%Y-%m-%dT%H:%M:%SZ")));
        }
        out.push_str("</url>\n");
    }
    out.push_str("</urlset>\n");
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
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
        let posts: Vec<_> = [(PostKind::Game, 1), (PostKind::Game, 3), (PostKind::Game, 2), (PostKind::Art, 1), (PostKind::App, 1), (PostKind::App, 2)]
            .into_iter()
            .map(|(kind, hour)| (Uuid::new_v4(), kind, at(hour)))
            .collect();
        // Two apps aren't enough, and art isn't offered.
        assert_eq!(kind_pages(&posts), [(PostKind::Game, at(3))]);
        assert_eq!(public_paths::kind(PostKind::Game), "/discover?kind=game");
    }

    #[test]
    fn sitemaps_list_full_addresses_escaped_with_dates_when_known() {
        let at = Utc.with_ymd_and_hms(2026, 10, 27, 3, 31, 27).unwrap();
        let xml = sitemap_xml("https://sandhouse.app", &[("/discover".into(), None), ("/p/1?a=b&c=d".into(), Some(at))]);
        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
        assert!(xml.contains("<url><loc>https://sandhouse.app/discover</loc></url>"));
        assert!(xml.contains("<loc>https://sandhouse.app/p/1?a=b&amp;c=d</loc><lastmod>2026-10-27T03:31:27Z</lastmod>"));
        assert!(xml.trim_end().ends_with("</urlset>"));
    }
}
