//! `/boards/<id>/pages/<page>/history`: a page's revisions, for pages of
//! every kind of space. Each is a stretch of one person's editing (see
//! `db::pages::record`), newest first, the first being the page as it is
//! now. Picking one shows what it changed from the one before, line by
//! line, or how it read; collaborators and up can put the page back to it,
//! which adds a revision rather than dropping the ones since.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, use_board};
use crate::{
    api,
    models::{
        board::Permission,
        page::{DiffKind, DiffLine, PageHistory, Revision, display_title},
    },
    ui::{
        Route,
        components::{
            Avatar, Markdown, ago,
            icon::{self, Icon},
        },
        error_text, keyed,
    },
};

/// Unchanged lines kept around each change; longer runs fold away.
const CONTEXT: usize = 3;

#[component]
pub fn History(id: Uuid, page: Uuid) -> Element {
    let mut loaded = use_server_future(use_reactive!(|(id, page)| async move {
        api::pages::page_history(id, page)
            .await
            .map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))
    }))?;

    match &*loaded.read() {
        Some(Ok(history)) if history.page.id == page => keyed(rsx! {
            HistoryView { key: "{page}", history: history.clone(), on_restored: move |_| loaded.restart() }
        }),
        None | Some(Ok(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            p { class: "feed-note", "Loading…" }
        },
        Some(Err((true, _))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::HISTORY, size: 24 } }
                    h2 { "This page isn't here" }
                    p { "It may have been deleted for good, and its history with it." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
                }
            }
        },
        Some(Err((false, err))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            p { class: "feed-note feed-error", "Couldn't load the history: {err}" }
        },
    }
}

#[component]
fn HistoryView(history: PageHistory, on_restored: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let page = history.page.clone();
    let page_id = page.id;
    let revisions = history.revisions.clone();
    let current = revisions.first().map(|revision| revision.id);
    let mut selected = use_signal(|| current);
    let can_restore = ctx.can_in(page.space_id, Permission::Edit) && page.trashed_at.is_none();
    let title = page.display_title().to_owned();
    let board_name = ctx.board.read().name.clone();
    let open = revisions.iter().find(|revision| Some(revision.id) == selected()).cloned();

    rsx! {
        document::Title { "History of {title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                Link { class: "button button-ghost button-small", to: Route::PageView { id: board, page: page_id }, "Back to the page" }
            },
            SpaceCrumb { space: page.space_id }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            Link { class: "wk-crumb", to: Route::PageView { id: board, page: page_id },
                span { class: "wk-crumb-label", "{title}" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page", span { class: "wk-crumb-label", "History" } }
        }
        div { class: "bw-scroll",
            if page.trashed_at.is_some() {
                div { class: "wk-trashed-banner", role: "status",
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "wk-trashed-text", "This page is in the trash. Put it back to restore an old version." }
                }
            }
            if revisions.is_empty() {
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::HISTORY, size: 24 } }
                    h2 { "No history yet" }
                    p { "Each stretch of editing is kept here once the page has something in it." }
                }
            } else {
                div { class: "hs",
                    ol { class: "hs-list", "aria-label": "Revisions, newest first",
                        for (i, revision) in revisions.iter().enumerate() {
                            li { key: "{revision.id}",
                                RevisionRow {
                                    revision: revision.clone(),
                                    is_current: i == 0,
                                    is_open: Some(revision.id) == selected(),
                                    onpick: move |id| selected.set(Some(id)),
                                }
                            }
                        }
                    }
                    if let Some(revision) = open {
                        RevisionPane {
                            key: "{revision.id}",
                            page: page_id,
                            is_current: Some(revision.id) == current,
                            can_restore,
                            revision,
                            on_restored: move |_| on_restored.call(()),
                        }
                    }
                }
            }
        }
    }
}

/// Who edited, and when: one save, or from the first save of the stretch
/// to its last.
fn when(revision: &Revision) -> String {
    let last = when_edited(&ago(revision.updated_at));
    if (revision.updated_at - revision.created_at).num_seconds() < 60 {
        return last;
    }
    let first = ago(revision.created_at);
    let last_ago = ago(revision.updated_at);
    if first == last_ago { last } else { format!("{first} → {last_ago}") }
}

/// The full date and time, for a hover.
fn exact(at: DateTime<Utc>) -> String {
    at.format("%b %-d, %Y, %H:%M UTC").to_string()
}

