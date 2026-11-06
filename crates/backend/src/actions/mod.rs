//! What people do in a board, once, for every way in: the app's server
//! functions (the `api` crate) and the MCP tools (`mcp::tools`) are thin
//! adapters over these. An action checks who's asking (`Actor`), trims and
//! validates, makes the `db` calls and says what went wrong as an
//! `ActionError`, which each adapter turns into its own kind of error: an
//! HTTP status for the app, a refusal the assistant reads for MCP.
//!
//! What only one way in needs stays in its adapter: MCP's partial edits,
//! usernames and slugs, its friendlier up-front checks of a space; the
//! app's pasted cards. An adapter that has its own steps between the
//! access check and the action checks first with the same `Actor`, which
//! remembers what it looked up, so the action's own check costs nothing
//! more. See docs/guides/actions.md.

pub mod actor;
pub mod apps;
pub mod chats;
pub mod diagrams;
pub mod images;
pub mod latex;
pub mod meetings;
pub mod pages;
pub mod slides;
pub mod spaces;
pub mod study;
pub mod work_items;

use std::borrow::Cow;

use dioxus::prelude::HttpError;
use axum::http::StatusCode;

pub use actor::{Actor, Need, Via};

/// Why an action didn't go through.
#[derive(Debug)]
pub enum ActionError {
    /// Something the caller sent is wrong: a validation message, written
    /// for people and safe to show (400).
    BadRequest(String),
    /// No such thing, or not one the caller may know of (404).
    NotFound(Cow<'static, str>),
    /// They may not (403).
    Forbidden(Cow<'static, str>),
    /// Too many of these lately, like pictures in an hour (429).
    TooMany(Cow<'static, str>),
    /// A database error: logged, and reported only as an internal error.
    Internal(sqlx::Error),
}

pub type ActionResult<T> = Result<T, ActionError>;

impl ActionError {
    /// What to tell the caller (for `Internal`, only that).
    pub fn message(&self) -> Cow<'_, str> {
        match self {
            ActionError::BadRequest(message) => Cow::Borrowed(message),
            ActionError::NotFound(message) | ActionError::Forbidden(message) | ActionError::TooMany(message) => {
                Cow::Borrowed(message)
            }
            ActionError::Internal(_) => Cow::Borrowed("internal error"),
        }
    }
}

impl From<sqlx::Error> for ActionError {
    fn from(err: sqlx::Error) -> Self {
        ActionError::Internal(err)
    }
}

/// For server functions: the status the app's own checks give
/// (`bad_request`, `or_not_found`, `or_forbidden`), and a database error
/// logged and answered as a bare 500, as `or_internal` does.
impl From<ActionError> for HttpError {
    fn from(err: ActionError) -> Self {
        match err {
            ActionError::BadRequest(message) => HttpError::new(StatusCode::BAD_REQUEST, message),
            ActionError::NotFound(message) => HttpError::new(StatusCode::NOT_FOUND, message),
            ActionError::Forbidden(message) => HttpError::new(StatusCode::FORBIDDEN, message),
            ActionError::TooMany(message) => HttpError::new(StatusCode::TOO_MANY_REQUESTS, message),
            ActionError::Internal(err) => crate::error::internal(err),
        }
    }
}

/// A validation message (`Page::validate` and friends) as a 400.
fn invalid(message: String) -> ActionError {
    ActionError::BadRequest(message)
}

/// A lookup or a change that should have hit a row: nothing found (`None`,
/// or `false` from a change that matched no row) is `NotFound` with
/// `message`.
trait Found<T> {
    fn found(self, message: Cow<'static, str>) -> ActionResult<T>;
}

impl<T> Found<T> for Option<T> {
    fn found(self, message: Cow<'static, str>) -> ActionResult<T> {
        self.ok_or(ActionError::NotFound(message))
    }
}

impl Found<()> for bool {
    fn found(self, message: Cow<'static, str>) -> ActionResult<()> {
        if self { Ok(()) } else { Err(ActionError::NotFound(message)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_keep_their_status_and_hide_database_details() {
        let status = |err: ActionError| HttpError::from(err).status;
        assert_eq!(status(ActionError::BadRequest("x".into())), StatusCode::BAD_REQUEST);
        assert_eq!(status(ActionError::NotFound("x".into())), StatusCode::NOT_FOUND);
        assert_eq!(status(ActionError::Forbidden("x".into())), StatusCode::FORBIDDEN);
        assert_eq!(status(ActionError::TooMany("x".into())), StatusCode::TOO_MANY_REQUESTS);
        let internal = HttpError::from(ActionError::Internal(sqlx::Error::RowNotFound));
        assert_eq!(internal.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(internal.message.as_deref(), Some("internal error"));
    }

    #[test]
    fn nothing_found_is_not_found() {
        assert!(matches!(None::<()>.found("gone".into()), Err(ActionError::NotFound(message)) if message == "gone"));
        assert!(false.found("gone".into()).is_err());
        assert!(true.found("gone".into()).is_ok());
    }
}
