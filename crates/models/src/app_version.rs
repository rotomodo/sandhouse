//! Which versions of the native apps the server works with, so an app can
//! say "update available" or, when it's too old to talk to this server,
//! "update required" (`ui::native::gate`). The website never needs this:
//! it's always the server's own version.
//!
//! The apps call `api::app_version` before anything else. Keep that call
//! and this type as they are: they're the one thing every app ever
//! released relies on.

use serde::{Deserialize, Serialize};

/// The oldest app this server still works with. Raise it to the version
/// that has the fix when a change breaks older apps: a server function
/// removed, renamed or given different arguments, or a wire type changed
/// in a way older apps can't read. Apps older than this are asked to update
/// before they can do anything.
pub const MIN_APP_VERSION: &str = "0.1.0";

/// What `api::app_version` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppVersions {
    /// The newest release: the server's own version, which is the
    /// workspace's (root `Cargo.toml`).
    pub latest: String,
    /// `MIN_APP_VERSION`.
    pub minimum: String,
}

/// Whether version `a` comes before `b`. Both are `major.minor.patch`;
/// anything after a `-` or `+` is ignored, and a part that isn't a number
/// counts as 0, so a malformed version never blocks anyone.
pub fn is_older(a: &str, b: &str) -> bool {
    parts(a) < parts(b)
}

fn parts(version: &str) -> [u64; 3] {
    let core = version.trim().split(['-', '+']).next().unwrap_or_default();
    let mut parts = [0; 3];
    for (slot, part) in parts.iter_mut().zip(core.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::is_older;

    #[test]
    fn compares_by_number_not_text() {
        assert!(is_older("0.1.0", "0.2.0"));
        assert!(is_older("0.9.0", "0.10.0"));
        assert!(is_older("1.2.3", "1.2.10"));
        assert!(!is_older("0.2.0", "0.1.9"));
        assert!(!is_older("0.2.0", "0.2.0"));
    }

    #[test]
    fn ignores_suffixes_and_survives_junk() {
        assert!(!is_older("0.2.0-beta.1", "0.2.0"));
        assert!(!is_older("0.2.0+build.5", "0.2.0"));
        assert!(is_older("0.2", "0.2.1"));
        assert!(!is_older("garbage", ""));
        assert!(is_older("", "0.0.1"));
    }
}
