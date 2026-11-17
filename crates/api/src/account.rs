//! The signed-in user's own account.
//!
//! Anything that checks a password lives under `/api/auth/`, so nginx's
//! tighter auth rate limit covers guessing through it too.

use dioxus::prelude::*;

use models::{
    account::{AccountDetails, WorkItemsLayout},
    theme::{Appearance, ColorScheme},
    user::{ProfileInput, User},
};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use axum_extra::extract::CookieJar;
#[cfg(feature = "server")]
use backend::{
    auth::{
        apple, password,
        session::{self, CurrentUser, MaybeUser, SESSION_COOKIE},
        verification,
    },
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use models::auth;

/// Everything the account page shows. `None` when signed out.
#[get("/api/account", user: MaybeUser, state: Extension<AppState>)]
pub async fn account_details() -> Result<Option<AccountDetails>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    let db = &state.db;
    Ok(Some(AccountDetails {
        has_password: db::account::has_password(db, user.id).await.or_internal()?,
        google_linked: db::account::has_identity(db, user.id, "google").await.or_internal()?,
        apple_linked: db::account::has_identity(db, user.id, apple::PROVIDER).await.or_internal()?,
        theme: db::account::appearance(db, user.id).await.or_internal()?.scheme,
        user,
    }))
}

/// The look to render with: the user's, or the default when signed out.
#[get("/api/account/appearance", user: MaybeUser, state: Extension<AppState>)]
pub async fn appearance() -> Result<Appearance, HttpError> {
    match user.0 {
        Some(user) => db::account::appearance(&state.db, user.id).await.or_internal(),
        None => Ok(Appearance::default()),
    }
}

#[post("/api/account/appearance", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_appearance(appearance: Appearance) -> Result<(), HttpError> {
    db::account::set_appearance(&state.db, user.0.id, appearance).await.or_internal()
}

/// Light or dark alone, for apps from before `appearance`.
#[get("/api/account/theme", user: MaybeUser, state: Extension<AppState>)]
pub async fn theme() -> Result<ColorScheme, HttpError> {
    match user.0 {
        Some(user) => Ok(db::account::appearance(&state.db, user.id).await.or_internal()?.scheme),
        None => Ok(ColorScheme::default()),
    }
}

/// Light or dark alone, for apps from before `set_appearance`.
#[post("/api/account/theme", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_theme(theme: ColorScheme) -> Result<(), HttpError> {
    db::account::set_color_scheme(&state.db, user.0.id, theme).await.or_internal()
}

/// How the user last laid out work items (list or kanban).
#[get("/api/account/work-items-layout", user: CurrentUser, state: Extension<AppState>)]
pub async fn work_items_layout() -> Result<WorkItemsLayout, HttpError> {
    db::account::work_items_layout(&state.db, user.0.id).await.or_internal()
}

#[post("/api/account/work-items-layout", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_work_items_layout(layout: WorkItemsLayout) -> Result<(), HttpError> {
    db::account::set_work_items_layout(&state.db, user.0.id, layout).await.or_internal()
}

/// Pick or change your username. Returns the updated user.
#[post("/api/account/username", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_username(username: String) -> Result<User, HttpError> {
    let username = User::clean_username(&username).map_err(bad_request)?;
    let updated = db::users::set_username(&state.db, user.0.id, &username).await.or_internal()?;
    updated.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "that username is taken"))
}

/// Replace your bio and links. Returns the updated user.
#[post("/api/account/profile", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_profile(mut input: ProfileInput) -> Result<User, HttpError> {
    input.normalize();
    input.validate().map_err(bad_request)?;
    let domains = input.link_domains();
    db::users::set_profile(&state.db, user.0.id, input.bio(), &input.social_links, &domains).await.or_internal()
}

