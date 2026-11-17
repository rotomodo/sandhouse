//! How this copy was installed, and putting a downloaded update in its
//! place: the platform-specific half of `update`.
//!
//! On Windows a running `.exe` can't be replaced, so a hidden PowerShell
//! helper does it after the app has quit: it waits for this process (by
//! its id) to exit, runs the installer, logs its exit code to
//! `update.log`, and starts the app again, new version or not. The next
//! launch tells which (`state`).

use std::path::{Path, PathBuf};

use cargo_packager_updater::{Error, Update};

use super::log;

/// How this copy of the app was installed, when it's one that can be
/// replaced in place.
#[derive(Clone, Debug)]
pub enum Install {
    /// The AppImage, at `$APPIMAGE` (where it was started from, not where
    /// it's mounted).
    #[cfg(target_os = "linux")]
    AppImage(PathBuf),
    /// The NSIS installer's (per user, under `%LOCALAPPDATA%\Programs`):
    /// `dir` also has its `uninstall.exe`.
    #[cfg(windows)]
    Nsis { dir: PathBuf, exe: PathBuf },
    /// The `.msi`'s, under Program Files (per machine).
    #[cfg(windows)]
    Msi { exe: PathBuf },
    /// The `.app`, wherever it was dragged to.
    #[cfg(target_os = "macos")]
    App(PathBuf),
}

/// What this copy is, or why it can't update itself: `Err(Some(line))`
/// for one people can do something about (said by the gate), `Err(None)`
/// for an install that's never replaced in place (the `.deb`, `.rpm`, a
/// dev build).
pub type Detected = Result<Install, Option<&'static str>>;

#[cfg(target_os = "linux")]
pub fn detect(_exe: PathBuf) -> Detected {
    std::env::var_os("APPIMAGE").map(|path| Install::AppImage(path.into())).ok_or(None)
}

#[cfg(windows)]
pub fn detect(exe: PathBuf) -> Detected {
    let dir = exe.parent().ok_or(None)?.to_path_buf();
    if dir.join("uninstall.exe").is_file() {
        return Ok(Install::Nsis { dir, exe });
    }
    let program_files = std::env::var_os("ProgramFiles").ok_or(None)?;
    if exe.starts_with(program_files) { Ok(Install::Msi { exe }) } else { Err(None) }
}

/// Not when it's run from the disk image, or from where macOS moves a
/// downloaded app that hasn't been dragged to a folder yet (App
/// Translocation): there's nothing there to replace. Nor where this user
/// can't replace it (a standard account's `/Applications`): the updater
/// would ask for an admin's password instead.
#[cfg(target_os = "macos")]
pub fn detect(exe: PathBuf) -> Detected {
    let macos = exe.parent().ok_or(None)?;
    let app = macos.parent().and_then(Path::parent).ok_or(None)?;
    let bundled = macos.ends_with("Contents/MacOS") && app.extension().is_some_and(|ext| ext == "app");
    if !bundled {
        return Err(None);
    }
    if app.starts_with("/Volumes") || app.to_string_lossy().contains("/AppTranslocation/") {
        return Err(Some("Drag SandHouse to Applications so it can update itself."));
    }
    if !replaceable(app) {
        return Err(Some("SandHouse can't update itself in this folder."));
    }
    Ok(Install::App(app.to_path_buf()))
}

/// Whether this user can move `app` out of its folder and a new one in:
/// the folder takes a new file, and the `.app` is theirs to write.
/// Tried with a file, since permissions alone don't tell (ACLs, a
/// read-only volume).
#[cfg(target_os = "macos")]
fn replaceable(app: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let Some(folder) = app.parent() else { return false };
    let probe = folder.join(format!(".sandhouse-update-{}", std::process::id()));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).and_then(|file| file.metadata());
    let _ = std::fs::remove_file(&probe);
    let (Ok(mine), Ok(theirs)) = (made, std::fs::metadata(app)) else { return false };
    mine.uid() == theirs.uid() && theirs.mode() & 0o200 != 0
}

impl Install {
    /// Its entry in `latest.json`'s `platforms`, like
    /// `windows-x86_64-nsis`: the crate's `os-arch` keys can't tell the
    /// two Windows installers apart, so ours add the kind.
    pub fn key(&self) -> String {
        let kind = match self {
            #[cfg(target_os = "linux")]
            Install::AppImage(_) => "appimage",
            #[cfg(windows)]
            Install::Nsis { .. } => "nsis",
            #[cfg(windows)]
            Install::Msi { .. } => "msi",
            #[cfg(target_os = "macos")]
            Install::App(_) => "app",
        };
        format!("{}-{}-{kind}", std::env::consts::OS, std::env::consts::ARCH)
    }

