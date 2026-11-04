//! Fetching a `use_cached` screen again in the background, for screens
//! drawn straight from what they loaded rather than from signals of their
//! own (a wiki page, a study space, a deck, a LaTeX space's documents).
//!
//! Shown from the cache, it's fetched again at once; `Refresh::refetch`
//! fetches it again whenever asked (the gateway said it changed, a row
//! changed it). What comes back is shown in its place and kept, without
//! the loading screen coming back up as `restart` would.

use std::future::Future;

use dioxus::prelude::*;

use crate::cache::{Cache, Cached, Key, Value, use_cache};

/// What to show: the fresh copy once there is one, else what was loaded.
pub(super) struct Refreshed<T: 'static, E> {
    pub result: Option<Result<T, E>>,
    pub refresh: Refresh<T>,
}

/// Fetches the screen again, or loads it again from scratch. `Copy`, for
/// handlers.
pub(super) struct Refresh<T: 'static> {
    asked: Signal<u64>,
    fresh: Signal<Option<(Key, T)>>,
    cache: Cache,
    key: CopyValue<Key>,
}

impl<T> Clone for Refresh<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Refresh<T> {}

impl<T> Refresh<T> {
    /// Fetches it again in the background, keeping what's shown up.
    pub fn refetch(self) {
        let mut asked = self.asked;
        *asked.write() += 1;
    }

    /// Loads it again from scratch, loading screen and all, as
    /// `Resource::restart` would: after a change that makes it another
    /// thing (restored from the trash, progress reset).
    pub fn restart(self) {
        let mut fresh = self.fresh;
        fresh.set(None);
        self.cache.reload(&self.key.peek());
    }
}

/// See the module. `deps` are `use_cached`'s, and `fetch` its fetch;
/// `gone` says which errors mean it's no longer there, to forget it (the
/// loader then loads it again and says so). Other errors leave what's shown
/// up: the server may only be out of reach.
pub(super) fn use_refreshed<D, T, E, F, Fut>(
    loaded: &Cached<T, E>,
    deps: D,
    gone: fn(&E) -> bool,
    fetch: F,
) -> Refreshed<T, E>
where
    D: PartialEq + Clone + 'static,
    T: Value + PartialEq,
    E: Clone + 'static,
    F: Fn(D) -> Fut + 'static,
    Fut: Future<Output = Result<T, E>> + 'static,
{
    let cache = use_cache();
    let asked = use_signal(|| 0u64);
    let mut fresh = use_signal(|| None::<(Key, T)>);
    let mut key = use_hook(|| CopyValue::new(loaded.key.clone()));
    if *key.peek() != loaded.key {
        key.set(loaded.key.clone());
    }
    let stale = loaded.stale;
    use_effect(use_reactive((&deps, &loaded.key, &stale), move |(deps, key, stale)| {
        // Read first, so asking again runs this again.
        let asked = asked();
        if !stale && asked == 0 {
            return;
        }
        let fetching = fetch(deps);
        spawn(async move {
            match fetching.await {
                Ok(value) => {
                    cache.put(key.clone(), value.clone());
                    if fresh.peek().as_ref().is_none_or(|(at, shown)| *at != key || *shown != value) {
                        fresh.set(Some((key, value)));
                    }
                }
                Err(err) if gone(&err) => cache.forget(&key),
                Err(_) => {}
            }
        });
    }));

    let refresh = Refresh { asked, fresh, cache, key };
    let shown = fresh.read().as_ref().filter(|(at, _)| *at == loaded.key).map(|(_, value)| value.clone());
    let result = match shown {
        Some(value) => Some(Ok(value)),
        None => loaded.result.clone(),
    };
    Refreshed { result, refresh }
}