/// The profile form's Save: your username, and your bio and links, either
/// left out (`None`), all or nothing. Returns the updated user.
#[post("/api/account/profile/save", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_profile(username: Option<String>, profile: Option<ProfileInput>) -> Result<User, HttpError> {
    let username = username.as_deref().map(User::clean_username).transpose().map_err(bad_request)?;
    let profile = profile.map(|mut input| {
        input.normalize();
        input
    });
    if let Some(input) = &profile {
        input.validate().map_err(bad_request)?;
    }
    let domains = profile.as_ref().map(ProfileInput::link_domains).unwrap_or_default();
    let about = profile.as_ref().map(|input| db::users::About {
        bio: input.bio(),
        links: &input.social_links,
        domains: &domains,
    });
    let saved = db::users::save_profile(&state.db, user.0.id, username.as_deref(), about).await.or_internal()?;
    saved.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "that username is taken"))
}

/// Change your email. Accounts with a password confirm it first, since the
/// email is what signs them in. The new address counts as unverified, and
/// gets a verification link.
#[post("/api/auth/email", user: CurrentUser, state: Extension<AppState>)]
pub async fn change_email(email: String, current_password: Option<String>) -> Result<User, HttpError> {
    let email = auth::clean_email(&email).map_err(|err| bad_request(err.message().into()))?;
    confirm_password(&state, user.0.id, current_password).await?;

    let updated = db::users::set_email(&state.db, user.0.id, email).await.or_internal()?;
    let updated =
        updated.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "another account already uses that email"))?;
    tracing::info!(user_id = %updated.id, "changed email");
    // Only the case changed: still verified, nothing to send.
    if !updated.email_verified {
        verification::send_link(&state, &updated).await.or_internal()?;
    }
    Ok(updated)
}

/// Mail a new verification link to your (unverified) email, replacing the
/// last one. At most one per `RESEND_SECONDS`.
#[post("/api/auth/email/verify", user: CurrentUser, state: Extension<AppState>)]
pub async fn resend_verification() -> Result<(), HttpError> {
    let user = user.0;
    if user.email_verified {
        return Err(bad_request("your email is already confirmed".into()));
    }
    let recent =
        db::email_verifications::sent_within(&state.db, user.id, verification::RESEND_SECONDS).await.or_internal()?;
    if recent {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "we just sent one; give it a minute, and check your spam folder",
        ));
    }
    verification::send_link(&state, &user).await.or_internal()
}

/// Change your password, or set one on an account that signs in with Google
/// only. Signs out every other device.
#[post("/api/auth/password", user: CurrentUser, state: Extension<AppState>, jar: CookieJar)]
pub async fn change_password(current_password: Option<String>, new_password: String) -> Result<(), HttpError> {
    auth::check_password(&new_password).map_err(|err| bad_request(err.message().into()))?;
    confirm_password(&state, user.0.id, current_password).await?;

    let hash = password::hash(new_password).await.map_err(|_| internal())?;
    db::passwords::set(&state.db, user.0.id, &hash).await.or_internal()?;
    sign_out_others(&state, user.0.id, &jar).await?;
    tracing::info!(user_id = %user.0.id, "changed password");
    Ok(())
}

/// Ends every session but this one. Returns how many it ended.
#[post("/api/auth/sessions/others", user: CurrentUser, state: Extension<AppState>, jar: CookieJar)]
pub async fn sign_out_other_devices() -> Result<u64, HttpError> {
    sign_out_others(&state, user.0.id, &jar).await
}

/// How recently an account without a password must have signed in to
/// delete itself; signing in again stands in for typing the password.
pub const DELETE_SIGN_IN_MINUTES: i32 = 10;

