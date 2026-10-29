//! Who someone wants in their matches (Settings → Matching). Two kinds:
//! hours and time zone only narrow the exact matches, so people outside
//! them still show in "a little further out" (a filter never empties the
//! page); verified and same school leave people out everywhere.

use serde::{Deserialize, Serialize};

use super::{Hours, fit::MAX_OFFSET_GAP};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchFilters {
    /// Only students with a confirmed .edu email.
    pub verified_only: bool,
    /// Only people at my school (students with a school set).
    pub same_school_only: bool,
    /// Exact matches within this many hours of me; `None` for the default.
    pub max_gap_hours: Option<i16>,
    /// Exact matches giving at least this much time.
    pub min_hours: Option<Hours>,
}

impl MatchFilters {
    /// The time zone choices offered besides the default (4), in hours.
    pub const GAPS: [i16; 4] = [0, 2, 8, 12];

    pub fn validate(&self) -> Result<(), String> {
        if self.max_gap_hours.is_some_and(|gap| !(0..=24).contains(&gap)) {
            return Err("pick a time zone range from the list".into());
        }
        Ok(())
    }

    /// The widest time zone gap for an exact match, in minutes.
    pub fn max_gap_minutes(&self) -> i16 {
        self.max_gap_hours.map_or(MAX_OFFSET_GAP, |hours| hours * 60)
    }

    /// Whether any filter is on, for "Filters on" next to the heading.
    pub fn any(&self) -> bool {
        *self != MatchFilters::default()
    }
}
