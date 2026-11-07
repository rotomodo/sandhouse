//! Uploading pictures for Markdown that the live editor writes: pages
//! (wiki pages and study notes are pages too) and work items' descriptions;
//! and diagrams' picture shapes.
//! Each returns the picture's address for `![](…)`. Cards and slides have
//! their own (`study::upload_card_image`, `slides::upload_slide_image`);
//! all of them, and MCP's `upload_image`, keep the picture the same way
//! (`actions::images::upload`): redrawn, and shown only to the board's
//! members.
//!
//! The body is the file itself. It's read up to the size limit before
//! anything else (`images::read_upload`), as server functions' bodies
//! aren't limited otherwise.

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::spaces::Holder,
    images,
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use models::post::POST_IMAGE_MAX_BYTES;

/// A picture for a page's Markdown.
#[post("/api/boards/{board}/pages/{page}/images", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_page_image(board: Uuid, page: Uuid, file: FileStream) -> Result<String, HttpError> {
    let upload = images::read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    Ok(actions::images::upload(&Actor::app(&state, &user), board, Holder::Page(page), upload).await?)
}

/// A picture for a diagram, drawn as a shape.
#[post("/api/boards/{board}/diagrams/{diagram}/images", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_diagram_image(board: Uuid, diagram: Uuid, file: FileStream) -> Result<String, HttpError> {
    let upload = images::read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    Ok(actions::images::upload(&Actor::app(&state, &user), board, Holder::Diagram(diagram), upload).await?)
}

/// A picture for a work item's description; the work item by its number.
#[post("/api/boards/{board}/items/{number}/images", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_work_item_image(board: Uuid, number: i32, file: FileStream) -> Result<String, HttpError> {
    let upload = images::read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    Ok(actions::images::upload(&Actor::app(&state, &user), board, Holder::WorkItem(number), upload).await?)
}
