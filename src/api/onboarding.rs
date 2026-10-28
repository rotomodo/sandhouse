//! Onboarding: the `/welcome` page new accounts land on (see
//! `models::onboarding`).

use dioxus::prelude::*;

use crate::models::{
    onboarding::{OnboardingInput, OnboardingStatus},
    user::User,
};

#[cfg(feature = "server")]
use crate::server::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Who's signed in and whether they've onboarded. `None` when signed out.
#[get("/api/onboarding", user: MaybeUser, state: Extension<AppState>)]
pub async fn onboarding_status() -> Result<Option<OnboardingStatus>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    let done = db::interests::onboarded(&state.db, user.id).await.or_internal()?;
    let (card, strength) = db::match_profiles::strength(&state.db, user.id).await.or_internal()?;
    let (kinds, tags) = db::interests::get(&state.db, user.id).await.or_internal()?;
    Ok(Some(OnboardingStatus { user, done, card, strength, kinds, tags }))
}

/// "Skip for now": done with `/welcome`, keeping whatever screens were
/// saved before it.
#[post("/api/onboarding/skip", user: CurrentUser, state: Extension<AppState>)]
pub async fn skip_onboarding() -> Result<(), HttpError> {
    db::interests::skip_onboarding(&state.db, user.0.id).await.or_internal()
}

/// Saves the welcome form (or an empty one, to skip it). Returns the
/// updated user.
#[post("/api/onboarding", user: CurrentUser, state: Extension<AppState>)]
pub async fn finish_onboarding(mut input: OnboardingInput) -> Result<User, HttpError> {
    input.normalize();
    input.validate().map_err(bad_request)?;
    let updated = db::interests::finish_onboarding(&state.db, user.0.id, &input).await.or_internal()?;
    updated.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "that username is taken"))
}
