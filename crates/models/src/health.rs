use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};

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
/// Its JSON has a `status` too, `level`'s emoji (see `Serialize`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Check {
    pub name: String,
    pub level: Level,
    /// What it found: a version, a count, or what went wrong.
    pub detail: String,
    /// How long it took to find out.
    pub ms: u64,
}

impl Check {
    pub fn new(name: impl Into<String>, level: Level, detail: impl Into<String>, ms: u64) -> Self {
        Check { name: name.into(), level, detail: detail.into(), ms }
    }
}

/// As it always read: `status` (the emoji) before `level`.
impl Serialize for Check {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Check", 5)?;
        out.serialize_field("name", &self.name)?;
        out.serialize_field("status", self.level.emoji())?;
        out.serialize_field("level", &self.level)?;
        out.serialize_field("detail", &self.detail)?;
        out.serialize_field("ms", &self.ms)?;
        out.end()
    }
}

/// Everything `/isalive` looked at, from the copy of the app that answered.
/// Its JSON has a `status` too: `level`'s emoji, the worst of the checks'.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Report {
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
        Report { level, instance, version, checked_at, checks }
    }
}

/// As it always read: `status` (the emoji) before `level`.
impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Report", 6)?;
        out.serialize_field("status", self.level.emoji())?;
        out.serialize_field("level", &self.level)?;
        out.serialize_field("instance", &self.instance)?;
        out.serialize_field("version", &self.version)?;
        out.serialize_field("checked_at", &self.checked_at)?;
        out.serialize_field("checks", &self.checks)?;
        out.end()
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
        assert_eq!(report.level, Level::Red);
        let report = Report::new(None, "1".into(), at, vec![check(Level::Green), check(Level::Yellow)]);
        assert_eq!(report.level, Level::Yellow);
        assert_eq!(Report::new(None, "1".into(), at, vec![]).level, Level::Green);
    }

    #[test]
    fn json_keeps_the_status_emoji_where_it_was() {
        let at = chrono::DateTime::from_timestamp(0, 0).unwrap();
        let report = Report::new(Some("a".into()), "1".into(), at, vec![Check::new("db", Level::Yellow, "slow", 7)]);
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"status":"🟡","level":"yellow","instance":"a","version":"1","checked_at":"1970-01-01T00:00:00Z","checks":[{"name":"db","status":"🟡","level":"yellow","detail":"slow","ms":7}]}"#
        );
        let back: Report = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
        assert_eq!(back, report);
    }
}
