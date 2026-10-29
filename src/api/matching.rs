//! The match card and Discover's Matches view (`models::matching`).

use dioxus::prelude::*;

use crate::models::matching::{MatchProfile, filters::MatchFilters, ranking::MatchesPage, strength::Strength};

#[cfg(feature = "server")]
use crate::{
    models::matching::to_slugs,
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
    const SOUGHT: i64 = 3;

    let Some(user) = user.0 else {
        let sought = db::match_profiles::most_sought(&state.db, SOUGHT).await.or_internal()?;
        return Ok(MatchesPage::SignedOut { sought });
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
    let matches = db::match_profiles::matches_for(&state.db, MODEL_ID, user.id).await.or_internal()?;
    // Not ready only if their card changed in between; the gate again.
    Ok(matches.map_or(MatchesPage::Gate { strength, seeking_you: 0 }, MatchesPage::Ready))
}

/// Settings → Matching: their filters, and whether they're a verified
/// student (a confirmed .edu email), for the badge and its hint.
#[get("/api/match-filters", user: CurrentUser, state: Extension<AppState>)]
pub async fn my_match_filters() -> Result<(MatchFilters, bool), HttpError> {
    let filters = db::match_profiles::filters(&state.db, user.0.id).await.or_internal()?;
    let verified = db::match_profiles::verified_student(&state.db, user.0.id).await.or_internal()?;
    Ok((filters, verified))
}

#[post("/api/match-filters", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_match_filters(filters: MatchFilters) -> Result<(), HttpError> {
    filters.validate().map_err(bad_request)?;
    db::match_profiles::save_filters(&state.db, user.0.id, &filters).await.or_internal()
}

/// "Tell me when one joins": one email the first time they have an exact
/// match (see `server::match_mail`).
#[post("/api/match-alert", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_match_alert() -> Result<(), HttpError> {
    db::match_mail::set_alert(&state.db, user.0.id).await.or_internal()
}
