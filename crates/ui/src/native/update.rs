//! The desktop app updating itself. The gate's "Update" buttons (`gate`)
//! download the new version, check it was signed with the release key, put
//! it in place of this one and start it.
//!
//! Each release says what's in it in `latest.json`, which the release
//! workflow (.github/workflows/release-apps.yml) makes and signs the files
//! for. The app reads it from the newest release of sandhouse-releases, so
//! it only ever finds a version that's really out, even when the server
//! already says a newer one is.
//!
//! Only installs that can be replaced in place update this way: the
//! AppImage, either Windows installer, and the Mac `.app`. The `.deb` and
//! `.rpm` belong to the package manager, and a build without the release's
//! public key (`SANDHOUSE_UPDATE_KEY`, which only the release workflow
//! sets) never updates itself. Both get the download page instead, as does
//! any update that fails. See docs/guides/native-apps.md.

use std::{
    path::PathBuf,
    process::Command,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use cargo_packager_updater::{
    Config, Error, Update, UpdaterBuilder, WindowsConfig, WindowsUpdateInstallMode, semver::Version,
};
use dioxus::prelude::*;

/// The release key's public half: the base64 of minisign's `.pub` file.
/// An update signed with anything else is refused.
const KEY: Option<&str> = option_env!("SANDHOUSE_UPDATE_KEY");

/// What the newest release says is in it. `SANDHOUSE_UPDATE_URL` points a
/// build elsewhere, to try an update without a real release.
const MANIFEST: &str = match option_env!("SANDHOUSE_UPDATE_URL") {
    Some(url) => url,
    None => "https://github.com/Rotomodo/sandhouse-releases/releases/latest/download/latest.json",
};

/// For the whole download, not just its start: the AppImage is around
/// 100 MB, and reqwest's own limit is 30 seconds.
const TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// How this copy of the app was installed, when it's one this module can
/// replace.
#[derive(Clone, Debug)]
enum Install {
    /// The AppImage, at `$APPIMAGE` (where it was started from, not where
    /// it's mounted).
    #[cfg(target_os = "linux")]
    AppImage(PathBuf),
    /// The NSIS installer's, in `dir`, which also has its `uninstall.exe`.
    #[cfg(windows)]
    Nsis { dir: PathBuf, exe: PathBuf },
    /// The `.msi`'s, under Program Files.
    #[cfg(windows)]
    Msi,
    /// The `.app`, wherever it was dragged to.
    #[cfg(target_os = "macos")]
    App(PathBuf),
}

/// Found once. Nothing without the key: the workflow sets an empty one
/// when its variable is missing.
static INSTALL: LazyLock<Option<Install>> = LazyLock::new(|| {
    KEY.filter(|key| !key.trim().is_empty())?;
    detect(std::env::current_exe().ok()?)
});

/// Whether this copy can update itself.
pub fn available() -> bool {
    INSTALL.is_some()
}

#[cfg(target_os = "linux")]
fn detect(_exe: PathBuf) -> Option<Install> {
    std::env::var_os("APPIMAGE").map(|path| Install::AppImage(path.into()))
}

#[cfg(windows)]
fn detect(exe: PathBuf) -> Option<Install> {
    let dir = exe.parent()?.to_path_buf();
    if dir.join("uninstall.exe").is_file() {
        return Some(Install::Nsis { dir, exe });
    }
    let program_files = std::env::var_os("ProgramFiles")?;
    exe.starts_with(program_files).then_some(Install::Msi)
}

/// Not when it's run from the disk image, or from where macOS moves a
/// downloaded app that hasn't been dragged to a folder yet (App
/// Translocation): there's nothing there to replace.
#[cfg(target_os = "macos")]
fn detect(exe: PathBuf) -> Option<Install> {
    let macos = exe.parent()?;
    let app = macos.parent()?.parent()?;
    let bundled = macos.ends_with("Contents/MacOS") && app.extension().is_some_and(|ext| ext == "app");
    let movable = !app.starts_with("/Volumes") && !app.to_string_lossy().contains("/AppTranslocation/");
    (bundled && movable).then(|| Install::App(app.to_path_buf()))
}

impl Install {
    /// Its entry in `latest.json`'s `platforms`, like
    /// `windows-x86_64-nsis`: the crate's `os-arch` keys can't tell the
    /// two Windows installers apart, so ours add the kind.
    fn key(&self) -> String {
        let kind = match self {
            #[cfg(target_os = "linux")]
            Install::AppImage(_) => "appimage",
            #[cfg(windows)]
            Install::Nsis { .. } => "nsis",
            #[cfg(windows)]
            Install::Msi => "msi",
            #[cfg(target_os = "macos")]
            Install::App(_) => "app",
        };
        format!("{}-{}-{kind}", std::env::consts::OS, std::env::consts::ARCH)
    }

    /// Puts the downloaded (and checked) update in place, starts it, and
    /// quits. Only comes back if that fails.
    fn replace(&self, update: &Update, bytes: Vec<u8>) -> Result<(), Error> {
        match self {
            #[cfg(target_os = "linux")]
            Install::AppImage(path) => {
                update.install(bytes)?;
                // Or the new copy would only bring this one forward.
                super::instance::release();
                Command::new(path).spawn()?;
            }
            #[cfg(windows)]
            Install::Nsis { dir, exe } => run_nsis(&update.version, bytes, dir, exe)?,
            // msiexec with a progress bar, then the app again; it quits
            // this one itself.
            #[cfg(windows)]
            Install::Msi => update.install(bytes)?,
            #[cfg(target_os = "macos")]
            Install::App(app) => {
                update.install(bytes)?;
                Command::new("open").arg("-n").arg(app).spawn()?;
            }
        }
        std::process::exit(0)
    }
}

/// dx's NSIS installer has no "passive" mode and doesn't start the app
/// after, so this doesn't leave it to the crate: it runs the installer
/// silently (`/S`) into the folder this copy is in (`/D`, which NSIS wants
/// last and unquoted), then starts the app. PowerShell does it after this
/// app has quit, since Windows won't replace a running `.exe`.
#[cfg(windows)]
fn run_nsis(version: &str, bytes: Vec<u8>, dir: &std::path::Path, exe: &std::path::Path) -> Result<(), Error> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let setup = std::env::temp_dir().join(format!("SandHouse-{version}-setup.exe"));
    std::fs::write(&setup, bytes)?;

    // A PowerShell string: single quotes, with any inside doubled.
    let quote = |text: String| format!("'{}'", text.replace('\'', "''"));
    let script = format!(
        "Start-Sleep -Seconds 2; \
         Start-Process -Wait -FilePath {setup} -ArgumentList '/S', {dir}; \
         Remove-Item -LiteralPath {setup}; \
         Start-Process -FilePath {exe}",
        setup = quote(setup.display().to_string()),
        dir = quote(format!("/D={}", dir.display())),
        exe = quote(exe.display().to_string()),
    );
    let powershell = std::env::var("SYSTEMROOT").map_or_else(
        |_| "powershell.exe".to_owned(),
        |root| format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    Command::new(powershell)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .spawn()?;
    Ok(())
}

/// How far the download is, for the button.
#[derive(Default)]
struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    /// From 0 to 100, or `None` before the size is known.
    fn percent(&self) -> Option<u64> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| self.done.load(Ordering::Relaxed) * 100 / total)
    }
}