    /// Puts `file` (downloaded, its signature checked) in place of this
    /// copy, and starts the new one, or has it started once this one has
    /// quit. `Ok` means the caller should quit now.
    #[cfg_attr(windows, allow(unused_variables))]
    pub fn replace(&self, update: &Update, file: &Path) -> Result<(), Error> {
        match self {
            #[cfg(target_os = "linux")]
            Install::AppImage(path) => {
                update.install(std::fs::read(file)?)?;
                log::info(format!("replaced {}", path.display()));
                // Or the new copy would only bring this one forward.
                super::super::instance::release();
                std::process::Command::new(path).spawn()?;
                log::info("started the new version");
            }
            #[cfg(windows)]
            Install::Nsis { dir, exe } => {
                let at = Helper::here(exe)?;
                windows::run(&at.script(&nsis(file, dir)))?;
            }
            #[cfg(windows)]
            Install::Msi { exe } => {
                let at = Helper::here(exe)?;
                let msi_log = crate::native::app_file::path("update-msi.log").unwrap_or_default();
                windows::run(&at.script(&msi(file, &msi_log)))?;
            }
            #[cfg(target_os = "macos")]
            Install::App(app) => {
                update.install(std::fs::read(file)?)?;
                log::info(format!("replaced {}", app.display()));
                // A second copy while this one quits: the system would
                // only bring this one forward.
                std::process::Command::new("open").arg("-n").arg(app).spawn()?;
                log::info("started the new version");
            }
        }
        Ok(())
    }
}

/// What the helper needs to know about this copy.
#[cfg(any(windows, test))]
struct Helper<'a> {
    /// Where it logs: `update.log`.
    log: PathBuf,
    /// This process, which it waits for.
    pid: u32,
    /// What it starts after.
    exe: &'a Path,
}

#[cfg(windows)]
impl<'a> Helper<'a> {
    fn here(exe: &'a Path) -> Result<Self, Error> {
        let log = log::path().ok_or_else(|| std::io::Error::other("no data folder for update.log"))?;
        Ok(Helper { log, pid: std::process::id(), exe })
    }
}

#[cfg(any(windows, test))]
impl Helper<'_> {
    /// The whole script: one line of `;`-separated statements, without a
    /// double quote, so it passes through `-Command` as one argument
    /// untouched. `install` runs the installer.
    fn script(&self, install: &str) -> String {
        let pid = self.pid;
        [
            "$ErrorActionPreference = 'Stop'".to_owned(),
            format!("$log = {}", quote(&self.log.to_string_lossy())),
            format!("$exe = {}", quote(&self.exe.to_string_lossy())),
            // The same lines as `log` writes (UTC, level, message).
            "function Note([string]$level, [string]$text) { try { [IO.File]::AppendAllText($log, \
             [DateTime]::UtcNow.ToString('s') + 'Z ' + $level + ' helper: ' + $text + [Environment]::NewLine) } catch {} }"
                .to_owned(),
            format!("Note 'INFO' 'waiting for SandHouse (pid {pid}) to quit'"),
            // By name too, in case the id is someone else's by now.
            format!(
                "$app = Get-Process -Id {pid} -ErrorAction SilentlyContinue | Where-Object {{ $_.ProcessName -eq \
                 [IO.Path]::GetFileNameWithoutExtension($exe) }}"
            ),
            format!(
                "if ($app -and -not $app.WaitForExit(60000)) {{ Note 'WARN' 'still running after 60 s: stopping it'; \
                 Stop-Process -Id {pid} -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1 }}"
            ),
            format!("try {{ {install} }} catch {{ Note 'ERROR' ('couldn''t run the installer: ' + $_.Exception.Message) }}"),
            "try { Note 'INFO' 'starting SandHouse'; Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe) } \
             catch { Note 'ERROR' ('couldn''t start SandHouse: ' + $_.Exception.Message) }"
                .to_owned(),
        ]
        .join("; ")
    }
}

/// Runs dx's NSIS setup silently (`/S`) into the folder this copy is in
/// (`/D`, which NSIS wants last and unquoted). Waits for the installer
/// alone, not what it starts (`Start-Process -Wait` would also wait for
/// the WebView2 bootstrapper's updater, which can stay running). Exit
/// codes: 0 done, 1 cancelled, 2 aborted.
#[cfg(any(windows, test))]
fn nsis(setup: &Path, dir: &Path) -> String {
    [
        format!("$setup = {}", quote(&setup.to_string_lossy())),
        format!("$dir = {}", quote(&dir.to_string_lossy())),
        "Note 'INFO' ('running ' + $setup + ' /S /D=' + $dir)".to_owned(),
        "$p = Start-Process -FilePath $setup -ArgumentList '/S', ('/D=' + $dir) -PassThru".to_owned(),
        // Or `ExitCode` can come back empty.
        "$null = $p.Handle".to_owned(),
        "if (-not $p.WaitForExit(600000)) { Note 'ERROR' 'the installer was still running after 10 minutes' } \
         elseif ($p.ExitCode -eq 0) { Note 'INFO' 'the installer finished (exit code 0)' } \
         else { Note 'ERROR' ('the installer failed (exit code ' + $p.ExitCode + ')') }"
            .to_owned(),
        "Remove-Item -LiteralPath $setup -ErrorAction SilentlyContinue".to_owned(),
    ]
    .join("; ")
}

