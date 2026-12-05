//! Posts and their comments, and finding posts: search and
//! recommendations.

use chrono::{DateTime, Utc};
use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use models::{
    discovery::RecommendedPosts,
    post::{Comment, Post, PostInput, PostKind, PostStatus},
};

#[cfg(feature = "server")]
use crate::safety::ensure_not_blocked;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::{CurrentUser, MaybeUser},
    db::{self, embeddings::NearestFilter, posts::PostFilter},
    discovery,
    embed::{self, MODEL_ID},
    error::{Found, OrInternal},
    images::{self, Fit},
    state::AppState,
};
#[cfg(feature = "server")]
use models::{
    board::Permission,
    post::{POST_IMAGE_HOURLY_LIMIT, POST_IMAGE_MAX_BYTES, POST_IMAGE_SIDE, post_image_url},
};

/// Posts per page of `list_posts`.
pub const PAGE_SIZE: i64 = 20;

/// Results of a search: one page, best first, without "show more".
pub const SEARCH_LIMIT: i64 = 40;

/// Browse open posts, newest first, or one author's posts (closed included).
/// For the next page, pass the last post's `created_at` as `before`.
///
/// With `text` (and no author or cursor) it's a search instead: up to
/// `SEARCH_LIMIT` open posts, best match first, mixing keyword hits with
/// posts that mean the same thing in other words. Without the embedding
/// model it falls back to keywords alone, newest first.
#[get("/api/posts?kind&text&author&before", user: MaybeUser, state: Extension<AppState>)]
pub async fn list_posts(
    kind: Option<PostKind>,
    text: Option<String>,
    author: Option<Uuid>,
    before: Option<DateTime<Utc>>,
) -> Result<Vec<Post>, HttpError> {
    let filter = PostFilter { kind, text: text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()), author, before };
    let viewer = user.0.map(|u| u.id);
    match &filter.text {
        Some(text) if author.is_none() && before.is_none() => search(&state, viewer, text, kind).await,
        _ => db::posts::list(&state.db, viewer, &filter, PAGE_SIZE).await.or_internal(),
    }
}

/// Hybrid search: keyword ranking and vector ranking, fused.
#[cfg(feature = "server")]
async fn search(
    state: &AppState,
    viewer: Option<Uuid>,
    text: &str,
    kind: Option<PostKind>,
) -> Result<Vec<Post>, HttpError> {
    // See `discovery::matches`. Measured on the seed posts: hits about what
    // was searched for sat 0.54-0.68 from the query, unrelated ones
    // 0.70-0.80, and gibberish's best hit at 0.74. Worth re-checking once
    // there are real posts.
    const BEST_WITHIN: f64 = 0.72;
    const MARGIN: f64 = 0.06;

    let Some(embedder) = &state.embedder else {
        let filter = PostFilter { kind, text: Some(text.to_owned()), ..Default::default() };
        return db::posts::list(&state.db, viewer, &filter, SEARCH_LIMIT).await.or_internal();
    };

    let keyword = db::posts::keyword_ranked(&state.db, text, kind, SEARCH_LIMIT).await.or_internal()?;
    let semantic = match embedder.embed_one(embed::text::query(text)).await {
        Ok(query) => {
            let filter = NearestFilter { kind, ..Default::default() };
            let hits = db::embeddings::nearest_posts(&state.db, MODEL_ID, &query, &filter, SEARCH_LIMIT)
                .await
                .or_internal()?;
            discovery::matches(&hits, BEST_WITHIN, MARGIN)
        }
        Err(err) => {
            tracing::warn!("couldn't embed a search, using keywords only: {err:#}");
            Vec::new()
        }
    };
    let ids = discovery::fuse(&[keyword, semantic], SEARCH_LIMIT as usize);
    db::posts::find_many(&state.db, viewer, &ids).await.or_internal()
}

/// Discover's first page sorted `Recommended`, of one `kind` or all: open
/// posts picked for you, by others, near what your profile and interests
/// say and what you've been opening, liking and responding to lately.
/// Until there's anything to go on, the newest posts, with the kinds you
/// picked at sign-up first. Signed out, just the newest.
#[get("/api/posts/recommended?kind", user: MaybeUser, state: Extension<AppState>)]
pub async fn recommended_posts(kind: Option<PostKind>) -> Result<RecommendedPosts, HttpError> {
    // How far back clicks count, and how much they count against the
    // profile once there are any: what people do says more than what they
    // write about themselves.
    const TASTE_DAYS: i32 = 90;
    const PROFILE_WEIGHT: f32 = 0.4;

    let newest = PostFilter { kind, ..Default::default() };
    let Some(me) = user.0.map(|user| user.id) else {
        let posts = db::posts::list(&state.db, None, &newest, PAGE_SIZE).await.or_internal()?;
        return Ok(RecommendedPosts { posts, ranked: false });
    };
    let profile = db::embeddings::user_vector(&state.db, MODEL_ID, me).await.or_internal()?;
    let taste = db::embeddings::taste_vector(&state.db, MODEL_ID, me, TASTE_DAYS).await.or_internal()?;
    let query = match (profile, taste) {
        (Some(profile), Some(taste)) => Some(discovery::blend(&profile, &taste, PROFILE_WEIGHT)),
        (Some(vector), None) | (None, Some(vector)) => Some(vector),
        (None, None) => None,
    };
    if let Some(query) = query {
        let filter = NearestFilter { kind, exclude_author: Some(me), ..Default::default() };
        let hits =
            db::embeddings::nearest_posts(&state.db, MODEL_ID, &query, &filter, PAGE_SIZE).await.or_internal()?;
        let ids: Vec<Uuid> = hits.into_iter().map(|(id, _)| id).collect();
        let posts = db::posts::find_many(&state.db, Some(me), &ids).await.or_internal()?;
        // None embedded yet (or all blocked): fall through to the newest.
        if !posts.is_empty() {
            return Ok(RecommendedPosts { posts, ranked: true });
        }
    }
    let mut posts = db::posts::list(&state.db, Some(me), &newest, PAGE_SIZE).await.or_internal()?;
    if kind.is_none() {
        let kinds = db::interests::kinds(&state.db, me).await.or_internal()?;
        discovery::kinds_first(&mut posts, &kinds);
    }
    Ok(RecommendedPosts { posts, ranked: false })
}

