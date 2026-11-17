//! The desktop app updating itself, as Discord does. At launch, before the
//! app shows (`use_updates`, whose progress the gate shows), it looks for a
//! newer release for a few seconds; if there is one it downloads it,
//! checks its signature, puts it in place of this copy and starts it.
//! Offline, slow or failing, the app just starts. While it's open it looks
//! again every few hours, downloads in the background, and the gate offers
//! "Restart to update", which puts in what's downloaded at once. The gate's
//! "Time to update" button (`InstallButton`) goes through the same code.
//!
//! Each release says what's in it in `latest.json`, which the release
//! workflow (.github/workflows/release-apps.yml) makes and signs the files
//! for. The app reads it from the newest release of sandhouse-releases, so
//! it only ever finds a version that's really out, even when the server
//! already says a newer one is.
//!
//! Only installs that can be replaced in place update this way
//! (`install`): the AppImage, either Windows installer, and the Mac
//! `.app`. The `.deb` and `.rpm` belong to the package manager, Nix updates
//! on its own, and a build without the release's public key
//! (`SANDHOUSE_UPDATE_KEY`, which only the release workflow sets) never
//! updates itself. They get the download page instead, as does any update
//! that fails.
//!
//! Every step is written to `update.log` in the app's data folder (`log`).
//! The copy that starts after an update checks it took (`state`); if it
//! didn't, the gate says so, and that version isn't tried again by itself,
//! so a broken update can't loop. See docs/guides/native-apps.md.

mod install;
mod log;
mod state;

use std::{
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use cargo_packager_updater::{Config, Error, Update, UpdaterBuilder, semver::Version};
use dioxus::prelude::*;

use install::Install;

/// This app's version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The release key's public half: the base64 of minisign's `.pub` file.
/// An update signed with anything else is refused.
const KEY: Option<&str> = option_env!("SANDHOUSE_UPDATE_KEY");

/// What the newest release says is in it. `SANDHOUSE_UPDATE_URL` points a
/// build elsewhere, to try an update without a real release.
const MANIFEST: &str = match option_env!("SANDHOUSE_UPDATE_URL") {
    Some(url) => url,
    None => "https://github.com/Rotomodo/sandhouse-releases/releases/latest/download/latest.json",
};

/// How long launching waits for `latest.json` before starting as it is.
const LAUNCH_CHECK: Duration = Duration::from_secs(4);
/// The same while the app is open, where nobody's waiting.
const CHECK: Duration = Duration::from_secs(30);
/// For the whole download, not just its start: the AppImage is around
/// 100 MB, and reqwest's own limit is 30 seconds.
const DOWNLOAD: Duration = Duration::from_secs(20 * 60);

/// Found once. Nothing without the key: the workflow sets an empty one
/// when its variable is missing.
static INSTALL: LazyLock<install::Detected> = LazyLock::new(|| {
    KEY.filter(|key| !key.trim().is_empty()).ok_or(None)?;
    install::detect(std::env::current_exe().map_err(|_| None)?)
});

/// Whether this copy can update itself.
pub fn available() -> bool {
    INSTALL.is_ok()
}

/// Why this copy can't update itself, when it's something people can fix
/// (a Mac app run from the disk image, say).
pub fn why_not() -> Option<&'static str> {
    INSTALL.as_ref().err().copied().flatten()
}

/// What updating has to show, for the gate.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Nothing going on, or nothing to say.
    Idle,
    /// Looking for a newer version at launch: the app waits
    /// (`LAUNCH_CHECK` at most).
    Checking,
    /// Updating at launch, in place of the app: how far the download is
    /// (`None` before its size is known), 100 while it installs.
    Updating { version: String, percent: Option<u64> },
    /// Downloading in the background, unseen.
    Downloading,
    /// Downloaded and checked, for "Restart to update".
    Ready(String),
    /// Restarting into it.
    Restarting,
    /// An update to `version` didn't take, or couldn't be put in.
    Failed { version: String, error: String },
}

impl Status {
    /// Whether the app waits for this.
    pub fn holds_app(&self) -> bool {
        matches!(self, Status::Checking | Status::Updating { .. })
    }
}

/// How far the download is.
#[derive(Default)]
struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    /// From 0 to 100, or `None` before the size is known.
    fn percent(&self) -> Option<u64> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.done.load(Ordering::Relaxed) * 100 / total).min(100))
    }
}

/// An update downloaded and checked, waiting in the updates folder.
#[derive(Clone)]
struct Downloaded {
    update: Update,
    file: PathBuf,
}

