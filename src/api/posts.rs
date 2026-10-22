//! Posts, their comments and likes, and finding posts and people: search,
//! similar posts, recommendations and people who might fit a post.

use chrono::{DateTime, Utc};
use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use crate::models::{
    discovery::{PersonMatch, RecommendedPosts},
    post::{Comment, Post, PostInput, PostKind, PostStatus},
};

#[cfg(feature = "server")]
use crate::{
    api::safety::ensure_not_blocked,
    models::{
        board::Permission,
        event::EventKind,
        post::{POST_IMAGE_HOURLY_LIMIT, POST_IMAGE_MAX_BYTES, POST_IMAGE_SIDE, post_image_url},
    },
    server::{
        auth::session::{CurrentUser, MaybeUser},
        db::{
            self,
            embeddings::NearestFilter,
            posts::PostFilter,
        },
        discovery,
        embed::{self, MODEL_ID},
        error::{OrInternal, bad_request},
        images::{self, Fit, ImageError},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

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
    let filter = PostFilter {
        kind,
        text: text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
        author,
        before,
    };
    let viewer = user.0.map(|u| u.id);
    match &filter.text {
        Some(text) if author.is_none() && before.is_none() => search(&state, viewer, text, kind).await,
        _ => db::posts::list(&state.db, viewer, &filter, PAGE_SIZE).await.or_internal(),
    }
}

/// Hybrid search: keyword ranking and vector ranking, fused.
#[cfg(feature = "server")]
async fn search(state: &AppState, viewer: Option<Uuid>, text: &str, kind: Option<PostKind>) -> Result<Vec<Post>, HttpError> {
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

/// Open posts about the same kind of thing as this one, by other people.
/// Empty until the post has a vector.
#[get("/api/posts/{id}/similar", user: MaybeUser, state: Extension<AppState>)]
pub async fn similar_posts(id: Uuid) -> Result<Vec<Post>, HttpError> {
    const LIMIT: i64 = 6;

    let (author, _) = db::posts::author_and_status(&state.db, id).await.or_internal()?.or_not_found("no such post")?;
    let Some(vector) = db::embeddings::post_vector(&state.db, MODEL_ID, id).await.or_internal()? else {
        return Ok(Vec::new());
    };
    let filter = NearestFilter { exclude_post: Some(id), exclude_author: Some(author), ..Default::default() };
    let hits = db::embeddings::nearest_posts(&state.db, MODEL_ID, &vector, &filter, LIMIT).await.or_internal()?;
    let ids: Vec<Uuid> = hits.into_iter().map(|(id, _)| id).collect();
    let viewer = user.0.map(|u| u.id);
    db::posts::find_many(&state.db, viewer, &ids).await.or_internal()
}

/// Discover's first page, unfiltered: open posts picked for you, by others,
/// near what your profile and interests say and what you've been opening,
/// liking and responding to lately. Until there's anything to go on, the
/// newest posts, with the kinds you picked at sign-up first. Signed out,
/// just the newest.
#[get("/api/posts/recommended", user: MaybeUser, state: Extension<AppState>)]
pub async fn recommended_posts() -> Result<RecommendedPosts, HttpError> {
    // How far back clicks count, and how much they count against the
    // profile once there are any: what people do says more than what they
    // write about themselves.
    const TASTE_DAYS: i32 = 90;
    const PROFILE_WEIGHT: f32 = 0.4;

    let Some(me) = user.0.map(|user| user.id) else {
        let posts = db::posts::list(&state.db, None, &PostFilter::default(), PAGE_SIZE).await.or_internal()?;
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
        let filter = NearestFilter { exclude_author: Some(me), ..Default::default() };
        let hits = db::embeddings::nearest_posts(&state.db, MODEL_ID, &query, &filter, PAGE_SIZE).await.or_internal()?;
        let ids: Vec<Uuid> = hits.into_iter().map(|(id, _)| id).collect();
        let posts = db::posts::find_many(&state.db, Some(me), &ids).await.or_internal()?;
        // None embedded yet (or all blocked): fall through to the newest.
        if !posts.is_empty() {
            return Ok(RecommendedPosts { posts, ranked: true });
        }
    }
    let mut posts = db::posts::list(&state.db, Some(me), &PostFilter::default(), PAGE_SIZE).await.or_internal()?;
    let kinds = db::interests::kinds(&state.db, me).await.or_internal()?;
    discovery::kinds_first(&mut posts, &kinds);
    Ok(RecommendedPosts { posts, ranked: false })
}

/// People whose profile and projects are close to what your post is looking
/// for, for its author to reach out to. Empty until the post has a vector.
#[get("/api/posts/{id}/people", user: CurrentUser, state: Extension<AppState>)]
pub async fn people_for_post(id: Uuid) -> Result<Vec<PersonMatch>, HttpError> {
    const LIMIT: i64 = 8;

    let post = db::posts::author_and_status(&state.db, id).await.or_internal()?;
    // Someone else's post looks the same as a missing one.
    post.filter(|(author, _)| *author == user.0.id)
        .or_not_found("no such post of yours")?;
    let Some(vector) = db::embeddings::post_vector(&state.db, MODEL_ID, id).await.or_internal()? else {
        return Ok(Vec::new());
    };
    db::embeddings::nearest_people(&state.db, MODEL_ID, &vector, &[user.0.id], LIMIT)
        .await
        .or_internal()
}

#[get("/api/posts/{id}", user: MaybeUser, state: Extension<AppState>)]
pub async fn get_post(id: Uuid) -> Result<Post, HttpError> {
    let viewer = user.0.map(|u| u.id);
    let post = db::posts::find(&state.db, viewer, id).await.or_internal()?;
    post.or_not_found("no such post")
}

/// With `board`, links the post to a public board whose role lets you post
/// about it (`Permission::Post`), so people can ask to join from it.
#[post("/api/posts", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_post(mut input: PostInput, board: Option<Uuid>) -> Result<Post, HttpError> {
    user.require_verified()?;
    input.normalize();
    input.validate().map_err(bad_request)?;
    if let Some(board) = board {
        crate::api::boards::ensure_can(&state, board, user.0.id, Permission::Post).await?;
        let public = db::boards::is_public(&state.db, board).await.or_internal()?.or_not_found("no such board")?;
        public.or_bad_request("a private board can't be posted about; make it public first")?;
    }
    let id = db::posts::create(&state.db, user.0.id, &input, board).await.or_internal()?;
    let post = db::posts::find(&state.db, Some(user.0.id), id).await.or_internal()?;
    post.or_internal_server_error("post vanished after insert")
}

/// Uploads a picture for a post being written, and returns the URL to put in
/// `PostInput::image_url`. The body is the file itself; the server redraws
/// it (see `server::images`), so what's stored is never what was sent.
#[post("/api/post-images", user: CurrentUser, state: Extension<AppState>)]
pub async fn upload_post_image(file: FileStream) -> Result<String, HttpError> {
    user.require_verified()?;
    let recent = db::post_images::uploaded_last_hour(&state.db, user.0.id).await.or_internal()?;
    if recent >= POST_IMAGE_HOURLY_LIMIT {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "that's a lot of pictures for one hour; try again later",
        ));
    }

    let upload = read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    if upload.is_empty() {
        return Err(bad_request("pick a picture first".into()));
    }
    let image = images::process(upload, Fit::Within(POST_IMAGE_SIDE)).await.map_err(|err| match err {
        ImageError::NotAnImage => bad_request("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF".into()),
        ImageError::Internal => HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
    })?;

    let id = db::post_images::create(&state.db, user.0.id, &image).await.or_internal()?;
    tracing::info!(user_id = %user.0.id, image_id = %id, bytes = image.data.len(), "post image uploaded");
    Ok(post_image_url(id))
}

