//! Sign-in: Google, Apple (in the apps), or email and password, all ending
//! in a server-side session; verifying the emails Google and Apple don't
//! vouch for; and resetting forgotten passwords; and who counts as an admin
//! by email domain.
pub mod admin_domain;
pub mod apple;
pub mod apple_identity;
pub mod google;
pub mod password;
pub mod reset;
pub mod session;
pub mod verification;
