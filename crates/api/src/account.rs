//! The signed-in user's own account.
//!
//! Anything that checks a password lives under `/api/auth/`, so nginx's
//! tighter auth rate limit covers guessing through it too.

use dioxus::prelude::*;

use models::{
    account::{AccountDetails, WorkItemsLayout},
    theme::Appearance,
    user::{ProfileInput, User},
};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::{
        apple, password,
        session::{CurrentSession, CurrentUser, MaybeUser},
        verification,
    },
    db,
    error::{OrInternal, bad_request, server_error},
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

/// Whether you get emails about inbox notifications left unopened for a
/// day (`backend::inbox_emails`).
#[get("/api/account/inbox-emails", user: CurrentUser, state: Extension<AppState>)]
pub async fn inbox_emails() -> Result<bool, HttpError> {
    db::inbox_emails::enabled(&state.db, user.0.id).await.or_internal()
}

#[post("/api/account/inbox-emails", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_inbox_emails(enabled: bool) -> Result<(), HttpError> {
    db::inbox_emails::set_enabled(&state.db, user.0.id, enabled).await.or_internal()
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
    let username = User::clean_username(&username)?;
    let updated = db::users::set_username(&state.db, user.0.id, &username).await.or_internal()?;
    updated.ok_or_else(|| HttpError::new(StatusCode::CONFLICT, "that username is taken"))
}

/// Replace your bio and links. Returns the updated user.
#[post("/api/account/profile", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_profile(input: ProfileInput) -> Result<User, HttpError> {
    let input = input.clean()?;
    let domains = input.link_domains();
    db::users::set_profile(&state.db, user.0.id, input.bio(), &input.social_links, &domains).await.or_internal()
}

/// The profile form's Save: your username, and your bio and links, either
/// left out (`None`), all or nothing. Returns the updated user.
#[post("/api/account/profile/save", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_profile(username: Option<String>, profile: Option<ProfileInput>) -> Result<User, HttpError> {
    let username = username.as_deref().map(User::clean_username).transpose()?;
    let profile = profile.map(ProfileInput::clean).transpose()?;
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
    let email = auth::clean_email(&email).map_err(|err| bad_request(err.message()))?;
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
        return Err(bad_request("your email is already confirmed"));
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
#[post("/api/auth/password", session: CurrentSession, state: Extension<AppState>)]
pub async fn change_password(current_password: Option<String>, new_password: String) -> Result<(), HttpError> {
    auth::check_password(&new_password).map_err(|err| bad_request(err.message()))?;
    let user_id = session.user.id;
    confirm_password(&state, user_id, current_password).await?;

    let hash = password::hash(new_password).await.map_err(|_| server_error())?;
    db::passwords::set(&state.db, user_id, &hash).await.or_internal()?;
    sign_out_others(&state, &session).await?;
    tracing::info!(%user_id, "changed password");
    Ok(())
}

/// Ends every session but this one. Returns how many it ended.
#[post("/api/auth/sessions/others", session: CurrentSession, state: Extension<AppState>)]
pub async fn sign_out_other_devices() -> Result<u64, HttpError> {
    sign_out_others(&state, &session).await
}

/// How recently an account without a password must have signed in to
/// delete itself; signing in again stands in for typing the password.
pub const DELETE_SIGN_IN_MINUTES: i32 = 10;

/// Deletes the signed-in account and everything in it, for good. Only the
/// account's own session can, and it has to prove it's still its owner:
/// `confirm_email` must be the account's email (so it can't happen by
/// accident), and either its password is given or it signed in within
/// `DELETE_SIGN_IN_MINUTES`, so a session left open on a shared computer
/// isn't enough. Signing in again only stands in for the password when the
/// account has none, or signs in with Google or Apple too: someone who
/// signed up with a password and later linked Google may never have known
/// it or long forgotten it.
///
/// Apple's refresh tokens are revoked afterwards, as App Review requires
/// (`revoke_apple`).
///
/// The session cookie isn't cleared here, but its session is gone with the
/// account, so it no longer signs anyone in.
#[post("/api/auth/account/delete", session: CurrentSession, state: Extension<AppState>)]
pub async fn delete_account(confirm_email: String, current_password: Option<String>) -> Result<(), HttpError> {
    let user = &session.user;
    if !user.is_email(&confirm_email) {
        return Err(bad_request("type your account's email to confirm"));
    }

    let has_password = db::account::has_password(&state.db, user.id).await.or_internal()?;
    let linked = db::account::has_identity(&state.db, user.id, "google").await.or_internal()?
        || db::account::has_identity(&state.db, user.id, apple::PROVIDER).await.or_internal()?;
    match current_password.filter(|typed| !typed.is_empty()) {
        Some(typed) if has_password => confirm_password(&state, user.id, Some(typed)).await?,
        _ if !has_password || linked => {
            let recent =
                db::sessions::is_recent(&state.db, &session.hash, DELETE_SIGN_IN_MINUTES).await.or_internal()?;
            if !recent {
                return Err(HttpError::new(
                    StatusCode::FORBIDDEN,
                    "for your security, sign out and sign in again, then delete your account",
                ));
            }
        }
        _ => return Err(HttpError::new(StatusCode::FORBIDDEN, "type your current password")),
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
    if password::verify(current, Some(hash)).await.map_err(|_| server_error())? {
        Ok(())
    } else {
        tracing::info!(%user_id, "wrong current password on an account change");
        Err(wrong())
    }
}

#[cfg(feature = "server")]
async fn sign_out_others(state: &AppState, session: &CurrentSession) -> Result<u64, HttpError> {
    db::sessions::delete_others(&state.db, session.user.id, &session.hash).await.or_internal()
}
