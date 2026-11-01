//! Sign-in: Google, or email and password, both ending in a server-side
//! session; verifying the emails Google doesn't vouch for; and resetting
//! forgotten passwords; and who counts as an admin by email domain. The
//! desktop apps sign in with Google through the system's browser
//! (`app_sign_in`).
pub mod admin_domain;
pub mod app_sign_in;
pub mod google;
pub mod password;
pub mod reset;
pub mod session;
pub mod verification;