/// The whole upload, or a 413 as soon as it passes `max` bytes. Server
/// functions' body isn't size-limited, so this is what stops a huge one.
#[cfg(feature = "server")]
pub(crate) async fn read_upload(mut file: FileStream, max: usize) -> Result<Vec<u8>, HttpError> {
    use futures_util::StreamExt;

    let too_big = || {
        let mb = max / (1024 * 1024);
        HttpError::new(StatusCode::PAYLOAD_TOO_LARGE, format!("pictures can be up to {mb} MB"))
    };
    // The browser says how big it is up front; no point reading a file
    // that's too big.
    if file.size().is_some_and(|size| size > max as u64) {
        return Err(too_big());
    }
    let mut upload = Vec::new();
    while let Some(chunk) = file.next().await {
        let chunk = chunk.map_err(|_| bad_request("the upload broke off; try again".into()))?;
        if upload.len() + chunk.len() > max {
            return Err(too_big());
        }
        upload.extend_from_slice(&chunk);
    }
    Ok(upload)
}

#[put("/api/posts/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_post(id: Uuid, mut input: PostInput) -> Result<Post, HttpError> {
    input.normalize();
    input.validate().map_err(bad_request)?;
    let updated = db::posts::update(&state.db, id, user.0.id, &input).await.or_internal()?;
    updated.or_not_found("no such post of yours")?;
    let post = db::posts::find(&state.db, Some(user.0.id), id).await.or_internal()?;
    post.or_not_found("no such post")
}

