//! Admins by email domain: with ADMIN_EMAIL_DOMAIN set (say `rotomodo.com`),
//! every account with a verified address at exactly that domain becomes an
//! admin (`users.is_superuser`) the next time it's seen signed in. Verified
//! matters: anyone can type an address, only the inbox's owner can confirm it.
//!
//! It only ever grants. An admin who later moves to another address stays
//! one until taken off by hand (docs/guides/admin.md).

use std::env;

use models::user::User;

#[derive(Clone, Debug, PartialEq)]
pub struct AdminDomain {
    /// Lowercase, with the `@`: `@rotomodo.com`.
    suffix: String,
}

impl AdminDomain {
    /// `None` when ADMIN_EMAIL_DOMAIN is unset or empty.
    pub fn from_env() -> Option<Self> {
        let domain = Self::parse(&env::var("ADMIN_EMAIL_DOMAIN").unwrap_or_default());
        if let Some(domain) = &domain {
            tracing::info!(domain = %domain.suffix, "verified accounts at this domain are admins");
        }
        domain
    }

    /// Takes `rotomodo.com` or `@rotomodo.com`, in any case.
    fn parse(raw: &str) -> Option<Self> {
        let domain = raw.trim().trim_start_matches('@').to_lowercase();
        if domain.is_empty() {
            return None;
        }
        Some(Self { suffix: format!("@{domain}") })
    }

    /// Whether `user` should be made an admin and isn't yet.
    pub fn grants(&self, user: &User) -> bool {
        !user.is_superuser && user.email_verified && user.email.to_lowercase().ends_with(&self.suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(email: &str, verified: bool, admin: bool) -> User {
        User {
            id: Default::default(),
            username: None,
            email: email.into(),
            is_superuser: admin,
            created_at: Default::default(),
            updated_at: Default::default(),
            email_verified: verified,
            avatar_url: None,
            bio: None,
            social_links: vec![],
            suspended_at: None,
            is_guest: false,
            is_app: false,
        }
    }

    #[test]
    fn parses_with_or_without_the_at() {
        assert_eq!(AdminDomain::parse(" @Rotomodo.com "), AdminDomain::parse("rotomodo.com"));
        assert_eq!(AdminDomain::parse(""), None);
        assert_eq!(AdminDomain::parse("  @ "), None);
    }

    #[test]
    fn grants_verified_addresses_at_exactly_the_domain() {
        let domain = AdminDomain::parse("rotomodo.com").unwrap();
        assert!(domain.grants(&user("ray@rotomodo.com", true, false)));
        assert!(domain.grants(&user("Ray@ROTOMODO.com", true, false)));
        // Unverified: anyone could have typed it.
        assert!(!domain.grants(&user("ray@rotomodo.com", false, false)));
        // Look-alikes.
        assert!(!domain.grants(&user("ray@notrotomodo.com", true, false)));
        assert!(!domain.grants(&user("ray@rotomodo.com.evil.test", true, false)));
        assert!(!domain.grants(&user("ray@mail.rotomodo.com", true, false)));
        // Already one: nothing to do.
        assert!(!domain.grants(&user("ray@rotomodo.com", true, true)));
    }
}
