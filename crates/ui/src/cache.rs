//! What's been loaded, kept while you move around the app, so a board or a
//! space you've opened before shows at once when you come back to it, and
//! its fresh copy follows.
//!
//! The shell holds the cache, so it lasts as long as the session: signing in
//! or out rebuilds the shell (a page load on the website, `SessionEpoch` in
//! the apps), and the cache goes with it.
//!
//! A screen loads through `use_cached` instead of `use_server_future`. With
//! nothing kept, that's the same as before, server rendering included. With
//! something kept, it's shown straight away and marked `stale`, and the
//! screen fetches it again at once (its gateway loop runs without waiting
//! first). What the screen then shows, fetched or changed here, goes back
//! in with `Cache::put` or `Cache::update`, so coming back shows the latest.
//!
//! In the apps it's also kept on disk (`disk`), so the app opens on what it
//! showed last time, before the server has answered. The website keeps it
//! in memory only.

use std::{any::Any, collections::HashMap, future::Future, rc::Rc};

use dioxus::prelude::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::components::{LoadError, Loading};

/// How many things are kept in memory; the least recently used go first.
const MAX_ENTRIES: usize = 100;
/// How long after a change it's written to disk, in milliseconds, so a
/// burst of changes is one write.
#[cfg(feature = "native")]
const FLUSH_MS: u32 = 1_000;

/// What's kept: one per screen that loads as a whole.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Key {
    /// Your boards, who you are and your badge counts (`Shell`).
    Shell,
    /// Your direct chats, the list beside them (`Conversations`, in
    /// `pages::messages`).
    Conversations,
    /// A board and its side panel (`BoardLoader`).
    Board(Uuid),
    /// A todo board's items, the layout last picked and its cycles
    /// (`WorkItems`), by space.
    WorkItems(Uuid),
    /// One work item (`WorkItemPage`), by board and number.
    WorkItem(Uuid, i32),
    /// A text channel's latest messages (`TextChannel`), by channel.
    Channel(Uuid),
    /// A wiki page as read (`WikiReader`), by page.
    WikiPage(Uuid),
    /// An app space's app (`AppSpace`), by space.
    App(Uuid),
    /// A Discover view's first page (posts, people or boards: `pages::feed`),
    /// by its query string.
    Discover(String),
    /// A post, its comments and its board (`PostPage`).
    Post(Uuid),
    /// Someone's profile and posts (`Profile`), by handle.
    Profile(String),
}

/// What can be kept: what comes from the server, which can also go to
/// disk.
pub(crate) trait Value: Clone + Serialize + DeserializeOwned + 'static {}
impl<T: Clone + Serialize + DeserializeOwned + 'static> Value for T {}

/// The session's cache. `Copy`; without a shell (pages outside it, server
/// rendering of those) it keeps nothing.
#[derive(Clone, Copy)]
pub(crate) struct Cache {
    store: Option<CopyValue<Store>>,
    /// Bumped by `forget`, so loaders showing what was forgotten load again.
    forgotten: Option<Signal<u64>>,
}

#[derive(Default)]
struct Store {
    entries: HashMap<Key, Entry>,
    /// Counts uses, to find the least recently used.
    clock: u64,
    /// Changed since last written to disk.
    #[cfg(feature = "native")]
    dirty: std::collections::HashSet<Key>,
    /// A write to disk is waiting to go.
    #[cfg(feature = "native")]
    flushing: bool,
    /// The disk's `disk::generation` when this cache started: once it's
    /// been wiped (signed out), this one writes nothing more.
    #[cfg(feature = "native")]
    generation: u64,
}

struct Entry {
    value: Rc<dyn Any>,
    used: u64,
    /// Turns `value` into what's written to disk.
    #[cfg(feature = "native")]
    to_json: fn(&dyn Any) -> Option<String>,
}

#[cfg(feature = "native")]
fn to_json<T: Value>(value: &dyn Any) -> Option<String> {
    serde_json::to_string(value.downcast_ref::<T>()?).ok()
}