/// msiexec with a progress bar and no reboot, logging verbosely to
/// `msi_log`. The `.msi` is per machine, so Windows asks for an admin's
/// consent. Exit codes: 0 done, 3010 done but wants a restart, 1602
/// cancelled (the consent prompt said no).
#[cfg(any(windows, test))]
fn msi(msi: &Path, msi_log: &Path) -> String {
    [
        format!("$msi = {}", quote(&msi.to_string_lossy())),
        format!("$msiLog = {}", quote(&msi_log.to_string_lossy())),
        r"$msiexec = Join-Path $env:SystemRoot 'System32\msiexec.exe'".to_owned(),
        "Note 'INFO' ('running msiexec /i ' + $msi + ' /passive /norestart')".to_owned(),
        // `[char]34` is a double quote, around paths that may have spaces.
        "$p = Start-Process -FilePath $msiexec -ArgumentList '/i', ([char]34 + $msi + [char]34), '/passive', \
         '/norestart', '/L*v', ([char]34 + $msiLog + [char]34) -PassThru"
            .to_owned(),
        "$null = $p.Handle".to_owned(),
        "if (-not $p.WaitForExit(1800000)) { Note 'ERROR' 'msiexec was still running after 30 minutes' } \
         elseif ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) { Note 'INFO' ('msiexec finished (exit code ' + $p.ExitCode + ')') } \
         elseif ($p.ExitCode -eq 1602) { Note 'ERROR' 'the install was cancelled (exit code 1602)' } \
         else { Note 'ERROR' ('msiexec failed (exit code ' + $p.ExitCode + '); see ' + $msiLog) }"
            .to_owned(),
        "Remove-Item -LiteralPath $msi -ErrorAction SilentlyContinue".to_owned(),
    ]
    .join("; ")
}

/// A PowerShell string literal: in single quotes, with any quote inside
/// doubled. PowerShell takes the curly ones for quotes too.
#[cfg(any(windows, test))]
fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

#[cfg(windows)]
mod windows {
    use std::{os::windows::process::CommandExt, process::Command};

    use cargo_packager_updater::Error;

    use super::log;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Starts the helper, hidden. It outlives this process.
    pub fn run(script: &str) -> Result<(), Error> {
        let powershell = std::env::var("SYSTEMROOT").map_or_else(
            |_| "powershell.exe".to_owned(),
            |root| format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        let child = Command::new(&powershell)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
            .spawn()?;
        log::info(format!("started the helper ({powershell}, pid {})", child.id()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Helper, msi, nsis, quote};

    #[test]
    fn quotes_for_powershell() {
        assert_eq!(quote(r"C:\Users\Ann\AppData"), r"'C:\Users\Ann\AppData'");
        assert_eq!(quote(r"C:\Users\O'Brien"), r"'C:\Users\O''Brien'");
        assert_eq!(quote("C:\\Users\\O\u{2019}Brien"), "'C:\\Users\\O\u{2019}\u{2019}Brien'");
    }

    fn helper() -> Helper<'static> {
        Helper {
            log: PathBuf::from(r"C:\Users\O'Brien\AppData\Local\sandhouse\update.log"),
            pid: 4242,
            exe: Path::new(r"C:\Users\O'Brien\AppData\Local\Programs\Sandhouse\sandhouse.exe"),
        }
    }

    /// One argument for `-Command`: no double quotes or line breaks for
    /// the command line to mangle.
    fn passes_through(script: &str) {
        assert!(!script.contains('"'), "{script}");
        assert!(!script.contains('\n') && !script.contains('\r'), "{script}");
        assert_eq!(script.matches('{').count(), script.matches('}').count(), "{script}");
    }

    #[test]
    fn the_nsis_helper_waits_installs_and_restarts() {
        let setup =
            Path::new(r"C:\Users\O'Brien\AppData\Local\sandhouse\updates\0.4.4-SandHouse-windows-x64-setup.exe");
        let dir = Path::new(r"C:\Users\O'Brien\AppData\Local\Programs\Sandhouse");
        let script = helper().script(&nsis(setup, dir));
        passes_through(&script);
        assert!(script.contains("Get-Process -Id 4242"));
        assert!(script.contains("$app.WaitForExit(60000)"));
        assert!(script.contains(r"$dir = 'C:\Users\O''Brien\AppData\Local\Programs\Sandhouse'"));
        assert!(script.contains("-ArgumentList '/S', ('/D=' + $dir)"));
        assert!(script.contains("$p.ExitCode"));
        // In that order: wait, install, start.
        let wait = script.find("WaitForExit(60000)").unwrap();
        let install = script.find("Start-Process -FilePath $setup").unwrap();
        let start = script.find("Start-Process -FilePath $exe").unwrap();
        assert!(wait < install && install < start);
    }

    #[test]
    fn the_msi_helper_logs_msiexec() {
        let script = helper().script(&msi(
            Path::new(r"C:\Temp\Sand House.msi"),
            Path::new(r"C:\Users\Ann\AppData\Local\sandhouse\update-msi.log"),
        ));
        passes_through(&script);
        assert!(script.contains("'/passive', '/norestart', '/L*v'"));
        assert!(script.contains("3010"));
        assert!(script.contains("1602"));
    }
}
