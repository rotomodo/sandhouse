//! The footer's contact form (`ui::components::contact`), which emails
//! support (`api::contact`).

use crate::text::Invalid;

/// Where contact messages go, and the address shown for writing to us
/// directly.
pub const SUPPORT_EMAIL: &str = "support@rotomodo.com";

/// The longest message the form takes, in characters.
pub const MESSAGE_MAX: usize = 5000;

/// Messages one signed-in person can send in an hour.
pub const PER_PERSON_PER_HOUR: i64 = 5;

/// Messages everyone signed out can send in an hour, together: they can't be
/// told apart, so they share one allowance.
pub const SIGNED_OUT_PER_HOUR: i64 = 30;

/// The message, trimmed, or why it can't be sent.
pub fn clean_message(message: &str) -> Result<String, Invalid> {
    let message = message.trim();
    if message.is_empty() {
        return Err("write a message first".into());
    }
    if message.chars().count() > MESSAGE_MAX {
        return Err(Invalid(format!("keep it under {MESSAGE_MAX} characters")));
    }
    Ok(message.to_owned())
}

/// The reply address, trimmed, or why it won't do. Only a rough check: the
/// server's mail library has the last word.
pub fn clean_email(email: &str) -> Result<String, Invalid> {
    let email = email.trim();
    let shaped = email.len() <= 254
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        && email.split_once('@').is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.'));
    if shaped { Ok(email.to_owned()) } else { Err("enter an email address we can reply to".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_trimmed_and_bounded() {
        assert_eq!(clean_message("  hi there \n").unwrap(), "hi there");
        assert!(clean_message(" \n ").is_err());
        assert!(clean_message(&"a".repeat(MESSAGE_MAX)).is_ok());
        assert!(clean_message(&"a".repeat(MESSAGE_MAX + 1)).is_err());
    }

    #[test]
    fn reply_addresses_look_like_email() {
        assert_eq!(clean_email(" sam@example.com ").unwrap(), "sam@example.com");
        assert!(clean_email("").is_err());
        assert!(clean_email("sam").is_err());
        assert!(clean_email("@example.com").is_err());
        assert!(clean_email("sam@localhost").is_err());
        assert!(clean_email("sam @example.com").is_err());
        assert!(clean_email("sam@example.com\r\nBcc: x@y.z").is_err());
    }
}
