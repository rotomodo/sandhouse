use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use dioxus::prelude::{HttpError, OrHttpError};
use serde_json::json;

use crate::server::images::ImageError;

/// An error a handler can return with `?`. Answers `{"error": message}`;
/// internal details go to the log, never the response.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: &'static str,
}

impl ApiError {
    pub fn new(status: StatusCode, message: &'static str) -> Self {
        Self { status, message }
    }

    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "not signed in")
    }

    pub fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!("database error: {err}");
        Self::internal()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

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

/// An upload that isn't a picture is the user's to fix (400); anything
/// else is a bare 500, logged where it happened (`images::process`).
impl From<ImageError> for HttpError {
    fn from(err: ImageError) -> Self {
        match err {
            ImageError::NotAnImage => bad_request("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF".into()),
            ImageError::Internal => HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
        }
    }
}

/// A 400 carrying a validation message (`PostInput::validate` and friends),
/// which is written for the user and safe to show.
pub fn bad_request(message: String) -> HttpError {
    HttpError::new(StatusCode::BAD_REQUEST, message)
}
