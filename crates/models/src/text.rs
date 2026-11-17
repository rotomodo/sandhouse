//! Checking what people type: why it won't do (`Invalid`), the limits
//! input types' `validate` methods check it against, and trimming it.

use std::fmt;

/// Why something someone sent won't do: a message written for them, safe
/// to show as it is. Every check in this crate answers with one, and so
/// does a document refused (`space_doc::DocError` is this type). The
/// server answers it as a 400: `HttpError` converts from it (with the
/// `dioxus` feature), and so does `backend`'s `ActionError`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid(pub String);

impl Invalid {
    pub fn new(message: impl Into<String>) -> Self {
        Invalid(message.into())
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Invalid {}

impl From<String> for Invalid {
    fn from(message: String) -> Self {
        Invalid(message)
    }
}

impl From<&str> for Invalid {
    fn from(message: &str) -> Self {
        Invalid(message.to_owned())
    }
}

/// For the UI, which shows the message in a `String` signal.
impl From<Invalid> for String {
    fn from(invalid: Invalid) -> Self {
        invalid.0
    }
}

/// A 400 with the message, for server functions (`api`), which answer in
/// `HttpError`.
#[cfg(feature = "dioxus")]
impl From<Invalid> for dioxus::prelude::HttpError {
    fn from(invalid: Invalid) -> Self {
        dioxus::prelude::HttpError::new(dioxus::prelude::StatusCode::BAD_REQUEST, invalid.0)
    }
}