/// Finds the newest release, downloads it, checks its signature and puts it
/// in place (which quits the app). `Ok(())` back means there was nothing
/// newer to install. Blocking: the crate uses reqwest's blocking client.
fn update(install: &Install, progress: &Progress) -> Result<(), Error> {
    let config = Config {
        endpoints: vec![MANIFEST.parse()?],
        pubkey: KEY.unwrap_or_default().trim().to_owned(),
        windows: Some(WindowsConfig {
            install_mode: Some(WindowsUpdateInstallMode::Passive),
            installer_args: None,
        }),
    };
    let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let updater = UpdaterBuilder::new(current, config)
        .target(install.key())
        .timeout(TIMEOUT)
        .build()?;
    let Some(update) = updater.check()? else { return Ok(()) };
    let bytes = update.download_extended(
        |chunk, total| {
            progress.done.fetch_add(chunk as u64, Ordering::Relaxed);
            progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
        },
        || {},
    )?;
    install.replace(&update, bytes)
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Working,
    /// Couldn't update in place, or there was nothing newer yet: the button
    /// is a link to `fallback` now.
    Failed,
}

/// A button that updates the app in place. Only for when `available()`.
#[component]
pub fn InstallButton(class: &'static str, label: &'static str, fallback: String) -> Element {
    let mut state = use_signal(|| State::Ready);
    let mut percent = use_signal(|| None::<u64>);

    let start = move |_| {
        let Some(install) = INSTALL.clone() else { return };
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
            match tokio::task::spawn_blocking(move || update(&install, &progress)).await {
                Ok(Ok(())) => eprintln!("sandhouse: updating: no newer release yet"),
                Ok(Err(err)) => eprintln!("sandhouse: updating: {err}"),
                Err(err) => eprintln!("sandhouse: updating: {err}"),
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
    }
}
