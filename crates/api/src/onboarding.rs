//! Onboarding: the `/welcome` page new accounts land on (see
//! `models::onboarding`).

use dioxus::prelude::*;

use models::{
    onboarding::{OnboardingStatus, StartInput},
    user::User,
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

/// Who's signed in, whether they've onboarded, and what they've answered.
/// `None` when signed out.
#[get("/api/onboarding", user: MaybeUser, state: Extension<AppState>)]
pub async fn onboarding_status() -> Result<Option<OnboardingStatus>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    let done = db::interests::onboarded(&state.db, user.id).await.or_internal()?;
    let intent = db::interests::intent(&state.db, user.id).await.or_internal()?;
    let card = db::match_profiles::get(&state.db, user.id).await.or_internal()?;
    Ok(Some(OnboardingStatus { user, done, intent, card }))
}

/// The first screen: a username (when they have none) and how they'll use
/// SandHouse. Marks onboarding done. Returns the updated user.
#[post("/api/onboarding", user: CurrentUser, state: Extension<AppState>)]
pub async fn start_onboarding(mut input: StartInput) -> Result<User, HttpError> {
    input.normalize();
    input.validate().map_err(bad_request)?;
    let updated = db::interests::start_onboarding(&state.db, user.0.id, &input).await.or_internal()?;
    updated.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "that username is taken"))
}

/// The profile's last screen: a few lines about them, as their bio. Empty
/// leaves the bio as it is.
#[post("/api/onboarding/bio", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_onboarding_bio(bio: String) -> Result<(), HttpError> {
    let bio = bio.trim();
    models::onboarding::validate_bio(bio).map_err(bad_request)?;
    db::interests::set_bio(&state.db, user.0.id, bio).await.or_internal()
}
