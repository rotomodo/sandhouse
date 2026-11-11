//! Discover's People view: everyone with anything on their profile,
//! nearest to you first (`models::matching`), to message, friend, invite
//! onto a board or ask to team up; and its Boards view: public boards to
//! join.

use dioxus::prelude::*;

use models::{discovery::FindBoards, matching::FindPeople, post::PostKind};

#[cfg(feature = "server")]
use models::matching::{You, filters::MatchFilters};
#[cfg(feature = "server")]
use models::{discovery::BOARDS_PAGE, person::PEOPLE_PAGE};
#[cfg(feature = "server")]
use backend::{
    auth::session::MaybeUser,
    db::{self, boards::BoardSearch, match_profiles::FindFilter},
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

    let text_vector = match &text {
        Some(text) => embed::search_vector(state.embedder.as_ref(), text).await,
        None => None,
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
            let you = match (card.is_listed(), card.open_to_partner) {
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

/// Discover's Boards view: public boards you're not on, nearest to what
/// your profile says first, like Find people. With `text`, boards it names
/// or describes (or whose owner it names), nearest to what it means first.
/// With nothing to rank by, the most recently changed.
#[get("/api/boards/discover?text", user: MaybeUser, state: Extension<AppState>)]
pub async fn find_boards(text: Option<String>) -> Result<FindBoards, HttpError> {
    let viewer = user.0.map(|user| user.id);
    let text = text.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());

    let text_vector = match &text {
        Some(text) => embed::search_vector(state.embedder.as_ref(), text).await,
        None => None,
    };
    let profile = match (viewer, &text) {
        (Some(me), None) => db::embeddings::user_vector(&state.db, MODEL_ID, me).await.or_internal()?,
        _ => None,
    };
    let rank_by = text_vector.as_ref().or(profile.as_ref());
    let search = BoardSearch { text: text.as_deref(), text_vector: text_vector.as_ref() };
    let boards = db::boards::discover(&state.db, MODEL_ID, viewer, rank_by, &search, BOARDS_PAGE).await.or_internal()?;
    Ok(FindBoards { boards, ranked: rank_by.is_some() })
}
