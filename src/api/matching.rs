//! The match card and Discover's Matches view (`models::matching`).

use dioxus::prelude::*;

use crate::models::matching::{MatchProfile, ranking::MatchesPage, strength::Strength};

#[cfg(feature = "server")]
use crate::{
    models::matching::{ranking, to_slugs},
    server::{
        auth::session::{CurrentUser, MaybeUser},
        db,
        embed::MODEL_ID,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Saves the match card, whole, as `/welcome` goes screen by screen (and
/// the "Open to partner" switch). Returns where the profile stands now.
#[post("/api/match-card", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_match_card(mut card: MatchProfile) -> Result<Strength, HttpError> {
    card.normalize();
    card.validate().map_err(bad_request)?;
    db::match_profiles::save(&state.db, user.0.id, &card).await.or_internal()?;
    let (_, strength) = db::match_profiles::strength(&state.db, user.0.id).await.or_internal()?;
    Ok(strength)
}

/// Where the signed-in person's profile stands, with their card; `None`
/// when signed out. For the "Finish match signup" card and banner.
#[get("/api/match-card", user: MaybeUser, state: Extension<AppState>)]
pub async fn my_match_card() -> Result<Option<(MatchProfile, Strength)>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    Ok(Some(db::match_profiles::strength(&state.db, user.id).await.or_internal()?))
}

/// The Matches view: exact matches, then looser sections when they're few.
/// Not match-ready yet, the gate instead, with how many people are looking
/// for what they bring.
#[get("/api/matches", user: MaybeUser, state: Extension<AppState>)]
pub async fn my_matches() -> Result<MatchesPage, HttpError> {
    let Some(user) = user.0 else {
        return Ok(MatchesPage::SignedOut);
    };
    let (card, strength) = db::match_profiles::strength(&state.db, user.id).await.or_internal()?;
    if !strength.is_match_ready() {
        let seeking_you = if card.brings.is_empty() {
            0
        } else {
            db::match_profiles::seeking(&state.db, user.id, &to_slugs(&card.brings)).await.or_internal()?
        };
        return Ok(MatchesPage::Gate { strength, seeking_you });
    }
    let me = db::embeddings::user_vector(&state.db, MODEL_ID, user.id).await.or_internal()?;
    let pool = db::match_profiles::pool(&state.db, MODEL_ID, user.id, me.as_ref(), db::match_profiles::POOL)
        .await
        .or_internal()?;
    Ok(MatchesPage::Ready(ranking::rank(&card, pool)))
}