/// Close a post once it's found its people, or reopen it.
#[post("/api/posts/{id}/status", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_post_status(id: Uuid, status: PostStatus) -> Result<(), HttpError> {
    let updated = db::posts::set_status(&state.db, id, user.0.id, status).await.or_internal()?;
    updated.or_not_found("no such post of yours")
}

/// Deletes the post along with its comments, likes and responses.
#[delete("/api/posts/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_post(id: Uuid) -> Result<(), HttpError> {
    let deleted = db::posts::delete(&state.db, id, user.0.id).await.or_internal()?;
    deleted.or_not_found("no such post of yours")
}

#[post("/api/posts/{id}/like", user: CurrentUser, state: Extension<AppState>)]
pub async fn like_post(id: Uuid) -> Result<(), HttpError> {
    // Liking a post that doesn't exist fails its foreign key; check first so
    // that's a 404 rather than a logged 500.
    let exists = db::posts::author_and_status(&state.db, id).await.or_internal()?;
    exists.or_not_found("no such post")?;
    db::posts::like(&state.db, id, user.0.id).await.or_internal()?;
    db::events::log(&state.db, user.0.id, EventKind::Like, Some(id), None).await;
    Ok(())
}

#[delete("/api/posts/{id}/like", user: CurrentUser, state: Extension<AppState>)]
pub async fn unlike_post(id: Uuid) -> Result<(), HttpError> {
    db::posts::unlike(&state.db, id, user.0.id).await.or_internal()
}

#[get("/api/posts/{id}/comments", user: MaybeUser, state: Extension<AppState>)]
pub async fn list_comments(id: Uuid) -> Result<Vec<Comment>, HttpError> {
    let viewer = user.0.map(|user| user.id);
    db::comments::list(&state.db, viewer, id).await.or_internal()
}

#[post("/api/posts/{id}/comments", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_comment(id: Uuid, body: String) -> Result<Comment, HttpError> {
    user.require_verified()?;
    let body = body.trim();
    Comment::validate_body(body).map_err(bad_request)?;
    let exists = db::posts::author_and_status(&state.db, id).await.or_internal()?;
    let (author, _) = exists.or_not_found("no such post")?;
    ensure_not_blocked(&state, user.0.id, author).await?;
    db::comments::create(&state.db, id, user.0.id, body).await.or_internal()
}

/// Comment authors can delete their comments, and post authors any comment
/// on their posts.
#[delete("/api/comments/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_comment(id: Uuid) -> Result<(), HttpError> {
    let deleted = db::comments::delete(&state.db, id, user.0.id).await.or_internal()?;
    deleted.or_not_found("no such comment you can delete")
}
