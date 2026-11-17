//! Which of several overlapping requests is the newest, so an older answer
//! that lands last doesn't overwrite a newer one.

use dioxus::prelude::*;

/// Counts requests: `start` numbers each, and its answer is kept only if
/// it's still `is_latest` when it lands. `Copy`, for handlers and state
/// structs.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Latest(CopyValue<u64>);

impl Latest {
    /// The next request's number; any out before it are now stale.
    pub(crate) fn start(mut self) -> u64 {
        let mut count = self.0.write();
        *count += 1;
        *count
    }

    /// Whether `request` is the last one started.
    pub(crate) fn is_latest(self, request: u64) -> bool {
        *self.0.peek() == request
    }
}

/// A `Latest` that lasts as long as the component.
pub(crate) fn use_latest() -> Latest {
    use_hook(|| Latest(CopyValue::new(0)))
}