impl Cache {
    /// What's kept under `key`, if it's a `T`: in memory, or else on disk.
    pub fn get<T: Value>(self, key: &Key) -> Option<T> {
        let mut store = self.store?;
        {
            let mut store = store.write();
            store.clock += 1;
            let clock = store.clock;
            if let Some(entry) = store.entries.get_mut(key) {
                entry.used = clock;
                return entry.value.downcast_ref::<T>().cloned();
            }
        }
        #[cfg(feature = "native")]
        if let Some(value) = disk::load(key).and_then(|json| serde_json::from_str::<T>(&json).ok()) {
            self.insert(key.clone(), value.clone());
            return Some(value);
        }
        None
    }

    /// Keeps `value` under `key`, in place of what was there.
    pub fn put<T: Value>(self, key: Key, value: T) {
        #[cfg(feature = "native")]
        self.save_soon(key.clone());
        self.insert(key, value);
    }

    /// `put`, without writing it to disk.
    fn insert<T: Value>(self, key: Key, value: T) {
        let Some(mut store) = self.store else { return };
        let Ok(mut store) = store.try_write() else { return };
        store.clock += 1;
        let used = store.clock;
        store.entries.insert(
            key,
            Entry {
                value: Rc::new(value),
                used,
                #[cfg(feature = "native")]
                to_json: to_json::<T>,
            },
        );
        while store.entries.len() > MAX_ENTRIES {
            let Some(oldest) = store.entries.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone())
            else {
                break;
            };
            store.entries.remove(&oldest);
        }
    }

    /// Writes what's under `key` to disk in a moment, with whatever else
    /// changes meanwhile.
    #[cfg(feature = "native")]
    fn save_soon(self, key: Key) {
        let Some(mut store) = self.store else { return };
        let Ok(mut store) = store.try_write() else { return };
        store.dirty.insert(key);
        if std::mem::replace(&mut store.flushing, true) {
            return;
        }
        // Not the caller's: it may be gone by then.
        dioxus::core::spawn_forever(async move {
            crate::sleep(FLUSH_MS).await;
            self.flush();
        });
    }

    /// Writes what's changed to disk.
    #[cfg(feature = "native")]
    fn flush(self) {
        let Some(mut store) = self.store else { return };
        // Gone with the session it was for.
        let Ok(mut store) = store.try_write() else { return };
        store.flushing = false;
        let dirty = std::mem::take(&mut store.dirty);
        if store.generation != disk::generation() {
            return;
        }
        // One dropped from memory since keeps what's on disk: the last
        // that was kept.
        for key in dirty {
            if let Some(json) = store.entries.get(&key).and_then(|entry| (entry.to_json)(&*entry.value)) {
                disk::save(&key, &json);
            }
        }
    }

    /// Changes what's kept under `key` with `f`, if it's a `T`; nothing if
    /// nothing's kept.
    pub fn update<T: Value>(self, key: &Key, f: impl FnOnce(&mut T)) {
        let Some(mut value) = self.peek::<T>(key) else { return };
        f(&mut value);
        self.put(key.clone(), value);
    }

    /// Drops what's kept under `key`: it's gone, or it isn't what it was
    /// (a board you were removed from). A loader showing it loads again.
    pub fn forget(self, key: &Key) {
        let Some(mut store) = self.store else { return };
        #[cfg(feature = "native")]
        disk::remove(key);
        if store.write().entries.remove(key).is_some() {
            self.bump();
        }
    }

    /// `forget`, and the loaders on screen load again even when nothing was
    /// kept: what you see of it has changed (you've joined a board, whose
    /// outsider's view isn't kept).
    pub fn reload(self, key: &Key) {
        let kept = self.has(key);
        self.forget(key);
        if !kept {
            self.bump();
        }
    }

    fn bump(self) {
        if let Some(mut forgotten) = self.forgotten {
            *forgotten.write() += 1;
        }
    }

    /// `get` without counting it as a use.
    fn peek<T: Value>(self, key: &Key) -> Option<T> {
        let store = self.store?;
        let store = store.read();
        store.entries.get(key)?.value.downcast_ref::<T>().cloned()
    }

    /// Whether something's kept under `key`, in memory.
    pub fn has(self, key: &Key) -> bool {
        self.store.is_some_and(|store| store.read().entries.contains_key(key))
    }

    /// How many times something's been forgotten, read so the caller hears
    /// it.
    fn forgotten(self) -> u64 {
        self.forgotten.map_or(0, |forgotten| forgotten())
    }
}

