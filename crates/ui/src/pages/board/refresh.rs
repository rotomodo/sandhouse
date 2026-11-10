//! Fetching a `use_cached` screen again in the background, for screens
//! drawn straight from what they loaded rather than from signals of their
//! own (a wiki page as read).
//!
//! Shown from the cache, it's fetched again at once. What comes back is
//! shown in its place and kept, without the loading screen coming back up.

use std::future::Future;

use dioxus::prelude::*;

use crate::cache::{Cached, Key, Value, use_cache};

/// What to show: the fresh copy once there is one, else what was loaded.
pub(super) struct Refreshed<T: 'static, E> {
    pub result: Option<Result<T, E>>,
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
    let mut fresh = use_signal(|| None::<(Key, T)>);
    let stale = loaded.stale;
    use_effect(use_reactive((&deps, &loaded.key, &stale), move |(deps, key, stale)| {
        if !stale {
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

    let shown = fresh.read().as_ref().filter(|(at, _)| *at == loaded.key).map(|(_, value)| value.clone());
    let result = match shown {
        Some(value) => Some(Ok(value)),
        None => loaded.result.clone(),
    };
    Refreshed { result }
}