fn editor_name(revision: &Revision) -> String {
    match &revision.edited_by {
        Some(user) => user.display_name().to_owned(),
        None => "Someone who's left".to_owned(),
    }
}

#[component]
fn RevisionRow(revision: Revision, is_current: bool, is_open: bool, onpick: EventHandler<Uuid>) -> Element {
    let id = revision.id;
    let name = editor_name(&revision);
    let span = format!("{} to {}", exact(revision.created_at), exact(revision.updated_at));
    rsx! {
        button {
            class: if is_open { "hs-row hs-row-open" } else { "hs-row" },
            r#type: "button",
            "aria-pressed": is_open,
            title: "{span}",
            onclick: move |_| onpick.call(id),
            match &revision.edited_by {
                Some(user) => rsx! { Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 24 } },
                None => rsx! { span { class: "hs-avatar-gone", Icon { paths: icon::HISTORY, size: 14 } } },
            }
            span { class: "hs-row-text",
                span { class: "hs-row-who", "{name}" }
                span { class: "hs-row-when", "{when(&revision)}" }
            }
            if is_current {
                span { class: "hs-current", "Current" }
            }
        }
    }
}

/// One revision: what it changed, or how it read, and putting it back.
#[component]
fn RevisionPane(page: Uuid, revision: Revision, is_current: bool, can_restore: bool, on_restored: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = revision.id;
    let loaded = use_resource(move || async move { api::pages::page_revision(board, page, id).await.map_err(|err| error_text(&err)) });
    let mut preview = use_signal(|| false);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let name = editor_name(&revision);

    let restore = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::pages::restore_revision(board, page, id).await {
                Ok(()) => {
                    // The page's title may be back to an old one.
                    ctx.fetch_nav().await;
                    on_restored.call(());
                }
                Err(err) => {
                    error.set(Some(format!("Couldn't restore it: {}", error_text(&err))));
                    busy.set(false);
                }
            }
        });
    };

    let content = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load this version: {err}" } },
        Some(Ok(view)) => {
            let renamed = view.old_title.clone();
            let changed = view.diff.iter().any(|line| line.kind != DiffKind::Same);
            rsx! {
                if let Some(old) = renamed {
                    p { class: "hs-renamed",
                        "Renamed from "
                        q { "{display_title(&old)}" }
                        " to "
                        q { "{view.revision.display_title()}" }
                    }
                }
                if preview() {
                    div { class: "hs-preview",
                        h1 { class: "wk-title-static", "{view.revision.display_title()}" }
                        Markdown { source: view.body.clone(), empty: "This version was empty." }
                    }
                } else if !changed {
                    p { class: "feed-note", "The text didn't change." }
                } else {
                    Diff { lines: view.diff.clone() }
                }
            }
        }
    };

    rsx! {
        section { class: "hs-pane", "aria-label": "This version",
            div { class: "hs-pane-head",
                div { class: "hs-pane-who",
                    strong { "{name}" }
                    span { title: "{exact(revision.updated_at)}", "{when(&revision)}" }
                    if is_current {
                        span { class: "hs-current", "Current" }
                    }
                }
                div { class: "hs-pane-actions", role: "group", "aria-label": "Show",
                    button {
                        class: if !preview() { "wk-text-button wk-text-button-on" } else { "wk-text-button" },
                        r#type: "button",
                        "aria-pressed": !preview(),
                        onclick: move |_| preview.set(false),
                        "Changes"
                    }
                    button {
                        class: if preview() { "wk-text-button wk-text-button-on" } else { "wk-text-button" },
                        r#type: "button",
                        "aria-pressed": preview(),
                        onclick: move |_| preview.set(true),
                        "Preview"
                    }
                    if can_restore && !is_current && !confirming() {
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true),
                            Icon { paths: icon::HISTORY, size: 14 }
                            "Restore this version"
                        }
                    }
                }
            }
            if confirming() {
                div { class: "hs-confirm", role: "alertdialog", "aria-label": "Restore this version?",
                    span { "Put the page back to this version? What it says now stays in the history." }
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(), onclick: restore, "Restore" }
                    button { class: "button button-ghost button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| confirming.set(false), "Cancel"
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            {content}
        }
    }
}

/// A piece of a diff as shown: lines, or a run of unchanged ones folded
/// away (numbered, to unfold).
#[derive(Clone, Debug, PartialEq)]
enum Chunk {
    Lines(Vec<DiffLine>),
    Folded(usize, Vec<DiffLine>),
}

