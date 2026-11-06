use serde::{Deserialize, Serialize};

/// Liveness plus a real round trip to postgres: served at `/api/health` for
/// the container healthcheck and by the `status` server function for the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub database: String,
    /// Version of the pgvector extension, once the database is reachable.
    pub pgvector: Option<String>,
}

impl Health {
    pub fn is_ok(&self) -> bool {
        self.status == "ok"
    }
}

/// How one part of the system is doing, on `/isalive`, worst last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Working.
    Green,
    /// Working, but slow, behind, or not set up (and so off).
    Yellow,
    /// Down: what it does is broken.
    Red,
}

impl Level {
    pub fn emoji(self) -> &'static str {
        match self {
            Level::Green => "🟢",
            Level::Yellow => "🟡",
            Level::Red => "🔴",
        }
    }
}

/// One thing `/isalive` looked at: a service, a container, a connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// `level`'s emoji.
    pub status: String,
    pub level: Level,
    /// What it found: a version, a count, or what went wrong.
    pub detail: String,
    /// How long it took to find out.
    pub ms: u64,
}

impl Check {
    pub fn new(name: impl Into<String>, level: Level, detail: impl Into<String>, ms: u64) -> Self {
        Check { name: name.into(), status: level.emoji().to_owned(), level, detail: detail.into(), ms }
    }
}

/// Everything `/isalive` looked at, from the copy of the app that answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The worst of the checks' emoji.
    pub status: String,
    pub level: Level,
    /// Which copy of the app answered (its container's host name).
    pub instance: Option<String>,
    pub version: String,
    pub checked_at: chrono::DateTime<chrono::Utc>,
    pub checks: Vec<Check>,
}

impl Report {
    pub fn new(
        instance: Option<String>,
        version: String,
        checked_at: chrono::DateTime<chrono::Utc>,
        checks: Vec<Check>,
    ) -> Self {
        let level = checks.iter().map(|check| check.level).max().unwrap_or(Level::Green);
        Report { status: level.emoji().to_owned(), level, instance, version, checked_at, checks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_as_bad_as_its_worst_check() {
        let check = |level| Check::new("x", level, "", 0);
        let at = chrono::Utc::now();
        let report =
            Report::new(None, "1".into(), at, vec![check(Level::Green), check(Level::Red), check(Level::Yellow)]);
        assert_eq!((report.level, report.status.as_str()), (Level::Red, "🔴"));
        let report = Report::new(None, "1".into(), at, vec![check(Level::Green), check(Level::Yellow)]);
        assert_eq!(report.level, Level::Yellow);
        assert_eq!(Report::new(None, "1".into(), at, vec![]).level, Level::Green);
    }
}
