//! Discover's People view: people near you, to message, friend or invite
//! onto a board (`models::person`).

use dioxus::prelude::*;

use crate::models::{
    person::People,
    post::PostKind,
};

#[cfg(feature = "server")]
use crate::{
    models::person::PEOPLE_PAGE,
    server::{
        auth::session::MaybeUser,
        db::{self, people::PeopleFilter},
        embed::{self, MODEL_ID},
        error::OrInternal,
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// People to meet, nearest to you first: to what your profile says
/// (bio, interests, open posts), the same vector Discover ranks posts by.
/// With `text`, people it names or describes, nearest to what it means
/// first. With nothing to rank by (signed out, or nothing to go on yet),
/// the newest people.
#[get("/api/people?kind&text", user: MaybeUser, state: Extension<AppState>)]
pub async fn discover_people(kind: Option<PostKind>, text: Option<String>) -> Result<People, HttpError> {
    let viewer = user.0.map(|user| user.id);
    let text = text.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());

    let text_vector = match (&text, &state.embedder) {
        (Some(text), Some(embedder)) => match embedder.embed_one(embed::text::query(text)).await {
            Ok(vector) => Some(vector),
            Err(err) => {
                tracing::warn!("couldn't embed a people search, using words only: {err:#}");
                None
            }
        },
        _ => None,
    };
    let profile = match (viewer, &text) {
        (Some(me), None) => db::embeddings::user_vector(&state.db, MODEL_ID, me).await.or_internal()?,
        _ => None,
    };
    let rank_by = text_vector.as_ref().or(profile.as_ref());

    let filter = PeopleFilter { kind, text: text.as_deref(), text_vector: text_vector.as_ref() };
    let people = db::people::discover(&state.db, MODEL_ID, viewer, rank_by, &filter, PEOPLE_PAGE)
        .await
        .or_internal()?;
    Ok(People { people, ranked: rank_by.is_some() })
}