/// Provided by the shell, which outlives every screen.
pub(crate) fn provide_cache() {
    use_context_provider(|| Cache {
        store: Some(CopyValue::new(Store {
            #[cfg(feature = "native")]
            generation: disk::generation(),
            ..Store::default()
        })),
        forgotten: Some(Signal::new(0)),
    });
}

/// Whether anything was kept on this device last time: the app can open on
/// it before the server answers (`native::Gate`).
#[cfg(feature = "native")]
pub(crate) fn saved() -> bool {
    disk::any()
}

/// Forgets everything kept on this device: signed out, or in as someone
/// else. What's in memory goes with the shell (`SessionEpoch`).
#[cfg(feature = "native")]
pub(crate) fn wipe() {
    disk::wipe();
    crate::device_docs::wipe();
}

/// The session's cache, or one that keeps nothing outside the shell.
pub(crate) fn use_cache() -> Cache {
    use_hook(|| try_consume_context::<Cache>().unwrap_or(Cache { store: None, forgotten: None }))
}

/// What `use_cached` loaded.
pub(crate) struct Cached<T, E> {
    /// `None` while loading, with nothing kept to show.
    pub result: Option<Result<T, E>>,
    /// Shown from the cache: fetch it again at once.
    pub stale: bool,
    /// Where it's kept.
    pub key: Key,
}

impl PartialEq for Cache {
    fn eq(&self, other: &Self) -> bool {
        self.store == other.store && self.forgotten == other.forgotten
    }
}

