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
pub mod space_docs;
pub mod spaces;
pub mod sync;
pub mod webhooks;
pub mod work_items;

use std::borrow::Cow;

use models::Invalid;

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

/// A failed check (`Page::validate` and friends, a document refused) is
/// the caller's to fix: a 400 with its message.
impl From<Invalid> for ActionError {
    fn from(invalid: Invalid) -> Self {
        ActionError::BadRequest(invalid.0)
    }
}

/// A message of the action's own, for something the caller sent, as a 400.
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
    fn nothing_found_is_not_found() {
        assert!(matches!(None::<()>.found("gone".into()), Err(ActionError::NotFound(message)) if message == "gone"));
        assert!(false.found("gone".into()).is_err());
        assert!(true.found("gone".into()).is_ok());
    }
}