/// Deletes the signed-in account and everything in it, for good. Only the
/// account's own session can, and it has to prove it's still its owner:
/// `confirm_email` must be the account's email (so it can't happen by
/// accident), and the password must be given when there is one. Accounts
/// that sign in with Google or Apple only must have signed in within
/// `DELETE_SIGN_IN_MINUTES` instead, so a session left open on a shared
/// computer isn't enough.
///
/// Apple's refresh tokens are revoked afterwards, as App Review requires
/// (`revoke_apple`).
///
/// The session cookie isn't cleared here, but its session is gone with the
/// account, so it no longer signs anyone in.
#[post("/api/auth/account/delete", user: CurrentUser, state: Extension<AppState>, jar: CookieJar)]
pub async fn delete_account(confirm_email: String, current_password: Option<String>) -> Result<(), HttpError> {
    let user = user.0;
    if !user.is_email(&confirm_email) {
        return Err(bad_request("type your account's email to confirm".into()));
    }

    if db::account::has_password(&state.db, user.id).await.or_internal()? {
        confirm_password(&state, user.id, current_password).await?;
    } else {
        // CurrentUser already found this cookie's session, so it's there.
        let token = jar.get(SESSION_COOKIE).map(|c| c.value().to_owned()).unwrap_or_default();
        let recent = db::sessions::is_recent(&state.db, &session::hash_token(&token), DELETE_SIGN_IN_MINUTES)
            .await
            .or_internal()?;
        if !recent {
            return Err(HttpError::new(
                StatusCode::FORBIDDEN,
                "for your security, sign out and sign in again, then delete your account",
            ));
        }
    }

    // Read first: they go with the account.
    let apple_tokens = db::identities::refresh_tokens(&state.db, user.id, apple::PROVIDER).await.or_internal()?;
    db::users::delete(&state.db, user.id).await.or_internal()?;
    tracing::info!(user_id = %user.id, "deleted account");
    revoke_apple(&state, user.id, apple_tokens);
    Ok(())
}

/// Revokes a deleted account's Apple refresh tokens in the background, so
/// the deletion doesn't wait on Apple. Failures are logged; the account is
/// gone either way.
#[cfg(feature = "server")]
fn revoke_apple(state: &AppState, user_id: uuid::Uuid, tokens: Vec<db::identities::RefreshToken>) {
    if tokens.is_empty() {
        return;
    }
    let Some(apple) = state.apple.clone() else {
        tracing::error!(%user_id, "deleted account has Apple tokens, but Sign in with Apple isn't configured to revoke them");
        return;
    };
    tokio::spawn(async move {
        for token in tokens {
            match apple.revoke(&token.token, token.client.as_deref()).await {
                Ok(()) => tracing::info!(%user_id, "revoked Apple sign-in"),
                Err(err) => tracing::error!(%user_id, "revoking Apple sign-in: {err}"),
            }
        }
    });
}

#[cfg(feature = "server")]
fn internal() -> HttpError {
    HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

/// Ok when the account has no password, or `current` is it.
#[cfg(feature = "server")]
async fn confirm_password(state: &AppState, user_id: uuid::Uuid, current: Option<String>) -> Result<(), HttpError> {
    let Some(hash) = db::passwords::find_by_user(&state.db, user_id).await.or_internal()? else {
        return Ok(());
    };
    let current = current.unwrap_or_default();
    let wrong = || HttpError::new(StatusCode::FORBIDDEN, "your current password is wrong");
    if current.chars().count() > auth::PASSWORD_MAX_CHARS {
        return Err(wrong());
    }
    if password::verify(current, Some(hash)).await.map_err(|_| internal())? {
        Ok(())
    } else {
        tracing::info!(%user_id, "wrong current password on an account change");
        Err(wrong())
    }
}

#[cfg(feature = "server")]
async fn sign_out_others(state: &AppState, user_id: uuid::Uuid, jar: &CookieJar) -> Result<u64, HttpError> {
    // CurrentUser already found this cookie's session, so it's there.
    let token = jar.get(SESSION_COOKIE).map(|c| c.value().to_owned()).unwrap_or_default();
    db::sessions::delete_others(&state.db, user_id, &session::hash_token(&token)).await.or_internal()
}