/// `use_server_future` for a loader that loads again while it's on screen
/// (its `use_reactive!` values change, or it's restarted): it waits
/// (suspends) only on its first render. After that, while a new load is
/// out, it gives `None`, and the loader shows its own loading arm in place.
///
/// Waiting again is what this avoids. A boundary whose content waits again
/// takes that content off the page and puts it back once it's loaded, and
/// Dioxus 0.7 loses track of its nodes on the way if any of them render
/// meanwhile (`Loading`'s insect picking its bug, a part that loads its
/// own data): what it later removes stays on the page. Switching boards
/// left a second top bar that way (`BoardLoader`, through `use_cached`,
/// which does the same).
#[track_caller]
pub(crate) fn use_reloaded<T, F, M>(future: impl FnMut() -> F + 'static) -> Result<Option<Resource<T>>, RenderError>
where
    F: Future<Output = T> + 'static,
    T: dioxus::fullstack::Transportable<M>,
    M: 'static,
{
    let mut shown = use_hook(|| CopyValue::new(false));
    match use_server_future(future) {
        Ok(resource) => {
            shown.set(true);
            Ok(Some(resource))
        }
        // Still waiting for the first: the boundary's fallback is up.
        Err(err) if !*shown.peek() => Err(err),
        Err(_) => Ok(None),
    }
}

/// What a loader's resource (from `use_server_future`, `use_reloaded` or
/// `use_resource`) loaded, or what to show in its place: `Loading` while
/// it's out (or `use_reloaded` gave `None`), `LoadError` ("Couldn't
/// {what}: …") if it failed. One `match` instead of the three arms:
///
/// ```ignore
/// let posts = match loaded(use_reloaded(..)?, "load posts") {
///     Ok(posts) => posts,
///     Err(shown) => return shown,
/// };
/// ```
pub(crate) fn loaded<T, E>(resource: impl Into<Option<Resource<Result<T, E>>>>, what: &str) -> Result<T, Element>
where
    T: Clone + 'static,
    E: std::fmt::Display + 'static,
{
    let Some(resource) = resource.into() else {
        return Err(rsx! { Loading {} });
    };
    match &*resource.read() {
        None => Err(rsx! { Loading {} }),
        Some(Err(err)) => Err(rsx! { LoadError { what, err: err.to_string() } }),
        Some(Ok(value)) => Ok(value.clone()),
    }
}

/// `use_server_future` for a screen that loads as a whole, kept in the
/// cache under `key(&deps)` (when `keep` says it's worth keeping) and
/// shown from there when it's been loaded before. Loads again when `deps`
/// change, like `use_reactive!`.
///
/// What's kept is shown during render, without waiting a moment for the
/// future: that way switching to another board or space you've seen never
/// flashes the loading screen.
///
/// Only the first render waits (suspends) when nothing's kept, as with
/// `use_reloaded`: after that, new `deps` with nothing kept give
/// `result: None`, and the component shows its own loading arm until the
/// fetch is in.
#[track_caller]
pub(crate) fn use_cached<D, T, E, F, Fut>(
    deps: D,
    key: fn(&D) -> Key,
    keep: fn(&T) -> bool,
    fetch: F,
) -> Result<Cached<T, E>, RenderError>
where
    D: PartialEq + Clone + 'static,
    T: Value,
    E: Clone + Serialize + DeserializeOwned + 'static,
    F: Fn(D) -> Fut + 'static,
    Fut: Future<Output = Result<T, E>> + 'static,
{
    let cache = use_cache();
    let forgotten = cache.forgotten();
    let mut shown = use_hook(|| CopyValue::new(false));
    let fetch = Rc::new(fetch);
    // Gives back what it was for (the key, and how many forgets in), so a
    // value for the last `deps` isn't shown for new ones, and whether it
    // came from the cache.
    let loaded = use_server_future(use_reactive((&deps, &forgotten), move |(deps, forgotten)| {
        let fetch = fetch.clone();
        async move {
            let key = key(&deps);
            if let Some(value) = cache.get::<T>(&key) {
                return (key, forgotten, Ok(value), true);
            }
            let result = fetch(deps).await;
            if let Ok(value) = &result
                && keep(value)
            {
                cache.put(key.clone(), value.clone());
            }
            (key, forgotten, result, false)
        }
    }));

    let want = key(&deps);
    let ready = match &loaded {
        Ok(resource) => resource.read().clone().filter(|(key, at, ..)| *key == want && *at == forgotten),
        Err(_) => None,
    };
    if let Some((key, _, result, stale)) = ready {
        // Rendered on the server and taken in here, the future never ran
        // on this side: keep it now.
        if !stale
            && let Ok(value) = &result
            && keep(value)
            && !cache.has(&key)
        {
            cache.put(key, value.clone());
        }
        shown.set(true);
        return Ok(Cached { result: Some(result), stale, key: want });
    }
    if let Some(value) = cache.get::<T>(&want) {
        shown.set(true);
        return Ok(Cached { result: Some(Ok(value)), stale: true, key: want });
    }
    // Nothing to show: the first time, wait for the future, as
    // `use_server_future` would; after that, the component's loading arm.
    if !*shown.peek() {
        loaded?;
    }
    shown.set(true);
    Ok(Cached { result: None, stale: false, key: want })
}

/// What a `use_cached` screen shows: the fresh copy once there is one,
/// else what was loaded (`use_refreshed`).
pub(crate) struct Refreshed<T: 'static, E> {
    pub result: Option<Result<T, E>>,
    /// What's shown came from the server for this visit: not shown from
    /// the cache, or fetched again since (even if it came back the same).
    pub fresh: bool,
}

