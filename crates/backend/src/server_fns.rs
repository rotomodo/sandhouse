//! What the server functions (`api`) need from `backend` in Dioxus's types:
//! errors as `HttpError`, uploads read from a `FileStream`, and the checks
//! that answer with them.
//!
//! The only code in `backend` that knows about Dioxus, and only compiled
//! with the `dioxus` feature, which `api` turns on. Everything else here
//! answers in its own types (`ActionError`, `StoreError`, `ApiError`, ...),
//! so the worker (`crates/worker`) builds `backend` without Dioxus.
//!
//! `error` and `images` re-export what's theirs, so server functions still
//! name `backend::error::OrInternal` or `backend::images::accept`.

use axum::http::StatusCode;
use dioxus::{
    fullstack::FileStream,
    prelude::{HttpError, OrHttpError},
};
use futures_util::StreamExt;
use models::user::User;

use crate::{
    actions::ActionError,
    auth::session::{BoardUser, CurrentUser},
    files::StoreError,
    history::HistoryError,
    images::{self, Encoded, Fit, ImageError},
};

// Errors

/// For server functions: a database error becomes a bare 500 for the browser
/// and the details go to the log, as with `ApiError`. (Returned as-is, a
/// sqlx error's message would reach the browser.)
pub trait OrInternal<T> {
    fn or_internal(self) -> Result<T, HttpError>;
}

impl<T> OrInternal<T> for sqlx::Result<T> {
    fn or_internal(self) -> Result<T, HttpError> {
        self.map_err(internal)
    }
}

/// A database error as `or_internal` answers it: logged, and a bare 500.
pub fn internal(err: sqlx::Error) -> HttpError {
    tracing::error!("database error: {err}");
    server_error()
}

