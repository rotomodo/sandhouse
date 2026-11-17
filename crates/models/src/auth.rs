//! Email + password sign-in rules, shared so the sign-in page can show the
//! same limits the server enforces.

use super::slug::slug_enum;

/// NIST 800-63B: at least 8, no composition rules, and room for passphrases.
pub const PASSWORD_MIN_CHARS: usize = 8;
/// Bounds the work a single sign-in attempt can ask Argon2 for.
pub const PASSWORD_MAX_CHARS: usize = 128;
/// The longest address SMTP allows.
pub const EMAIL_MAX_CHARS: usize = 254;

slug_enum! {
    /// Why a sign-in or sign-up form was turned away. The server redirects to
    /// `/signin?error=<slug>`, so only these fixed messages ever reach the page,
    /// never text from the query string.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum AuthError {
        /// Wrong email or password. Deliberately doesn't say which.
        Invalid = "invalid",
        EmailTaken = "taken",
        BadEmail = "email",
        BadPassword = "password",
        /// An admin suspended the account.
        Suspended = "suspended",
        /// A desktop app's Google sign-in didn't come back in time, or its
        /// code was refused (`backend::auth::app_sign_in`).
        GoogleFailed = "google",
        /// Sign in with Apple (in the apps) didn't go through.
        Apple = "apple",
        /// Apple signed someone in without an email it vouches for.
        AppleNoEmail = "apple-email",
    }
}

impl AuthError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => "We didn't recognize that log in.",
            Self::EmailTaken => "There's already an account with that email. Sign in instead.",
            Self::BadEmail => "That doesn't look like an email address.",
            Self::BadPassword => "Passwords need 8 to 128 characters.",
            Self::Suspended => {
                "This account has been suspended. If you think that's a mistake, contact support@rotomodo.com."
            }
            Self::GoogleFailed => "Signing in with Google didn't finish. Try again.",
            Self::Apple => "Sign in with Apple didn't work. Please try again.",
            Self::AppleNoEmail => "Apple sign in failed. Try signing in with your email instead.",
        }
    }
}

slug_enum! {
    /// Why the reset-password form was turned away. The server redirects to
    /// `/reset?error=<slug>` (plus the token, when it's still good), so only
    /// these fixed messages reach the page.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ResetError {
        BadPassword = "password",
        /// The two password fields didn't match.
        Mismatch = "mismatch",
        /// Unknown, used, expired, or sent to an address the account has since
        /// changed. The fix is the same for all: ask for another.
        LinkDead = "link",
    }
}

impl ResetError {
    pub fn message(self) -> &'static str {
        match self {
            Self::BadPassword => AuthError::BadPassword.message(),
            Self::Mismatch => "The passwords don't match. Type the same one twice.",
            Self::LinkDead => "That link has expired or was already used. Ask for a new one below.",
        }
    }
}

/// A plausible address: something@something, no spaces. Whether it's real is
/// for a verification email to find out.
pub fn check_email(email: &str) -> Result<(), AuthError> {
    let plausible = email.chars().count() <= EMAIL_MAX_CHARS
        && !email.chars().any(char::is_whitespace)
        && email.rsplit_once('@').is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty());
    if plausible { Ok(()) } else { Err(AuthError::BadEmail) }
}

/// An email as typed, trimmed, if `check_email` takes it.
pub fn clean_email(email: &str) -> Result<&str, AuthError> {
    let email = email.trim();
    check_email(email)?;
    Ok(email)
}

pub fn check_password(password: &str) -> Result<(), AuthError> {
    let chars = password.chars().count();
    if (PASSWORD_MIN_CHARS..=PASSWORD_MAX_CHARS).contains(&chars) { Ok(()) } else { Err(AuthError::BadPassword) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs_round_trip() {
        round_trips::<AuthError>();
        round_trips::<ResetError>();
        assert_eq!(AuthError::from_slug("<script>"), None);
        assert_eq!(ResetError::from_slug("invalid"), None);
    }

    #[test]
    fn emails() {
        assert!(check_email("a@b.c").is_ok());
        assert!(check_email("a@b").is_ok());
        for bad in ["", "ab", "@b.c", "a@", "a b@c.d", &format!("{}@b.c", "a".repeat(254))] {
            assert_eq!(check_email(bad), Err(AuthError::BadEmail), "{bad:?}");
        }
    }

    #[test]
    fn passwords() {
        assert!(check_password("12345678").is_ok());
        // Counted in characters, not bytes.
        assert!(check_password(&"é".repeat(128)).is_ok());
        assert!(check_password("1234567").is_err());
        assert!(check_password(&"a".repeat(129)).is_err());
    }
}
