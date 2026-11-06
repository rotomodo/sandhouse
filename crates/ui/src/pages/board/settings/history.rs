//! The History tab, the owner's only: the saved versions of the board's
//! spaces from the last few days (`api::history`), and bringing the
//! spaces back to one. What's there is saved first, and that save shows
//! at the top ("Before restoring to …"), so restoring it undoes the
//! restore.
//!
//! Times are in the viewer's zone, so the list loads in the browser
//! (`use_resource`), never on the server.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use super::capitalized;
use crate::{
    components::{ConfirmAction, EmptyState, ErrorLine, LoadError, Loading, icon, use_mutation},
    error_text, local_time,
    pages::board::use_board,
};
use models::{
    board::Membership,
    history::{BoardSnapshot, HISTORY_DAYS, SnapshotKind},
};

#[component]
pub(super) fn History() -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut snapshots = use_resource(move || async move { api::history::board_history(board).await });
    let mut restored = use_signal(|| None::<String>);

    if ctx.board.read().membership != Membership::Owner {
        return rsx! {
            section { class: "card settings-section",
                p { class: "settings-hint", "Only the board's owner can see and restore its history." }
            }
        };
    }

    let now = Utc::now();
    let list = match &*snapshots.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load the board's history", err: error_text(err) } },
        Some(Ok(list)) if list.is_empty() => rsx! {
            EmptyState { icon: icon::HISTORY, title: "No saved versions yet",
                "The board's spaces are saved after they change, every 15 minutes at most, and once a day."
            }
        },
        Some(Ok(list)) => {
            // Grouped by the day they were taken, in the viewer's zone.
            let mut days: Vec<(String, Vec<BoardSnapshot>)> = Vec::new();
            for snapshot in list {
                let heading = local_time::day_heading(snapshot.taken_at, now);
                match days.last_mut() {
                    Some((day, group)) if *day == heading => group.push(snapshot.clone()),
                    _ => days.push((heading, vec![snapshot.clone()])),
                }
            }
            rsx! {
                for (day, group) in days {
                    h3 { key: "{day}", class: "bh-day", "{day}" }
                    ul { class: "bh-list",
                        for snapshot in group {
                            SnapshotRow {
                                key: "{snapshot.id}",
                                snapshot: snapshot.clone(),
                                now,
                                on_restored: move |said: String| {
                                    restored.set(Some(said));
                                    snapshots.restart();
                                },
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "History" }
            p { class: "settings-hint",
                "Saved versions of everything in the board's spaces (pages, work items, decks, diagrams, slides, LaTeX and apps) from the last {HISTORY_DAYS} days. Restoring one brings the spaces back to how they were then, for everyone. What's there now is saved first, so you can undo it. Members, roles, channels and settings aren't part of it."
            }
            if let Some(said) = restored() {
                p { class: "form-saved", role: "status", "{said}" }
            }
            {list}
        }
    }
}

/// What a saved version is, in a few words.
fn label(snapshot: &BoardSnapshot, now: DateTime<Utc>) -> String {
    match snapshot.kind {
        SnapshotKind::Recent => "Saved after changes".to_owned(),
        SnapshotKind::Daily => "Daily save".to_owned(),
        SnapshotKind::BeforeRestore => {
            let to = snapshot
                .restored_to_at
                .map(|at| local_time::when(at, now))
                .unwrap_or_else(|| "an earlier version".into());
            match &snapshot.by {
                Some(by) => format!("Before {} restored to {to}", by.display_name()),
                None => format!("Before restoring to {to}"),
            }
        }
    }
}

#[component]
fn SnapshotRow(snapshot: BoardSnapshot, now: DateTime<Utc>, on_restored: EventHandler<String>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let restoring = use_mutation();
    let id = snapshot.id;
    let at = local_time::when(snapshot.taken_at, now);
    let things = if snapshot.row_count == 1 { "1 thing".to_owned() } else { format!("{} things", snapshot.row_count) };
    let undo = snapshot.kind == SnapshotKind::BeforeRestore;

    rsx! {
        li { class: if undo { "bh-row bh-row-undo" } else { "bh-row" },
            span { class: "bh-time", title: "{snapshot.taken_at}", "{local_time::clock(snapshot.taken_at)}" }
            span { class: "bh-what",
                span { class: "bh-label", "{label(&snapshot, now)}" }
                span { class: "bh-count", "{things}" }
            }
            ConfirmAction {
                mutation: restoring,
                prompt: format!("Bring every space back to {at}?"),
                label: "Restore",
                busy_label: "Restoring…",
                danger: false,
                on_confirm: move |()| {
                    let at = at.clone();
                    restoring.clear();
                    restoring.run_with(
                        api::history::restore_board(board, id),
                        move |_| on_restored.call(format!("Restored to {at}. To undo it, restore the version saved just before, now at the top.")),
                        |err| Some(capitalized(&error_text(&err))),
                    );
                },
                if undo { "Restore (undo)" } else { "Restore" }
            }
            ErrorLine { error: restoring.error(), inline: true }
        }
    }
}
