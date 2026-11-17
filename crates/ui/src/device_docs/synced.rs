//! An editor's working copy of a document, kept in step with the device's
//! (`use_synced`): for editors that hold changes of their own a while
//! (a drag under way, undo steps), the diagram and slides editors.

use dioxus::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::use_device_docs;

/// How often the working copy is written here, in milliseconds: the
/// device's copy is sent on from there (`PUSH_MS`).
const TICK_MS: u32 = 400;

/// How an editor's changes are getting on, for its status line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum SaveStatus {
    #[default]
    Saved,
    Saving,
    /// Kept here, but the server can't be reached.
    NotSent,
}

impl SaveStatus {
    /// The status line: `error` if a change was refused here, nothing for
    /// those who can't change it.
    pub fn line(self, error: Option<&str>, can_edit: bool) -> String {
        match (error, self) {
            (Some(err), _) => format!("Couldn't save: {err}"),
            (None, SaveStatus::NotSent) => "Not sent yet".to_owned(),
            (None, SaveStatus::Saving) => "Saving…".to_owned(),
            (None, SaveStatus::Saved) if can_edit => "Saved".to_owned(),
            (None, SaveStatus::Saved) => String::new(),
        }
    }
}

/// An editor's status line, as `use_synced` keeps it: how its changes are
/// getting on, and why the last one couldn't be written here, if it
/// couldn't. `SaveStatusBadge` shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SaveLine {
    pub status: SaveStatus,
    pub error: Option<String>,
    /// Those who can't change it see nothing once it's saved.
    pub can_edit: bool,
}

impl SaveLine {
    /// What the line says (`SaveStatus::line`); empty for nothing.
    pub fn text(&self) -> String {
        self.status.line(self.error.as_deref(), self.can_edit)
    }

    /// Whether it says a change couldn't be saved.
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
}

/// Keeps `doc`, an editor's working copy of the part of document `id`
/// that `part` reads from its file type `F` (and `put` writes back), and
/// the device's copy in step. What changes here is written there every
/// `TICK_MS` and when the editor goes, unless `held` (a drag under way);
/// what comes in from others is handed to `take_in` with what the editor
/// last had in step (`base`, `theirs`), to merge into `doc` (and its undo
/// steps). Never writes over what came in: that's taken in first.
///
/// How it's getting on goes to `status_out`, with why the last change
/// couldn't be written (it broke the kind's rules), if it couldn't.
#[allow(clippy::too_many_arguments)]
pub(crate) fn use_synced<F, T>(
    board: Uuid,
    id: Uuid,
    doc: Signal<T>,
    can_edit: bool,
    part: fn(&F) -> T,
    put: fn(&mut F, T),
    held: impl Fn() -> bool + Copy + 'static,
    take_in: impl Fn(&T, &T) + Copy + 'static,
    mut status_out: Signal<SaveLine>,
) where
    F: Serialize + DeserializeOwned + 'static,
    T: Clone + PartialEq + 'static,
{
    let docs = use_device_docs();
    // What the device's copy held when the two were last in step.
    let mut base = use_signal(|| doc.peek().clone());
    let mut error = use_signal(|| None::<String>);
    let read = move || docs.peek_value::<F>(board, id);

    let mut catch_up = move || {
        let Some(file) = read() else { return };
        let theirs = part(&file);
        if theirs != *base.peek() && !held() {
            take_in(&base.peek(), &theirs);
            base.set(theirs);
        }
    };
    let mut save = move || {
        // Nothing new here: no need to read the device's copy.
        if !can_edit || held() || *doc.peek() == *base.peek() {
            return;
        }
        let mine = doc.peek().clone();
        let Some(mut file) = read() else { return };
        // Others' changes came first: they're taken in before writing.
        if part(&file) != *base.peek() {
            return;
        }
        put(&mut file, mine.clone());
        let written = serde_json::to_value(&file).map_err(|err| err.to_string()).and_then(|value| {
            let written = docs.write(board, id, &value);
            if written.is_ok() {
                base.set(mine);
            }
            written
        });
        let failed = written.err();
        if *error.peek() != failed {
            error.set(failed);
        }
    };

    // Others' changes, as soon as they're here.
    use_effect(move || {
        docs.track();
        catch_up();
    });
    use_future(move || async move {
        loop {
            crate::sleep(TICK_MS).await;
            catch_up();
            save();
        }
    });
    // What's left, on the way out.
    use_drop(move || {
        catch_up();
        save();
    });
    use_effect(move || {
        let line = SaveLine { status: docs.status(board, id), error: error.read().clone(), can_edit };
        if *status_out.peek() != line {
            status_out.set(line);
        }
    });
}