/// Fetching a `use_cached` screen again in the background, for screens
/// drawn straight from what they loaded rather than from signals of their
/// own (a wiki page as read, Discover). Shown from the cache, it's fetched
/// again at once; what comes back is shown in its place and kept, without
/// the loading screen coming back up.
///
/// `deps` are `use_cached`'s, and `fetch` its fetch; `gone` says which
/// errors mean it's no longer there, to forget it (the loader then loads it
/// again and says so). Other errors leave what's shown up: the server may
/// only be out of reach.
pub(crate) fn use_refreshed<D, T, E, F, Fut>(
    loaded: &Cached<T, E>,
    deps: D,
    gone: fn(&E) -> bool,
    fetch: F,
) -> Refreshed<T, E>
where
    D: PartialEq + Clone + 'static,
    T: Value,
    E: Clone + 'static,
    F: Fn(D) -> Fut + 'static,
    Fut: Future<Output = Result<T, E>> + 'static,
{
    let cache = use_cache();
    // The last fetched, and for which key. One that came back the same as
    // what's shown draws nothing new: the components below get equal
    // props.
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
                    fresh.set(Some((key, value)));
                }
                Err(err) if gone(&err) => cache.forget(&key),
                Err(_) => {}
            }
        });
    }));

    let refreshed = fresh.read().as_ref().filter(|(at, _)| *at == loaded.key).map(|(_, value)| value.clone());
    let fresh = !stale || refreshed.is_some();
    let result = match refreshed {
        Some(value) => Some(Ok(value)),
        None => loaded.result.clone(),
    };
    Refreshed { result, fresh }
}

/// The cache on disk, in the apps: a file per key in the system's cache
/// folder (`Library/Caches` on Apple platforms: not backed up, and the
/// system may clear it, which only costs a fetch), one folder per server.
/// Written by another version of the app, it's wiped rather than read:
/// wire types change between versions.
#[cfg(feature = "native")]
mod disk {
    use std::{
        collections::HashSet,
        fs,
        path::{Path, PathBuf},
        sync::{
            Mutex,
            atomic::{AtomicU64, Ordering},
        },
        time::SystemTime,
    };

    use super::Key;

    /// How much is kept on disk; at launch, the oldest files go first.
    const MAX_BYTES: u64 = 30 << 20;
    /// This app's version, which wrote what's there.
    const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// The files in the folder, by name, read once: so a key that was never
    /// kept doesn't ask the disk.
    static INDEX: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    /// Bumped by `wipe`.
    static GENERATION: AtomicU64 = AtomicU64::new(0);

    pub fn generation() -> u64 {
        GENERATION.load(Ordering::SeqCst)
    }

    pub fn any() -> bool {
        with_index(|index, _| !index.is_empty()).unwrap_or(false)
    }

    pub fn load(key: &Key) -> Option<String> {
        with_index(|index, dir| {
            let name = file_name(key);
            index.contains(&name).then(|| fs::read_to_string(dir.join(name)).ok()).flatten()
        })
        .flatten()
    }

    pub fn save(key: &Key, json: &str) {
        with_index(|index, dir| {
            let name = file_name(key);
            if fs::write(dir.join(&name), json).is_ok() {
                index.insert(name);
            }
        });
    }

    pub fn remove(key: &Key) {
        with_index(|index, dir| {
            let name = file_name(key);
            if index.remove(&name) {
                let _ = fs::remove_file(dir.join(name));
            }
        });
    }

    pub fn wipe() {
        GENERATION.fetch_add(1, Ordering::SeqCst);
        let Ok(mut index) = INDEX.lock() else { return };
        if let Some(dir) = dir() {
            let _ = fs::remove_dir_all(dir);
        }
        // Made again, empty, on next use.
        *index = None;
    }

    fn dir() -> Option<PathBuf> {
        Some(dirs::cache_dir()?.join("sandhouse").join("cache").join(plain(crate::native::server_url())))
    }

    /// Letters, digits and `-`; the rest `_`.
    fn plain(text: &str) -> String {
        text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
    }

    fn file_name(key: &Key) -> String {
        format!("{}.json", plain(&format!("{key:?}")))
    }

    fn with_index<R>(f: impl FnOnce(&mut HashSet<String>, &Path) -> R) -> Option<R> {
        let dir = dir()?;
        let mut index = INDEX.lock().ok()?;
        let index = index.get_or_insert_with(|| open(&dir));
        Some(f(index, &dir))
    }

