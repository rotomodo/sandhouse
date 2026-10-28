//! A cap on how often something can happen per hour, per key, kept in
//! memory: a restart forgets it, which is fine for slowing down spam. For
//! limits that must hold, count rows in the database instead (like
//! `db::reports::filed_last_hour`).

use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::Mutex,
    time::{Duration, Instant},
};

const HOUR: Duration = Duration::from_secs(60 * 60);

pub struct HourlyLimit<K> {
    seen: Mutex<HashMap<K, VecDeque<Instant>>>,
}

impl<K: Eq + Hash> HourlyLimit<K> {
    pub fn new() -> Self {
        Self { seen: Mutex::new(HashMap::new()) }
    }

    /// Counts one more for `key` and says yes, unless `key` already had
    /// `max` in the last hour.
    pub fn allow(&self, key: K, max: usize) -> bool {
        self.allow_at(key, max, Instant::now())
    }

    fn allow_at(&self, key: K, max: usize, now: Instant) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Forget the hour-old, so the map only holds recent keys.
        seen.retain(|_, times| {
            while times.front().is_some_and(|&at| now.duration_since(at) >= HOUR) {
                times.pop_front();
            }
            !times.is_empty()
        });
        let times = seen.entry(key).or_default();
        if times.len() >= max {
            return false;
        }
        times.push_back(now);
        true
    }
}

impl<K: Eq + Hash> Default for HourlyLimit<K> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_key_for_an_hour() {
        let limit = HourlyLimit::new();
        let start = Instant::now();
        assert!(limit.allow_at("a", 2, start));
        assert!(limit.allow_at("a", 2, start + Duration::from_secs(60)));
        assert!(!limit.allow_at("a", 2, start + Duration::from_secs(120)));
        // Someone else has their own allowance.
        assert!(limit.allow_at("b", 2, start + Duration::from_secs(120)));
        // An hour after the first, there's room for one more.
        assert!(limit.allow_at("a", 2, start + HOUR));
        assert!(!limit.allow_at("a", 2, start + HOUR + Duration::from_secs(1)));
    }
}
