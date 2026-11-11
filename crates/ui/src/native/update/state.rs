//! What one launch tells the next about updating, in `update.json` next to
//! the log: the update just handed to an installer, so the copy that starts
//! next can tell whether it took; and the version an update to didn't
//! take, so it isn't tried again by itself (a broken update can't loop)
//! and the gate can say so.

use std::{fs, path::PathBuf};

use models::app_version::is_older;
use serde::{Deserialize, Serialize};

use super::log;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// Handed to an installer, which should start the new version.
    #[serde(default)]
    pub pending: Option<Pending>,
    /// Didn't take.
    #[serde(default)]
    pub failed: Option<Failed>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    pub version: String,
    /// The log's last error for it (`log::last_error`), or what's known.
    pub error: String,
}

/// What starting tells about the last update.
#[derive(Debug, PartialEq)]
pub enum Last {
    Nothing,
    /// It took: this is the new version.
    Updated {
        from: String,
        to: String,
    },
    /// This copy is older than a version an update to didn't take, then or
    /// before.
    Failed(Failed),
}

impl Saved {
    /// Starting as `current`, with the update log `log`: what to keep, and
    /// what to say.
    pub fn on_start(self, current: &str, log: &str) -> (Saved, Last) {
        match self.pending {
            Some(pending) if !is_older(current, &pending.to) => {
                (Saved::default(), Last::Updated { from: pending.from, to: pending.to })
            }
            Some(pending) => {
                let error = log::last_error(log)
                    .unwrap_or_else(|| format!("The installer ran, but SandHouse is still {current}."));
                let failed = Failed { version: pending.to, error };
                (Saved { pending: None, failed: Some(failed.clone()) }, Last::Failed(failed))
            }
            // Until this copy is that version or newer (put in by hand,
            // say).
            None => match self.failed {
                Some(failed) if is_older(current, &failed.version) => {
                    (Saved { pending: None, failed: Some(failed.clone()) }, Last::Failed(failed))
                }
                _ => (Saved::default(), Last::Nothing),
            },
        }
    }

    /// Whether to update to `version` without being asked (at launch, or
    /// in the background): not to one that didn't take, or anything older.
    pub fn may_try(&self, version: &str) -> bool {
        self.failed.as_ref().is_none_or(|failed| is_older(&failed.version, version))
    }
}

fn path() -> Option<PathBuf> {
    Some(log::dir()?.join("update.json"))
}

/// What the last launch left; nothing if it's missing or unreadable.
pub fn load() -> Saved {
    path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(saved: &Saved) {
    let Some(path) = path() else { return };
    let written = if *saved == Saved::default() {
        match fs::remove_file(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    } else {
        fs::create_dir_all(log::dir().unwrap_or_default())
            .and_then(|()| fs::write(&path, serde_json::to_vec(saved).unwrap_or_default()))
    };
    if let Err(err) = written {
        log::warn(format!("couldn't save {}: {err}", path.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::{Failed, Last, Pending, Saved};

    fn pending(from: &str, to: &str) -> Saved {
        Saved { pending: Some(Pending { from: from.into(), to: to.into() }), failed: None }
    }

    #[test]
    fn an_update_that_took() {
        let (kept, last) = pending("0.4.3", "0.4.4").on_start("0.4.4", "");
        assert_eq!(kept, Saved::default());
        assert_eq!(last, Last::Updated { from: "0.4.3".into(), to: "0.4.4".into() });
    }

    #[test]
    fn an_update_that_didnt_take_keeps_its_error() {
        let log = "2026-11-10T10:01:00Z INFO installing 0.4.4 (windows-x86_64-nsis)\n\
                   2026-11-10T10:01:04Z ERROR helper: the installer failed (exit code 2)\n";
        let (kept, last) = pending("0.4.3", "0.4.4").on_start("0.4.3", log);
        let failed = Failed { version: "0.4.4".into(), error: "the installer failed (exit code 2)".into() };
        assert_eq!(kept, Saved { pending: None, failed: Some(failed.clone()) });
        assert_eq!(last, Last::Failed(failed));

        // Without an error in the log, it still says what happened.
        let (_, last) = pending("0.4.3", "0.4.4").on_start("0.4.3", "");
        let Last::Failed(failed) = last else { panic!("{last:?}") };
        assert!(failed.error.contains("still 0.4.3"));
    }

    #[test]
    fn a_failed_version_isnt_tried_again_by_itself() {
        let (kept, _) = pending("0.4.3", "0.4.4").on_start("0.4.3", "");
        assert!(!kept.may_try("0.4.4"));
        assert!(!kept.may_try("0.4.3"));
        assert!(kept.may_try("0.4.5"));
        assert!(Saved::default().may_try("0.4.4"));

        // The next launch still knows, and still says so.
        let (kept, last) = kept.on_start("0.4.3", "");
        assert!(!kept.may_try("0.4.4"));
        assert!(matches!(last, Last::Failed(_)));
    }

    #[test]
    fn a_failure_is_forgotten_once_past_it() {
        let (kept, _) = pending("0.4.3", "0.4.4").on_start("0.4.3", "");
        // Installed by hand.
        let (kept, last) = kept.on_start("0.4.4", "");
        assert_eq!(kept, Saved::default());
        assert_eq!(last, Last::Nothing);
    }

    #[test]
    fn reads_what_it_wrote() {
        let saved = Saved { pending: Some(Pending { from: "1.0.0".into(), to: "1.1.0".into() }), failed: None };
        let json = serde_json::to_vec(&saved).unwrap();
        assert_eq!(serde_json::from_slice::<Saved>(&json).unwrap(), saved);
        assert_eq!(serde_json::from_slice::<Saved>(b"{}").unwrap(), Saved::default());
    }
}