/// `lines`, with runs of unchanged lines longer than `context` either side
/// of a change (and a few to make folding worth it) folded away.
fn chunks(lines: &[DiffLine], context: usize) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut shown: Vec<DiffLine> = Vec::new();
    let mut folds = 0;
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != DiffKind::Same {
            shown.push(lines[i].clone());
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && lines[i].kind == DiffKind::Same {
            i += 1;
        }
        let run = &lines[start..i];
        let keep_before = if start == 0 { 0 } else { context };
        let keep_after = if i == lines.len() { 0 } else { context };
        // Folding fewer than three lines isn't worth the click.
        if run.len() < keep_before + keep_after + 3 {
            shown.extend_from_slice(run);
            continue;
        }
        shown.extend_from_slice(&run[..keep_before]);
        if !shown.is_empty() {
            out.push(Chunk::Lines(std::mem::take(&mut shown)));
        }
        out.push(Chunk::Folded(folds, run[keep_before..run.len() - keep_after].to_vec()));
        folds += 1;
        shown.extend_from_slice(&run[run.len() - keep_after..]);
    }
    if !shown.is_empty() {
        out.push(Chunk::Lines(shown));
    }
    out
}

#[component]
fn Diff(lines: Vec<DiffLine>) -> Element {
    let mut unfolded = use_signal(Vec::<usize>::new);
    let chunks = chunks(&lines, CONTEXT);
    rsx! {
        div { class: "hs-diff", role: "table", "aria-label": "Changes",
            for (i, chunk) in chunks.into_iter().enumerate() {
                match chunk {
                    Chunk::Lines(lines) => rsx! {
                        for (j, line) in lines.into_iter().enumerate() {
                            DiffRow { key: "{i}-{j}", line }
                        }
                    },
                    Chunk::Folded(n, lines) if unfolded.read().contains(&n) => rsx! {
                        for (j, line) in lines.into_iter().enumerate() {
                            DiffRow { key: "{i}-{j}", line }
                        }
                    },
                    Chunk::Folded(n, lines) => rsx! {
                        button {
                            key: "{i}-fold",
                            class: "hs-fold",
                            r#type: "button",
                            onclick: move |_| unfolded.write().push(n),
                            if lines.len() == 1 { "… 1 unchanged line …" } else { "… {lines.len()} unchanged lines …" }
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn DiffRow(line: DiffLine) -> Element {
    let (class, sign, label) = match line.kind {
        DiffKind::Same => ("hs-line", " ", "Unchanged"),
        DiffKind::Added => ("hs-line hs-added", "+", "Added"),
        DiffKind::Removed => ("hs-line hs-removed", "−", "Removed"),
    };
    rsx! {
        div { class, role: "row",
            span { class: "hs-sign", role: "cell", "aria-label": label, "{sign}" }
            span { class: "hs-text", role: "cell", "{line.text}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine { kind, text: text.into() }
    }

    fn shape(chunks: &[Chunk]) -> Vec<String> {
        chunks
            .iter()
            .map(|chunk| match chunk {
                Chunk::Lines(lines) => lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(","),
                Chunk::Folded(n, lines) => format!("fold{n}:{}", lines.len()),
            })
            .collect()
    }

    #[test]
    fn long_unchanged_runs_fold_around_changes() {
        let mut lines: Vec<DiffLine> = (0..10).map(|i| line(DiffKind::Same, &format!("a{i}"))).collect();
        lines.push(line(DiffKind::Removed, "old"));
        lines.push(line(DiffKind::Added, "new"));
        lines.extend((0..10).map(|i| line(DiffKind::Same, &format!("b{i}"))));
        lines.push(line(DiffKind::Added, "end"));
        let got = shape(&chunks(&lines, 3));
        assert_eq!(got, ["fold0:7", "a7,a8,a9,old,new,b0,b1,b2", "fold1:4", "b7,b8,b9,end"]);
    }

    #[test]
    fn short_runs_and_no_changes_stay_put() {
        let lines = vec![line(DiffKind::Added, "x"), line(DiffKind::Same, "s1"), line(DiffKind::Same, "s2"), line(DiffKind::Added, "y")];
        assert_eq!(shape(&chunks(&lines, 3)), ["x,s1,s2,y"]);
        let same: Vec<DiffLine> = (0..2).map(|i| line(DiffKind::Same, &format!("s{i}"))).collect();
        assert_eq!(shape(&chunks(&same, 3)), ["s0,s1"]);
        assert!(chunks(&[], 3).is_empty());
    }
}