/// A bare 500, for a failure logged where it happened, or not worth
/// telling the browser about.
pub fn server_error() -> HttpError {
    HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

/// For server functions: a lookup or a change that should have hit a row.
/// A database error goes the way of `or_internal`; nothing found (`None`,
/// or `false` from a change that matched no row) is a 404 with `message`,
/// as with `or_not_found`. (Not `or_not_found` on the `Result` itself,
/// which would turn a database error into a 404 too.)
pub trait Found<T> {
    fn found_or(self, message: impl Into<String>) -> Result<T, HttpError>;
}

impl<T> Found<T> for sqlx::Result<Option<T>> {
    fn found_or(self, message: impl Into<String>) -> Result<T, HttpError> {
        self.or_internal()?.or_not_found(message)
    }
}

impl Found<()> for sqlx::Result<bool> {
    fn found_or(self, message: impl Into<String>) -> Result<(), HttpError> {
        self.or_internal()?.or_not_found(message)
    }
}

/// A 400 carrying a validation message (`PostInput::validate` and friends),
/// which is written for the user and safe to show.
pub fn bad_request(message: impl Into<String>) -> HttpError {
    HttpError::new(StatusCode::BAD_REQUEST, message)
}

/// The status the app's own checks give (`bad_request`, `or_not_found`,
/// `or_forbidden`), and a database error logged and answered as a bare 500,
/// as `or_internal` does.
impl From<ActionError> for HttpError {
    fn from(err: ActionError) -> Self {
        match err {
            ActionError::BadRequest(message) => HttpError::new(StatusCode::BAD_REQUEST, message),
            ActionError::NotFound(message) => HttpError::new(StatusCode::NOT_FOUND, message),
            ActionError::Forbidden(message) => HttpError::new(StatusCode::FORBIDDEN, message),
            ActionError::TooMany(message) => HttpError::new(StatusCode::TOO_MANY_REQUESTS, message),
            ActionError::Internal(err) => internal(err),
        }
    }
}

/// An upload that isn't a picture is the user's to fix (400); anything
/// else is a bare 500, logged where it happened (`images::process`).
impl From<ImageError> for HttpError {
    fn from(err: ImageError) -> Self {
        match err {
            ImageError::NotAnImage => bad_request("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF"),
            ImageError::Internal => server_error(),
        }
    }
}

/// Voice not set up is the server's to fix, said plainly; anything else
/// is logged, and a bare 500.
impl From<crate::voice::VoiceError> for HttpError {
    fn from(err: crate::voice::VoiceError) -> Self {
        match err {
            crate::voice::VoiceError::NotSetUp => bad_request("voice isn't set up on this server"),
            err => {
                tracing::error!("voice: {err}");
                server_error()
            }
        }
    }
}

impl From<StoreError> for HttpError {
    fn from(err: StoreError) -> Self {
        tracing::error!("file store: {err}");
        HttpError::new(StatusCode::BAD_GATEWAY, "couldn't store the file; try again")
    }
}

impl From<HistoryError> for HttpError {
    fn from(err: HistoryError) -> Self {
        match err {
            HistoryError::NotFound => HttpError::new(StatusCode::NOT_FOUND, "no such version of the board"),
            HistoryError::Store(err) => err.into(),
            err => {
                tracing::error!("board history: {err}");
                server_error()
            }
        }
    }
}

// Sessions

impl CurrentUser {
    /// For actions that reach other people (posting, messaging, friending,
    /// boards and what's on them): only accounts whose email is verified, so
    /// a throwaway address can't be used to spam. A 403 the browser shows
    /// as-is otherwise. (Actions check `Actor::require_verified` instead.)
    pub fn require_verified(&self) -> Result<(), HttpError> {
        require_verified(&self.0)
    }
}

impl BoardUser {
    /// `CurrentUser::require_verified`. Guests pass: their boards are
    /// theirs alone.
    pub fn require_verified(&self) -> Result<(), HttpError> {
        require_verified(&self.0)
    }
}

fn require_verified(user: &User) -> Result<(), HttpError> {
    if user.email_verified || user.is_guest {
        return Ok(());
    }
    Err(HttpError::new(
        StatusCode::FORBIDDEN,
        "confirm your email first: open the link we sent you, or send a new one from Settings → Account",
    ))
}

// Uploads

/// A picture uploaded as a server function's body, read (see
/// `read_upload`), checked it isn't empty, and redrawn to `fit`. Errors are
/// ready for the browser: 413, 400 for an empty file or one that isn't a
/// picture, 500.
pub async fn accept(file: FileStream, max: usize, fit: Fit) -> Result<Encoded, HttpError> {
    let upload = read_upload(file, max).await?;
    if upload.is_empty() {
        return Err(bad_request("pick a picture first"));
    }
    Ok(images::process(upload, fit).await?)
}

/// A 429 once `recent`, someone's uploads in the last hour, reaches `limit`;
/// `what` they are ("pictures") says which.
pub fn ensure_under_hourly_limit(recent: i64, limit: i64, what: &str) -> Result<(), HttpError> {
    if recent >= limit {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!("that's a lot of {what} for one hour; try again later"),
        ));
    }
    Ok(())
}

/// The whole upload, or a 413 as soon as it passes `max` bytes. Server
/// functions' body isn't size-limited, so this is what stops a huge one.
pub async fn read_upload(mut file: FileStream, max: usize) -> Result<Vec<u8>, HttpError> {
    let too_big = || {
        let mb = max / (1024 * 1024);
        HttpError::new(StatusCode::PAYLOAD_TOO_LARGE, format!("that file is too big; files can be up to {mb} MB"))
    };
    // The browser says how big it is up front; no point reading a file
    // that's too big.
    if file.size().is_some_and(|size| size > max as u64) {
        return Err(too_big());
    }
    let mut upload = Vec::new();
    while let Some(chunk) = file.next().await {
        let chunk = chunk.map_err(|_| bad_request("the upload broke off; try again"))?;
        if upload.len() + chunk.len() > max {
            return Err(too_big());
        }
        upload.extend_from_slice(&chunk);
    }
    Ok(upload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_errors_keep_their_status_and_hide_database_details() {
        let status = |err: ActionError| HttpError::from(err).status;
        assert_eq!(status(ActionError::BadRequest("x".into())), StatusCode::BAD_REQUEST);
        assert_eq!(status(ActionError::NotFound("x".into())), StatusCode::NOT_FOUND);
        assert_eq!(status(ActionError::Forbidden("x".into())), StatusCode::FORBIDDEN);
        assert_eq!(status(ActionError::TooMany("x".into())), StatusCode::TOO_MANY_REQUESTS);
        let internal = HttpError::from(ActionError::Internal(sqlx::Error::RowNotFound));
        assert_eq!(internal.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(internal.message.as_deref(), Some("internal error"));
    }
}
