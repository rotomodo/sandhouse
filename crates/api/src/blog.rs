//! The blog's posts (`backend::blog`), for its pages (`ui::pages::blog`).
//! Anyone may read them, signed in or not.

use dioxus::prelude::*;

use models::blog::{BlogPost, BlogPostInfo};

/// Every post, newest first.
#[get("/api/blog")]
pub async fn blog_posts() -> Result<Vec<BlogPostInfo>> {
    Ok(backend::blog::posts())
}

/// The post at `/blog/<slug>`, with others to read next; `None` if there's
/// no such post.
#[get("/api/blog/{slug}")]
pub async fn blog_post(slug: String) -> Result<Option<BlogPost>> {
    Ok(backend::blog::post(&slug))
}
