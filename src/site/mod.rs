//! Routes for the site itself that need both the server and the UI's
//! router, so they live in the app rather than in `backend`: `/`, which
//! redirects to the place you were last, and `robots.txt`, the sitemap and
//! the blog's feed, which list pages at the addresses the router gives them.
use axum::{Router, routing::get};
use backend::state::AppState;

mod home;
mod seo;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(home::home))
        .route("/robots.txt", get(seo::robots))
        .route("/sitemap.xml", get(seo::sitemap))
        .route("/blog/feed.xml", get(seo::blog_feed))
        .with_state(state)
}
