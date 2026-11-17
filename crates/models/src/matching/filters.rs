//! Who someone wants to see in Find people (Settings → Find people). Each
//! one leaves people out of the list.

use serde::{Deserialize, Serialize};

use crate::text::Invalid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchFilters {
    /// Only students with a confirmed .edu email.
    pub verified_only: bool,
    /// Only people at my school (students with a school set).
    pub same_school_only: bool,
    /// Only people within this many hours of me; `None` for any. People
    /// whose time zone isn't known yet aren't left out.
    pub max_gap_hours: Option<i16>,
}

impl MatchFilters {
    /// The time zone choices offered besides any, in hours.
    pub const GAPS: [i16; 4] = [0, 2, 4, 8];

    pub fn validate(&self) -> Result<(), Invalid> {
        if self.max_gap_hours.is_some_and(|gap| !(0..=24).contains(&gap)) {
            return Err("pick a time zone range from the list".into());
        }
        Ok(())
    }

    /// Whether any filter is on, for "Your filters are on".
    pub fn any(&self) -> bool {
        *self != MatchFilters::default()
    }
}