    /// The folder's files, after wiping it if another version wrote it and
    /// dropping the oldest past `MAX_BYTES`.
    fn open(dir: &Path) -> HashSet<String> {
        let version = dir.join("version");
        if fs::read_to_string(&version).ok().as_deref() != Some(VERSION) {
            let _ = fs::remove_dir_all(dir);
            if fs::create_dir_all(dir).and_then(|()| fs::write(&version, VERSION)).is_err() {
                return HashSet::new();
            }
        }
        let Ok(entries) = fs::read_dir(dir) else { return HashSet::new() };
        let mut files: Vec<(String, u64, SystemTime)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let meta = entry.metadata().ok()?;
                name.ends_with(".json").then(|| (name, meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
            })
            .collect();
        files.sort_by_key(|(_, _, modified)| std::cmp::Reverse(*modified));
        let mut total = 0;
        let mut index = HashSet::new();
        for (name, len, _) in files {
            total += len;
            if total > MAX_BYTES {
                let _ = fs::remove_file(dir.join(&name));
            } else {
                index.insert(name);
            }
        }
        index
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use uuid::Uuid;

        #[test]
        fn file_names_are_plain() {
            let name = file_name(&Key::WorkItem(Uuid::nil(), 12));
            assert_eq!(name, "WorkItem_00000000-0000-0000-0000-000000000000__12_.json");
            assert_eq!(plain("http://localhost:8035"), "http___localhost_8035");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test to run inside the app, taken out once it has.
    type Test = Rc<std::cell::RefCell<Option<Box<dyn FnOnce(Cache)>>>>;

    /// Runs `test` with a shell's cache.
    fn with_cache(test: impl FnOnce(Cache) + 'static) {
        fn app() -> Element {
            provide_cache();
            let test = use_context::<Test>();
            if let Some(test) = test.borrow_mut().take() {
                test(use_cache());
            }
            rsx! {}
        }
        let test: Test = Rc::new(std::cell::RefCell::new(Some(Box::new(test))));
        let mut dom = VirtualDom::new(app).with_root_context(test.clone());
        dom.rebuild_in_place();
        assert!(test.borrow().is_none(), "the test didn't run");
    }

    fn board(n: u128) -> Key {
        Key::Board(Uuid::from_u128(n))
    }

    #[test]
    fn keeps_what_was_put() {
        with_cache(|cache| {
            cache.put(board(1), vec![1, 2]);
            assert_eq!(cache.get::<Vec<i32>>(&board(1)), Some(vec![1, 2]));
            // Another type under the same key isn't it.
            assert_eq!(cache.get::<String>(&board(1)), None);
            assert_eq!(cache.get::<Vec<i32>>(&board(2)), None);
        });
    }

    #[test]
    fn updates_only_what_is_there() {
        with_cache(|cache| {
            cache.update::<Vec<i32>>(&board(1), |v| v.push(3));
            assert_eq!(cache.get::<Vec<i32>>(&board(1)), None);
            cache.put(board(1), vec![1]);
            cache.update::<Vec<i32>>(&board(1), |v| v.push(3));
            assert_eq!(cache.get::<Vec<i32>>(&board(1)), Some(vec![1, 3]));
        });
    }

    #[test]
    fn forgets() {
        with_cache(|cache| {
            cache.put(board(1), 1);
            cache.forget(&board(1));
            assert_eq!(cache.get::<i32>(&board(1)), None);
            assert_eq!(cache.forgotten.map(|f| *f.peek()), Some(1));
            // Forgetting what isn't there changes nothing.
            cache.forget(&board(1));
            assert_eq!(cache.forgotten.map(|f| *f.peek()), Some(1));
        });
    }

    #[test]
    fn drops_the_least_recently_used() {
        with_cache(|cache| {
            for n in 0..MAX_ENTRIES as u128 {
                cache.put(board(n), n);
            }
            // Using the first makes the second the oldest.
            assert_eq!(cache.get::<u128>(&board(0)), Some(0));
            cache.put(board(1000), 1000);
            assert_eq!(cache.get::<u128>(&board(0)), Some(0));
            assert_eq!(cache.get::<u128>(&board(1)), None);
            assert_eq!(cache.get::<u128>(&board(1000)), Some(1000));
        });
    }

    #[test]
    fn keeps_nothing_outside_the_shell() {
        let cache = Cache { store: None, forgotten: None };
        cache.put(board(1), 1);
        assert_eq!(cache.get::<i32>(&board(1)), None);
    }
}