/// Discover sorted `Hot`, of one `kind` or all: a page of open posts,
/// hottest first (`db::posts::hot_ranked`), from the `offset`th on. The
/// order shifts as posts age and get answered, so a later page can repeat
/// one already shown: leave those out.
#[get("/api/posts/hot?kind&offset", user: MaybeUser, state: Extension<AppState>)]
pub async fn hot_posts(kind: Option<PostKind>, offset: u32) -> Result<Vec<Post>, HttpError> {
    let ids = db::posts::hot_ranked(&state.db, kind, PAGE_SIZE, offset.into()).await.or_internal()?;
    db::posts::find_many(&state.db, user.0.map(|u| u.id), &ids).await.or_internal()
}

#[get("/api/posts/{id}", user: MaybeUser, state: Extension<AppState>)]
pub async fn get_post(id: Uuid) -> Result<Post, HttpError> {
    let viewer = user.0.map(|u| u.id);
    db::posts::find(&state.db, viewer, id).await.found_or("no such post")
}

/// With `board`, links the post to a public board whose role lets you post
/// about it (`Permission::Post`), so people can ask to join from it.
#[post("/api/posts", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_post(input: PostInput, board: Option<Uuid>) -> Result<Post, HttpError> {
    user.require_verified()?;
    let input = input.clean()?;
    if let Some(board) = board {
        crate::boards::ensure_can(&state, board, user.0.id, Permission::Post).await?;
        let public = db::boards::is_public(&state.db, board).await.found_or("no such board")?;
        public.or_bad_request("a private board can't be posted about; make it public first")?;
    }
    db::posts::publish(&state.db, user.0.id, &input, board).await.or_internal()
}

/// Uploads a picture for a post being written, and returns the URL to put in
/// `PostInput::image_url`. The body is the file itself; the server redraws
/// it (see `backend::images`), so what's stored is never what was sent.
#[post("/api/post-images", user: CurrentUser, state: Extension<AppState>)]
pub async fn upload_post_image(file: FileStream) -> Result<String, HttpError> {
    user.require_verified()?;
    let recent = db::post_images::uploaded_last_hour(&state.db, user.0.id).await.or_internal()?;
    images::ensure_under_hourly_limit(recent, POST_IMAGE_HOURLY_LIMIT, "pictures")?;
    let image = images::accept(file, POST_IMAGE_MAX_BYTES, Fit::Within(POST_IMAGE_SIDE)).await?;

    let id = Uuid::new_v4();
    let bytes = image.data.len();
    let stored = db::post_images::PostImage {
        content_type: image.content_type.to_owned(),
        object_key: backend::files::keys::post_image(user.0.id, id),
    };
    let record = async { db::post_images::create(&state.db, id, user.0.id, &stored).await.or_internal() };
    state.files.put_then(&stored.object_key, &stored.content_type, image.data, record).await?;
    tracing::info!(user_id = %user.0.id, image_id = %id, bytes, "post image uploaded");
    Ok(post_image_url(id))
}

/// Close a post once it's found its people, or reopen it.
#[post("/api/posts/{id}/status", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_post_status(id: Uuid, status: PostStatus) -> Result<(), HttpError> {
    db::posts::set_status(&state.db, id, user.0.id, status).await.found_or("no such post of yours")
}

#[get("/api/posts/{id}/comments", user: MaybeUser, state: Extension<AppState>)]
pub async fn list_comments(id: Uuid) -> Result<Vec<Comment>, HttpError> {
    let viewer = user.0.map(|user| user.id);
    db::comments::list(&state.db, viewer, id).await.or_internal()
}

#[post("/api/posts/{id}/comments", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_comment(id: Uuid, body: String) -> Result<Comment, HttpError> {
    user.require_verified()?;
    let body = Comment::clean_body(&body)?;
    let (author, _) = db::posts::author_and_status(&state.db, id).await.found_or("no such post")?;
    ensure_not_blocked(&state, user.0.id, author).await?;
    db::comments::create(&state.db, id, user.0.id, body).await.or_internal()
}

/// Comment authors can delete their comments, and post authors any comment
/// on their posts.
#[delete("/api/comments/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_comment(id: Uuid) -> Result<(), HttpError> {
    db::comments::delete(&state.db, id, user.0.id).await.found_or("no such comment you can delete")
}
