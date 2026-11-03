//! Find people profiles and settings (`models::matching`). The list itself
//! is `api::people::find_people`.

use dioxus::prelude::*;

use models::{
    matching::{MatchProfile, MyProfile, filters::MatchFilters},
    onboarding::Intent,
};

#[cfg(feature = "server")]
use backend::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Saves the profile, whole, as `/welcome` goes screen by screen (and the
/// "Show me in Find people" switch).
#[post("/api/match-card", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_match_card(mut card: MatchProfile) -> Result<(), HttpError> {
    card.normalize();
    card.validate().map_err(bad_request)?;
    db::match_profiles::save(&state.db, user.0.id, &card).await.or_internal()
}

/// The signed-in person's profile and how they said they'd use SandHouse;
/// `None` when signed out.
#[get("/api/match-card", user: MaybeUser, state: Extension<AppState>)]
pub async fn my_match_card() -> Result<Option<MyProfile>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    Ok(Some(db::match_profiles::mine(&state.db, user.id).await.or_internal()?))
}

/// Settings → Find people: their filters, and whether they're a verified
/// student (a confirmed .edu email), for the badge and its hint.
#[get("/api/match-filters", user: CurrentUser, state: Extension<AppState>)]
pub async fn my_match_filters() -> Result<(MatchFilters, bool), HttpError> {
    let filters = db::match_profiles::filters(&state.db, user.0.id).await.or_internal()?;
    let verified = db::match_profiles::verified_student(&state.db, user.0.id).await.or_internal()?;
    Ok((filters, verified))
}

/// Settings → Find people's Save: the filters and the "Show me in Find
/// people" switch, without touching the rest of the profile.
#[post("/api/match-filters", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_match_filters(filters: MatchFilters, open_to_partner: bool) -> Result<(), HttpError> {
    filters.validate().map_err(bad_request)?;
    db::match_profiles::save_filters(&state.db, user.0.id, &filters, open_to_partner).await.or_internal()
}

/// Settings → Find people: changes how they said they'd use SandHouse.
#[post("/api/intent", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_intent(intent: Intent) -> Result<(), HttpError> {
    db::interests::set_intent(&state.db, user.0.id, intent).await.or_internal()
}