/// Downloaded in the background, for "Restart to update".
static READY: Mutex<Option<Downloaded>> = Mutex::new(None);
/// "Not now" on the launch screen: what's downloading waits for a restart.
static LATER: AtomicBool = AtomicBool::new(false);

/// Where updates are downloaded to. Emptied at launch.
fn updates_dir() -> Option<PathBuf> {
    crate::native::app_file::path("updates")
}

/// The newest release, if it's newer than this one. Blocking: the crate
/// uses reqwest's blocking client.
fn check(install: &Install, timeout: Duration) -> Result<Option<Update>, Error> {
    log::info(format!("{VERSION}: checking {MANIFEST} for {}", install.key()));
    let config =
        Config { endpoints: vec![MANIFEST.parse()?], pubkey: KEY.unwrap_or_default().trim().to_owned(), windows: None };
    let found = UpdaterBuilder::new(Version::parse(VERSION)?, config)
        .target(install.key())
        .timeout(timeout)
        .build()
        .and_then(|updater| updater.check());
    match &found {
        Ok(Some(update)) => log::info(format!("found {}", update.version)),
        Ok(None) => log::info("nothing newer"),
        Err(err) => log::warn(format!("checking: {err}")),
    }
    found
}

/// Downloads `update`, checks its signature, and keeps it in the updates
/// folder. Blocking.
fn download(mut update: Update, progress: &Progress) -> Result<Downloaded, Error> {
    update.timeout = Some(DOWNLOAD);
    log::info(format!("downloading {} from {}", update.version, update.download_url));
    let bytes = update
        .download_extended(
            |chunk, total| {
                progress.done.fetch_add(chunk as u64, Ordering::Relaxed);
                progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
            },
            || log::info("downloaded; checking its signature"),
        )
        .inspect_err(|err| log::error(format!("downloading {}: {err}", update.version)))?;
    let name = update.download_url.path_segments().and_then(|mut segments| segments.next_back()).unwrap_or("update");
    let dir = updates_dir().ok_or_else(|| std::io::Error::other("no data folder"))?;
    let file = dir.join(format!("{}-{name}", update.version));
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&file, &bytes))
        .inspect_err(|err| log::error(format!("saving {}: {err}", file.display())))?;
    log::info(format!("signature good; {} bytes saved to {}", bytes.len(), file.display()));
    Ok(Downloaded { update, file })
}

/// Puts a downloaded update in place of this copy, notes it for the next
/// launch (`state`), starts the new one and quits. Comes back only if it
/// couldn't, and then that version isn't tried again by itself.
fn apply(install: &Install, downloaded: &Downloaded) -> Error {
    let version = &downloaded.update.version;
    let mut saved = state::load();
    saved.pending = Some(state::Pending { from: VERSION.to_owned(), to: version.clone() });
    state::save(&saved);
    log::info(format!("{}{version} ({})", log::HANDOVER, install.key()));
    let err = match install.replace(&downloaded.update, &downloaded.file) {
        Ok(()) => {
            log::info("quitting for the new version");
            std::process::exit(0)
        }
        Err(err) => err,
    };
    log::error(format!("installing {version}: {err}"));
    saved.pending = None;
    saved.failed = Some(state::Failed { version: version.clone(), error: err.to_string() });
    state::save(&saved);
    err
}

/// Runs `work` off the UI's thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

/// Updating at launch, then in the background every few hours. Once, in
/// the gate, which holds the app back while it `holds_app`.
pub fn use_updates() -> Signal<Status> {
    let mut status = use_signal(|| if available() { Status::Checking } else { Status::Idle });
    use_future(move || async move {
        let Ok(install) = INSTALL.as_ref() else { return };
        let last = blocking(|| {
            let (saved, last) = state::load().on_start(VERSION, &log::read());
            state::save(&saved);
            match &last {
                state::Last::Updated { from, to } => log::info(format!("updated from {from} to {to}")),
                state::Last::Failed(failed) => {
                    log::warn(format!("still {VERSION}: updating to {} didn't take", failed.version));
                }
                state::Last::Nothing => {}
            }
            // What's left from before.
            if let Some(dir) = updates_dir() {
                let _ = std::fs::remove_dir_all(dir);
            }
            (saved, last)
        })
        .await;
        // Never left holding the app.
        let Some((saved, last)) = last else {
            status.set(Status::Idle);
            return;
        };
        let after = match last {
            state::Last::Failed(failed) => Status::Failed { version: failed.version, error: failed.error },
            _ => Status::Idle,
        };

        let found =
            tokio::time::timeout(LAUNCH_CHECK + Duration::from_secs(1), blocking(|| check(install, LAUNCH_CHECK)))
                .await;
        match found {
            Ok(Some(Ok(Some(update)))) if saved.may_try(&update.version) => {
                update_at_launch(install, update, status, after).await;
            }
            Ok(Some(Ok(Some(update)))) => {
                log::info(format!("not updating to {} by itself: it didn't take before", update.version));
                status.set(after);
            }
            Ok(_) => status.set(after),
            Err(_) => {
                log::warn("checking: took too long; starting as it is");
                status.set(after);
            }
        }

        loop {
            tokio::time::sleep(super::gate::RECHECK).await;
            fetch_in_background(status);
        }
    });
    status
}

