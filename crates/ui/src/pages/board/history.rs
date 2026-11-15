//! `/boards/<id>/pages/<page>/history`: a page's versions, for pages of
//! every kind of space. Each is a stretch of one person's editing (any
//! document's history, `api::space_docs::doc_versions`), newest first,
//! the first being the page as it is now. Picking one shows what it
//! changed from the one before, line by line, or how it read;
//! collaborators and up can put the page back to it, which adds a version
//! rather than dropping the ones since.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, use_board};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        Avatar, EmptyState, ErrorLine, LoadError, Loading, NotHere, ago,
        editor::LiveEditor,
        icon::{self, Icon},
        not_found, use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    page::{DiffKind, DiffLine, PAGE, PageVersion, display_title},
    space_doc::{DocAction, Kind, Version},
    sync::DocMeta,
};

/// Unchanged lines kept around each change; longer runs fold away.
const CONTEXT: usize = 3;

#[component]
pub fn History(id: Uuid, page: Uuid) -> Element {
    let ctx = use_board();
    let Some(mut loaded) = use_reloaded(use_reactive!(|(id, page)| async move {
        api::space_docs::doc_versions(id, page).await.map(|versions| (page, versions)).map_err(not_found)
    }))?
    else {
        return rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            Loading {}
        };
    };
    let meta = ctx.docs.meta(id, page).filter(|meta| meta.kind == PAGE.name());
    let gone = rsx! {
        PaneHeader { span { class: "wk-crumb", "History" } }
        div { class: "bw-scroll",
            NotHere { icon: icon::HISTORY, noun: "page", back: Route::BoardPage { id },
                hint: "It may have been deleted for good, and its history with it.",
            }
        }
    };

    match (&*loaded.read(), meta) {
        (Some(Ok((of, versions))), Some(meta)) if *of == page => keyed(rsx! {
            HistoryView { key: "{page}", meta, versions: versions.clone(), on_restored: move |_| loaded.restart() }
        }),
        (Some(Err((true, _))), _) => gone,
        (Some(Ok(_)), None) if ctx.docs.listed(id) => gone,
        (Some(Err((false, err))), _) => rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            LoadError { what: "load the history", err }
        },
        _ => rsx! {
            PaneHeader { span { class: "wk-crumb", "History" } }
            Loading {}
        },
    }
}

#[component]
fn HistoryView(meta: DocMeta, versions: Vec<Version>, on_restored: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let page_id = meta.id;
    let current = versions.first().map(|version| version.id);
    let mut selected = use_signal(|| current);
    let trashed = meta.trashed_at.is_some();
    let can_restore = ctx.can_in(meta.space, Permission::Edit) && !trashed;
    let title = display_title(&meta.title).to_owned();
    let board_name = ctx.board.read().name.clone();
    let open = versions.iter().find(|version| Some(version.id) == selected()).cloned();

    rsx! {
        document::Title { "History of {title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                Link { class: "button button-ghost button-small", to: Route::PageView { id: board, page: page_id }, "Back to the page" }
            },
            SpaceCrumb { space: meta.space }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            Link { class: "wk-crumb", to: Route::PageView { id: board, page: page_id },
                span { class: "wk-crumb-label", "{title}" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page", span { class: "wk-crumb-label", "History" } }
        }
        div { class: "bw-scroll",
            if trashed {
                div { class: "wk-trashed-banner", role: "status",
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "wk-trashed-text", "This page is in the trash. Put it back to restore an old version." }
                }
            }
            if versions.is_empty() {
                EmptyState { icon: icon::HISTORY, title: "No history yet",
                    "Each stretch of editing is kept here once the page has something in it."
                }
            } else {
                div { class: "hs",
                    ol { class: "hs-list", "aria-label": "Versions, newest first",
                        for (i, version) in versions.iter().enumerate() {
                            li { key: "{version.id}",
                                RevisionRow {
                                    revision: version.clone(),
                                    is_current: i == 0,
                                    is_open: Some(version.id) == selected(),
                                    onpick: move |id| selected.set(Some(id)),
                                }
                            }
                        }
                    }
                    if let Some(version) = open {
                        RevisionPane {
                            key: "{version.id}",
                            page: page_id,
                            is_current: Some(version.id) == current,
                            can_restore,
                            revision: version,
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
fn when(revision: &Version) -> String {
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

fn editor_name(revision: &Version) -> String {
    match &revision.edited_by {
        Some(user) => user.display_name().to_owned(),
        None => "Someone who's left".to_owned(),
    }
}

#[component]
fn RevisionRow(revision: Version, is_current: bool, is_open: bool, onpick: EventHandler<Uuid>) -> Element {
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
fn RevisionPane(
    page: Uuid,
    revision: Version,
    is_current: bool,
    can_restore: bool,
    on_restored: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = revision.id;
    let loaded = use_resource(move || async move {
        api::space_docs::doc_version(board, page, id)
            .await
            .map(|view| PageVersion::of(&view))
            .map_err(|err| error_text(&err))
    });
    let mut preview = use_signal(|| false);
    let mut confirming = use_signal(|| false);
    let restoring = use_mutation();
    let name = editor_name(&revision);

    let restore = move |_| {
        restoring.run_as(
            "restore it",
            api::space_docs::doc_action(board, page, DocAction::RestoreVersion(id)),
            move |_| {
                // The page comes back with the next pull.
                ctx.docs.refresh(board);
                on_restored.call(());
            },
        );
    };

    let content = match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load this version", err } },
        Some(Ok(view)) => {
            let renamed = view.old_title.clone();
            let changed = view.diff.iter().any(|line| line.kind != DiffKind::Same);
            rsx! {
                if let Some(old) = renamed {
                    p { class: "hs-renamed",
                        "Renamed from "
                        q { "{display_title(&old)}" }
                        " to "
                        q { "{display_title(&view.title)}" }
                    }
                }
                if preview() {
                    div { class: "hs-preview",
                        h1 { class: "wk-title-static", "{display_title(&view.title)}" }
                        LiveEditor { id: "history-body", source: view.body.clone(), editable: false, empty: "This version was empty." }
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
                    button { class: "button button-primary button-small", r#type: "button", disabled: restoring.busy(), onclick: restore, "Restore" }
                    button { class: "button button-ghost button-small", r#type: "button", disabled: restoring.busy(),
                        onclick: move |_| confirming.set(false), "Cancel"
                    }
                }
            }
            ErrorLine { error: restoring.error() }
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
        let lines = vec![
            line(DiffKind::Added, "x"),
            line(DiffKind::Same, "s1"),
            line(DiffKind::Same, "s2"),
            line(DiffKind::Added, "y"),
        ];
        assert_eq!(shape(&chunks(&lines, 3)), ["x,s1,s2,y"]);
        let same: Vec<DiffLine> = (0..2).map(|i| line(DiffKind::Same, &format!("s{i}"))).collect();
        assert_eq!(shape(&chunks(&same, 3)), ["s0,s1"]);
        assert!(chunks(&[], 3).is_empty());
    }
}
