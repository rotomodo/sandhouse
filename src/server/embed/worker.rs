//! Keeps stored vectors in step with posts and profiles. One background task
//! looks for posts and people whose vector from `MODEL_ID` is missing or
//! older than their last change, and embeds them a few at a time. The same
//! loop covers new posts, edits, filling in after a deploy and moving to a
//! new model, and writing a post never waits on it.

use std::{sync::Arc, time::Duration};

use sqlx::PgPool;

use super::{Embedder, MODEL_ID, text};
use crate::{
    models::matching::{MatchProfile, from_slugs},
    server::db,
};

/// Texts per model call. Small batches keep each call short, so a burst of
/// new posts can't hold the model for long.
const BATCH: i64 = 8;
/// A person's newest open posts that go into their profile text.
const PERSON_POSTS: i64 = 10;
const IDLE: Duration = Duration::from_secs(5);
const AFTER_ERROR: Duration = Duration::from_secs(60);

pub fn spawn(db: PgPool, embedder: Arc<Embedder>) {
    tokio::spawn(async move {
        loop {
            match catch_up(&db, &embedder).await {
                Ok(0) => tokio::time::sleep(IDLE).await,
                // More may be waiting.
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("embedding worker: {err:#}");
                    tokio::time::sleep(AFTER_ERROR).await;
                }
            }
        }
    });
}

/// One round: a batch of posts, then a batch of people. Returns how many it
/// looked at.
async fn catch_up(db: &PgPool, embedder: &Arc<Embedder>) -> anyhow::Result<usize> {
    Ok(posts(db, embedder).await? + people(db, embedder).await?)
}

async fn posts(db: &PgPool, embedder: &Arc<Embedder>) -> anyhow::Result<usize> {
    let stale = db::embeddings::stale_posts(db, MODEL_ID, BATCH).await?;
    let mut changed = Vec::new();
    for post in &stale {
        let doc = text::post(post.kind, &post.title, &post.looking_for, &post.body);
        let hash = text::content_hash(&doc);
        if post.content_hash.as_deref() == Some(hash.as_slice()) {
            db::embeddings::check_post(db, post.id, MODEL_ID, post.updated_at).await?;
        } else {
            changed.push((post, doc, hash));
        }
    }
    if !changed.is_empty() {
        let vectors = embedder.embed(changed.iter().map(|(_, doc, _)| doc.clone()).collect()).await?;
        for ((post, _, hash), vector) in changed.iter().zip(&vectors) {
            db::embeddings::save_post(db, post.id, MODEL_ID, hash, post.updated_at, vector).await?;
        }
        tracing::debug!(count = changed.len(), "embedded posts");
    }
    Ok(stale.len())
}

async fn people(db: &PgPool, embedder: &Arc<Embedder>) -> anyhow::Result<usize> {
    let stale = db::embeddings::stale_users(db, MODEL_ID, BATCH).await?;
    let mut changed = Vec::new();
    for user in &stale {
        let posts = db::embeddings::open_posts_of(db, user.id, PERSON_POSTS).await?;
        let card = MatchProfile {
            brings: from_slugs(&user.brings),
            brings_other: user.brings_other.clone(),
            seeks: from_slugs(&user.seeks),
            seeks_other: user.seeks_other.clone(),
            ..Default::default()
        };
        let card = text::card(&card.brings_labels(), &card.seeks_labels(), &user.major);
        let Some(doc) = text::person(user.bio.as_deref(), &user.kinds, &user.tags, &card, &posts) else {
            db::embeddings::delete_user(db, user.id, MODEL_ID).await?;
            continue;
        };
        let hash = text::content_hash(&doc);
        if user.content_hash.as_deref() == Some(hash.as_slice()) {
            db::embeddings::check_user(db, user.id, MODEL_ID, user.version).await?;
        } else {
            changed.push((user, doc, hash));
        }
    }
    if !changed.is_empty() {
        let vectors = embedder.embed(changed.iter().map(|(_, doc, _)| doc.clone()).collect()).await?;
        for ((user, _, hash), vector) in changed.iter().zip(&vectors) {
            db::embeddings::save_user(db, user.id, MODEL_ID, hash, user.version, vector).await?;
        }
        tracing::debug!(count = changed.len(), "embedded people");
    }
    Ok(stale.len())
}