/// Downloads `update` with the launch screen up, and puts it in (which
/// quits). After "Not now", keeps it for a restart instead. If the
/// download fails, the app starts as it is, showing `after`.
async fn update_at_launch(install: &'static Install, update: Update, mut status: Signal<Status>, after: Status) {
    let version = update.version.clone();
    let progress = Arc::new(Progress::default());
    status.set(Status::Updating { version: version.clone(), percent: None });

    let watched = progress.clone();
    spawn(async move {
        loop {
            // Stops once it's anything else: done, failed, or "Not now".
            let Status::Updating { version, percent } = status.peek().clone() else { break };
            if percent != Some(100) && percent != watched.percent() {
                status.set(Status::Updating { version, percent: watched.percent() });
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });

    let downloaded = blocking(move || download(update, &progress)).await.and_then(Result::ok);
    let Some(downloaded) = downloaded else {
        // Logged; carries on as it is, and tries again next launch.
        status.set(after);
        return;
    };
    if LATER.load(Ordering::Relaxed) {
        *READY.lock().unwrap() = Some(downloaded);
        status.set(Status::Ready(version));
        return;
    }
    status.set(Status::Updating { version: version.clone(), percent: Some(100) });
    if let Some(err) = blocking(move || apply(install, &downloaded)).await {
        status.set(Status::Failed { version, error: err.to_string() });
    }
}

/// "Not now" on the launch screen: open the app, and keep downloading.
fn later(mut status: Signal<Status>) {
    LATER.store(true, Ordering::Relaxed);
    log::info("not now: opening as it is, downloading meanwhile");
    status.set(Status::Downloading);
}

/// Looks for a newer version and downloads it, unseen, for "Restart to
/// update". Every few hours, and when the server says there's a newer one.
/// Not while something else is going on.
pub fn fetch_in_background(mut status: Signal<Status>) {
    let Ok(install) = INSTALL.as_ref() else { return };
    let before = status.peek().clone();
    if !matches!(before, Status::Idle | Status::Failed { .. }) {
        return;
    }
    status.set(Status::Downloading);
    spawn(async move {
        let fetched = blocking(move || {
            let Some(update) = check(install, CHECK)? else { return Ok(None) };
            if !state::load().may_try(&update.version) {
                log::info(format!("not downloading {}: it didn't take before", update.version));
                return Ok(None);
            }
            download(update, &Progress::default()).map(Some)
        })
        .await;
        match fetched {
            Some(Ok(Some(downloaded))) => {
                let version = downloaded.update.version.clone();
                *READY.lock().unwrap() = Some(downloaded);
                status.set(Status::Ready(version));
            }
            _ => status.set(before),
        }
    });
}

/// "Restart to update": puts in what's downloaded, now.
pub fn restart(mut status: Signal<Status>) {
    let (Ok(install), Some(downloaded)) = (INSTALL.as_ref(), READY.lock().unwrap().clone()) else { return };
    let version = downloaded.update.version.clone();
    status.set(Status::Restarting);
    spawn(async move {
        if let Some(err) = blocking(move || apply(install, &downloaded)).await {
            *READY.lock().unwrap() = None;
            status.set(Status::Failed { version, error: err.to_string() });
        }
    });
}

/// Updates now: what's downloaded already, or else the newest release.
/// `Ok(())` back means there was nothing newer. Blocking.
fn update_now(install: &Install, progress: &Progress) -> Result<(), Error> {
    let downloaded = match READY.lock().unwrap().clone() {
        Some(downloaded) => downloaded,
        None => {
            let Some(update) = check(install, CHECK)? else { return Ok(()) };
            download(update, progress)?
        }
    };
    Err(apply(install, &downloaded))
}

/// The launch screen, in place of the app while `status.holds_app()`.
#[component]
pub fn LaunchScreen(status: Signal<Status>) -> Element {
    match status() {
        // Faded in after a moment, so a quick check doesn't flash it.
        Status::Checking => rsx! {
            super::gate::GateScreen { title: "Checking for updates…", quiet: true }
        },
        Status::Updating { version, percent } => {
            let installing = percent == Some(100);
            let line = match percent {
                Some(100) => format!("Installing {version}…"),
                Some(percent) => format!("Downloading {version}… {percent}%"),
                None => format!("Downloading {version}…"),
            };
            rsx! {
                super::gate::GateScreen { title: "Updating SandHouse…", walking: true,
                    progress {
                        class: "native-gate-progress",
                        max: 100,
                        value: percent.map(|percent| percent.to_string()),
                        "aria-label": "Downloading {version}",
                    }
                    p { {line} }
                    if !installing {
                        button { class: "button", onclick: move |_| later(status), "Not now" }
                    }
                }
            }
        }
        _ => rsx! {},
    }
}

/// The corner card for an update downloaded, or one that didn't take.
/// Nothing otherwise.
#[component]
pub fn Banner(status: Signal<Status>, fallback: String, onclose: EventHandler<String>) -> Element {
    match status() {
        Status::Ready(version) => rsx! {
            div { class: "native-update", role: "status",
                span { "SandHouse {version} is ready." }
                button { class: "button button-primary button-small", onclick: move |_| restart(status), "Restart to update" }
                Close { onclick: move |_| onclose.call(version.clone()) }
            }
        },
        Status::Restarting => rsx! {
            div { class: "native-update", role: "status",
                span { "Restarting…" }
            }
        },
        Status::Failed { version, error } => rsx! {
            div { class: "native-update", role: "status",
                span { title: "{error}", "Couldn't update to {version}." }
                a { class: "button button-primary button-small", href: fallback, "Download" }
                Close { onclick: move |_| onclose.call(version.clone()) }
            }
        },
        _ => rsx! {},
    }
}

#[component]
fn Close(onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        button {
            class: "native-update-close",
            "aria-label": "Not now",
            title: "Not now",
            onclick: move |event| onclick.call(event),
            "×"
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Working,
    /// Couldn't update in place, or there was nothing newer yet: the button
    /// is a link to `fallback` now.
    Failed,
}

/// A button that updates the app in place, for the gate's "Time to
/// update": what's downloaded already, or the newest release. Only for
/// when `available()`.
#[component]
pub fn InstallButton(class: &'static str, label: &'static str, fallback: String) -> Element {
    let mut state = use_signal(|| State::Ready);
    let mut percent = use_signal(|| None::<u64>);

    let start = move |_| {
        let Ok(install) = INSTALL.as_ref() else { return };
        let progress = Arc::new(Progress::default());
        state.set(State::Working);

        let watched = progress.clone();
        spawn(async move {
            while *state.peek() == State::Working {
                percent.set(watched.percent());
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });

        spawn(async move {
            // Logged either way; only comes back if it didn't quit.
            if let Some(Ok(())) = blocking(move || update_now(install, &progress)).await {
                log::warn("nothing newer to install yet");
            }
            state.set(State::Failed);
        });
    };

    match state() {
        State::Ready => rsx! {
            button { class, onclick: start, {label} }
        },
        State::Working => rsx! {
            button { class, disabled: true,
                match percent() {
                    Some(100) => "Installing…".to_owned(),
                    Some(done) => format!("Downloading… {done}%"),
                    None => "Updating…".to_owned(),
                }
            }
        },
        State::Failed => rsx! {
            a {
                class,
                href: fallback,
                title: "Couldn't update in place. Get it from the download page.",
                "Download it"
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::Progress;
    use std::sync::atomic::Ordering;

    #[test]
    fn percent_waits_for_the_size() {
        let progress = Progress::default();
        assert_eq!(progress.percent(), None);
        progress.total.store(200, Ordering::Relaxed);
        progress.done.store(50, Ordering::Relaxed);
        assert_eq!(progress.percent(), Some(25));
        progress.done.store(200, Ordering::Relaxed);
        assert_eq!(progress.percent(), Some(100));
        // A server that says less than it sends.
        progress.done.store(300, Ordering::Relaxed);
        assert_eq!(progress.percent(), Some(100));
    }
}
