//! Discover's Find people view: everyone with a finished profile, nearest
//! to you first (`models::matching`), to message, friend, invite onto a
//! board or ask to team up.

use dioxus::prelude::*;

use models::{matching::FindPeople, post::PostKind};

#[cfg(feature = "server")]
use models::matching::{You, filters::MatchFilters};
#[cfg(feature = "server")]
use models::person::PEOPLE_PAGE;
#[cfg(feature = "server")]
use backend::{
    auth::session::MaybeUser,
    db::{self, match_profiles::FindFilter},
    embed::{self, MODEL_ID},
    error::OrInternal,
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Find people, nearest to you first: to what your profile says (your
/// answers, bio, interests and open posts), the same vector Discover ranks
/// posts by. With `text`, people it names or describes, nearest to what it
/// means first. With nothing to rank by (signed out, or nothing to go on
/// yet), the newest. Your filters (Settings → Find people) apply.
#[get("/api/people?kind&text", user: MaybeUser, state: Extension<AppState>)]
pub async fn find_people(kind: Option<PostKind>, text: Option<String>) -> Result<FindPeople, HttpError> {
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

    let (mine, you) = match viewer {
        Some(me) => {
            let card = db::match_profiles::get(&state.db, me).await.or_internal()?;
            let filters = db::match_profiles::filters(&state.db, me).await.or_internal()?;
            let you = match (card.is_ready(), card.open_to_partner) {
                (false, _) => You::NotListed,
                (true, false) => You::Hidden,
                (true, true) => You::Listed,
            };
            (Some((card, filters)), you)
        }
        None => (None, You::SignedOut),
    };
    let (filters, school, offset) = match &mine {
        Some((card, filters)) => (*filters, card.school.as_str(), card.utc_offset),
        None => (MatchFilters::default(), "", None),
    };
    let filter =
        FindFilter { kind, text: text.as_deref(), text_vector: text_vector.as_ref(), mine: filters, my_school: school, my_offset: offset };
    let people = db::match_profiles::find_people(&state.db, MODEL_ID, viewer, rank_by, &filter, PEOPLE_PAGE)
        .await
        .or_internal()?;
    Ok(FindPeople { people, ranked: rank_by.is_some(), filtered: filters.any(), you })
}
