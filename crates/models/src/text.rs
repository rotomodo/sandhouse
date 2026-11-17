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

/// Whether `text` is at most `max` characters (not bytes). Stops counting
/// at `max`.
pub fn fits(text: &str, max: usize) -> bool {
    text.len() <= max || text.chars().nth(max).is_none()
}

/// `text` isn't empty, or `message`.
pub fn required(text: &str, message: &str) -> Result<(), Invalid> {
    if text.is_empty() { Err(Invalid::new(message)) } else { Ok(()) }
}

/// `text` is at most `max` characters, or "{what} at most {max}
/// characters": `what` comes with its verb ("titles are", "a shape's text
/// is").
pub fn at_most(text: &str, max: usize, what: &str) -> Result<(), Invalid> {
    if fits(text, max) { Ok(()) } else { Err(Invalid(format!("{what} at most {max} characters"))) }
}

/// `text` is at most `max` characters, or "{what} is too long (at most
/// {max} characters)".
pub fn not_too_long(text: &str, max: usize, what: &str) -> Result<(), Invalid> {
    if fits(text, max) { Ok(()) } else { Err(Invalid(format!("{what} is too long (at most {max} characters)"))) }
}

/// `text` is at most `max` characters, or "keep {what} to {max}
/// characters".
pub fn keep_to(text: &str, max: usize, what: &str) -> Result<(), Invalid> {
    if fits(text, max) { Ok(()) } else { Err(Invalid(format!("keep {what} to {max} characters"))) }
}

/// `text` is something and at most `max` characters: "{what} can't be
/// empty", or `not_too_long`'s message.
pub fn filled(text: &str, max: usize, what: &str) -> Result<(), Invalid> {
    if text.is_empty() {
        return Err(Invalid(format!("{what} can't be empty")));
    }
    not_too_long(text, max, what)
}

/// Trims `text` where it is: no new allocation, and nothing moved when
/// there's nothing to trim.
pub fn trim_in_place(text: &mut String) {
    text.truncate(text.trim_end().len());
    let start = text.len() - text.trim_start().len();
    if start > 0 {
        text.drain(..start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_count_characters_not_bytes() {
        assert!(fits("ééé", 3));
        assert!(!fits("éééé", 3));
        assert!(fits("", 0));
        assert_eq!(at_most("abcd", 3, "titles are"), Err(Invalid("titles are at most 3 characters".into())));
        assert_eq!(at_most("abc", 3, "titles are"), Ok(()));
        assert_eq!(
            not_too_long("abcd", 3, "your bio"),
            Err(Invalid("your bio is too long (at most 3 characters)".into()))
        );
        assert_eq!(keep_to("abcd", 3, "the title"), Err(Invalid("keep the title to 3 characters".into())));
    }

    #[test]
    fn filled_needs_something_that_fits() {
        assert_eq!(filled("", 3, "title"), Err(Invalid("title can't be empty".into())));
        assert_eq!(filled("abcd", 3, "title"), Err(Invalid("title is too long (at most 3 characters)".into())));
        assert_eq!(filled("abc", 3, "title"), Ok(()));
        assert_eq!(required("", "give it a name"), Err(Invalid("give it a name".into())));
    }

    #[test]
    fn trims_in_place() {
        for (before, after) in [("  a b \n", "a b"), ("a", "a"), ("   ", ""), ("", ""), (" é", "é")] {
            let mut text = before.to_owned();
            trim_in_place(&mut text);
            assert_eq!(text, after);
        }
    }
}
