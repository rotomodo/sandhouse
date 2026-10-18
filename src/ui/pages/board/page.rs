//! `/boards/<id>/pages/<page>`: one page of a space (pages, a wiki's, a
//! study space's notes), to read and to edit, Notion style.
//! The title is always editable; the body reads as rendered Markdown until
//! you click Edit (or anywhere on an empty page), which swaps in a textarea
//! with a small formatting toolbar and a preview.
//!
//! Edits save themselves a moment after you stop typing, and on Done,
//! Ctrl/Cmd+S and leaving the page, one save at a time. There's no
//! collaborative editing: whoever saves last wins, and someone else's
//! changes made while you have the page open are overwritten by your next
//! save (see `api::pages::save_page`). Every stretch of editing is kept,
//! though, in the page's history (`history.rs`).
//!
//! Viewers read it only: the title can't be typed in, and there's no Edit.

use chrono::{DateTime, Utc};
use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{
    PaneHeader, new_page, page_actions::trash, pages_space::when_edited, space::{SpaceIcon, space_route}, trash::TrashedView,
    use_board,
};
use crate::{
    api,
    models::{
        board::{BoardNav, Permission},
        page::{Page, PageSummary},
        space::SpaceKind,
        user::PublicUser,
    },
    ui::{
        Route,
        components::{
            Markdown, ago,
            icon::{self, Icon},
            markdown::WikiMarkdown,
        },
        error_text, sleep,
    },
};

/// How long after the last keystroke an edit saves, in milliseconds.
const AUTOSAVE_MS: u32 = 1_200;

/// The body's textarea and the title's input, for the scripts below.
const EDITOR_ID: &str = "wk-editor";
const TITLE_ID: &str = "wk-title";

#[component]
pub fn PageView(id: Uuid, page: Uuid) -> Element {
    let mut loaded = use_server_future(use_reactive!(|(id, page)| async move {
        api::pages::get_page(id, page)
            .await
            .map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))
    }))?;

    match &*loaded.read() {
        // Keyed, so moving to another page starts fresh (and the one you're
        // leaving saves).
        Some(Ok(found)) if found.id == page && found.trashed_at.is_some() => rsx! {
            TrashedView { key: "{found.id}-trashed", page: found.clone(), on_restored: move |_| loaded.restart() }
        },
        Some(Ok(found)) if found.id == page => rsx! { PageEditor { key: "{found.id}", page: found.clone() } },
        None | Some(Ok(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            p { class: "feed-note", "Loading…" }
        },
        Some(Err((true, _))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::PAGE, size: 24 } }
                    h2 { "This page isn't here" }
                    p { "It may have been deleted for good, along with the page or space it was in." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
                }
            }
        },
        Some(Err((false, err))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            p { class: "feed-note feed-error", "Couldn't open this page: {err}" }
        },
    }
}

/// The page's space, the first breadcrumb, leading back to it. Just
/// "Pages" if the space isn't in the side panel (it's in the trash).
#[component]
pub(super) fn SpaceCrumb(space: Uuid) -> Element {
    let ctx = use_board();
    match ctx.space(space) {
        Some(space) => rsx! {
            Link { class: "wk-crumb", to: space_route(&space),
                SpaceIcon { space: space.clone(), size: 16 }
                span { class: "wk-crumb-label", "{space.title}" }
            }
        },
        None => rsx! {
            span { class: "wk-crumb",
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-crumb-label", "Pages" }
            }
        },
    }
}

/// Where a save is at, for the quiet note under the title.
#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
    Failed(String),
}

/// The page as you're editing it, and what's been saved. `Copy`, so every
/// handler can hold it.
#[derive(Clone, Copy)]
struct Draft {
    board: Uuid,
    page: Uuid,
    title: Signal<String>,
    body: Signal<String>,
    /// The title (trimmed) and body the server has, as of the last save.
    saved: Signal<(String, String)>,
    state: Signal<SaveState>,
    in_flight: Signal<bool>,
    /// Something asked to save while a save was in flight; it goes next.
    again: Signal<bool>,
    /// Counts edits, so a delayed save can tell it's been overtaken.
    edits: Signal<u64>,
    /// When it was last edited, and by whom.
    edited: Signal<(DateTime<Utc>, Option<PublicUser>)>,
    /// Set once it's deleted, so nothing tries to save it again.
    deleted: Signal<bool>,
    nav: Signal<BoardNav>,
}

impl Draft {
    /// What's typed, as it would be saved, if it differs from what's saved.
    fn unsaved(&self) -> Option<(String, String)> {
        let title = self.title.try_peek().ok()?.trim().to_owned();
        let body = self.body.try_peek().ok()?.clone();
        let saved = self.saved.try_peek().ok()?;
        (saved.0 != title || saved.1 != body).then_some((title, body))
    }

    /// After a keystroke: saves once typing pauses.
    fn edited(self) {
        let mut edits = self.edits;
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(AUTOSAVE_MS).await;
            if *edits.peek() == seen {
                self.save();
            }
        });
    }

    /// Saves now, unless there's nothing new; if a save is in flight, once
    /// it's back.
    fn save(self) {
        let (mut state, mut in_flight, mut again, mut saved, mut edited) =
            (self.state, self.in_flight, self.again, self.saved, self.edited);
        if *self.deleted.peek() {
            return;
        }
        if *in_flight.peek() {
            again.set(true);
            return;
        }
        let Some((title, body)) = self.unsaved() else {
            return;
        };
        if let Err(err) = Page::validate(&title, &body) {
            state.set(SaveState::Failed(err));
            return;
        }
        in_flight.set(true);
        state.set(SaveState::Saving);
        spawn(async move {
            let result = api::pages::save_page(self.board, self.page, title.clone(), body.clone()).await;
            in_flight.set(false);
            match result {
                Ok(page) => {
                    saved.set((title, body));
                    edited.set((page.updated_at, page.updated_by.clone()));
                    patch_nav(self.nav, &page);
                    state.set(SaveState::Saved);
                }
                Err(err) => state.set(SaveState::Failed(error_text(&err))),
            }
            if *again.peek() {
                again.set(false);
                self.save();
            }
        });
    }

    /// On the way out (to another page, or off the board): sends what
    /// hasn't been saved yet. On the app's root, since this page's own
    /// tasks are cancelled as it goes.
    fn save_on_leave(self) {
        match self.deleted.try_peek() {
            Ok(deleted) if !*deleted => {}
            _ => return,
        }
        let Some((title, body)) = self.unsaved() else {
            return;
        };
        if Page::validate(&title, &body).is_err() {
            return;
        }
        let (board, page, nav) = (self.board, self.page, self.nav);
        spawn_forever(async move {
            if let Ok(page) = api::pages::save_page(board, page, title, body).await {
                patch_nav(nav, &page);
            }
        });
    }
}

/// Shows a saved page's title and time in the side panel's tree, without
/// refetching it. Quietly does nothing if the board's been left since.
fn patch_nav(nav: Signal<BoardNav>, page: &Page) {
    let mut nav = nav;
    let Ok(mut nav) = nav.try_write() else {
        return;
    };
    if let Some(summary) = nav.pages.iter_mut().find(|summary| summary.id == page.id) {
        summary.title = page.title.clone();
        summary.updated_at = page.updated_at;
    }
}

#[component]
fn PageEditor(page: Page) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let page_id = page.id;
    let space_id = page.space_id;
    let can_edit = ctx.can(Permission::Edit);
    let can_delete = ctx.can(Permission::Delete);
    let is_wiki = ctx.space(space_id).is_some_and(|space| space.kind == SpaceKind::Wiki);
    // A wiki page's [[links]], resolved against its wiki's pages, so the
    // preview shows them as the reader will.
    let links = if is_wiki {
        let nav = ctx.nav.read();
        let pages: Vec<PageSummary> = nav.pages.iter().filter(|page| page.space_id == space_id).cloned().collect();
        crate::models::wiki::link_table(&pages, |page| Route::WikiReader { id: board, page: page.id }.to_string())
    } else {
        Vec::new()
    };
    let draft = Draft {
        board,
        page: page_id,
        title: use_signal(|| page.title.clone()),
        body: use_signal(|| page.body.clone()),
        saved: use_signal(|| (page.title.clone(), page.body.clone())),
        state: use_signal(|| SaveState::Idle),
        in_flight: use_signal(|| false),
        again: use_signal(|| false),
        edits: use_signal(|| 0),
        edited: use_signal(|| (page.updated_at, page.updated_by.clone())),
        deleted: use_signal(|| false),
        nav: ctx.nav,
    };
    let (mut title, mut body) = (draft.title, draft.body);
    let mut editing = use_signal(|| false);
    let mut preview = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    use_drop(move || draft.save_on_leave());

    // Renamed from the side panel (or by someone else, seen in the panel's
    // next fetch): take the new title, unless one's being typed here. Only
    // a rename newer than what's open, so a fetch that left before this
    // page's last save can't put an old title back.
    use_effect(move || {
        let renamed = ctx.nav.read().pages.iter().find(|p| p.id == page_id).map(|p| (p.title.clone(), p.updated_at));
        let Some((renamed, at)) = renamed else {
            return;
        };
        let (mut saved, mut edited) = (draft.saved, draft.edited);
        let saved_title = saved.peek().0.clone();
        if renamed != saved_title && at > edited.peek().0 && title.peek().trim() == saved_title {
            title.set(renamed.clone());
            saved.write().0 = renamed;
            edited.write().0 = at;
        }
    });

    // A new, empty page: straight to its title.
    use_effect(move || {
        if can_edit && title.peek().is_empty() && body.peek().is_empty() {
            document::eval(&format!("document.getElementById('{TITLE_ID}')?.focus();"));
        }
    });

    // The textarea grows with what's in it.
    use_effect(move || {
        let _ = body.read();
        if editing() && !preview() {
            document::eval(GROW_JS);
        }
    });

    let mut start_editing = move || {
        if !can_edit {
            return;
        }
        editing.set(true);
        preview.set(false);
        document::eval(FOCUS_EDITOR_JS);
    };
    let mut done = move || {
        draft.save();
        editing.set(false);
        preview.set(false);
    };

    let mut add_subpage = move |parent: Uuid| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = new_page(ctx, space_id, Some(parent)).await {
                error.set(Some(format!("Couldn't add a page: {err}")));
            }
            busy.set(false);
        });
    };

    // From the side panel's tree: where this page sits, and what's in it.
    let (trail, children, below) = {
        let nav = ctx.nav.read();
        let parent = nav.pages.iter().find(|p| p.id == page_id).map_or(page.parent_id, |p| p.parent_id);
        let trail: Vec<PageSummary> = ancestors(&nav.pages, parent).into_iter().cloned().collect();
        let children: Vec<PageSummary> = nav.pages.iter().filter(|p| p.parent_id == Some(page_id)).cloned().collect();
        (trail, children, count_descendants(&nav.pages, page_id))
    };

    // Into the trash, with the pages under it; then on to the page it was
    // in. Nothing to confirm: it can be put back from there.
    let to_trash = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        let mut deleted = draft.deleted;
        deleted.set(true);
        spawn(async move {
            if let Err(err) = trash(ctx, page_id, Some(page_id)).await {
                deleted.set(false);
                error.set(Some(format!("Couldn't move this page to the trash: {err}")));
            }
            busy.set(false);
        });
    };

    // Ctrl/Cmd+S anywhere on the page saves (and keeps the browser's Save
    // dialog away).
    let shortcuts = move |event: KeyboardEvent| {
        if command(&event) && matches!(event.key(), Key::Character(c) if c.eq_ignore_ascii_case("s")) {
            event.prevent_default();
            draft.save();
        }
    };

    let current_title = title.read().clone();
    let shown_title = if current_title.trim().is_empty() { "Untitled".to_owned() } else { current_title.trim().to_owned() };
    let board_name = ctx.board.read().name.clone();
    let (edited_at, edited_by) = draft.edited.read().clone();
    let byline = match &edited_by {
        Some(user) => format!("Edited {} by {}", when_edited(&ago(edited_at)), user.display_name()),
        None => format!("Edited {}", when_edited(&ago(edited_at))),
    };
    let status = match &*draft.state.read() {
        SaveState::Idle => String::new(),
        SaveState::Saving => "Saving…".to_owned(),
        SaveState::Saved => "Saved".to_owned(),
        SaveState::Failed(err) => format!("Couldn't save: {err}"),
    };
    let failed = matches!(*draft.state.read(), SaveState::Failed(_));
    let empty = body.read().trim().is_empty();
    let source = body.read().clone();
    let mid = trail.len().saturating_sub(1);

    rsx! {
        document::Title { "{shown_title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if is_wiki {
                    Link { class: "button button-ghost button-small wk-head-button", to: Route::WikiReader { id: board, page: page_id },
                        title: "Read it as the wiki shows it",
                        Icon { paths: icon::WIKI, size: 14 }
                        span { class: "wk-head-label", "Read" }
                    }
                }
                if can_edit {
                    button {
                        class: "button button-ghost button-small wk-head-button",
                        r#type: "button",
                        title: "Add a page inside this one",
                        "aria-label": "Add subpage",
                        disabled: busy(),
                        onclick: move |_| add_subpage(page_id),
                        Icon { paths: icon::PLUS, size: 14 }
                        span { class: "wk-head-label", "Add subpage" }
                    }
                }
                Link { class: "wk-icon-button", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
                if can_delete {
                    button {
                        class: "wk-icon-button wk-delete",
                        r#type: "button",
                        title: "{trash_label(below)}",
                        "aria-label": "{trash_label(below)}",
                        disabled: busy(),
                        onclick: to_trash,
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            },
            SpaceCrumb { space: space_id }
            // On narrow screens the pages between "Pages" and the parent
            // fold into "…".
            for (i, ancestor) in trail.iter().enumerate() {
                span { key: "{ancestor.id}", class: if i < mid { "wk-crumb-step wk-crumb-mid" } else { "wk-crumb-step" },
                    if i == mid && mid > 0 {
                        span { class: "wk-crumb-more", "aria-hidden": "true",
                            span { class: "wk-sep", "›" }
                            "…"
                        }
                    }
                    span { class: "wk-sep", "aria-hidden": "true", "›" }
                    Link { class: "wk-crumb", to: Route::PageView { id: board, page: ancestor.id },
                        span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                    }
                }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{shown_title}" }
            }
        }

        div { class: "bw-scroll",
            article { class: "wk-doc", onkeydown: shortcuts,
                input {
                    id: TITLE_ID,
                    class: "wk-title",
                    r#type: "text",
                    value: "{title}",
                    placeholder: "Untitled",
                    maxlength: Page::MAX_TITLE as i64,
                    readonly: !can_edit,
                    "aria-label": "Title",
                    oninput: move |event| {
                        title.set(event.value());
                        draft.edited();
                    },
                    // Enter goes on to the body, as in Notion.
                    onkeydown: move |event| {
                        if event.key() == Key::Enter {
                            event.prevent_default();
                            start_editing();
                        }
                    },
                }
                div { class: "wk-meta",
                    span { class: "wk-byline", "{byline}" }
                    span { class: if failed { "wk-status wk-status-failed" } else { "wk-status" }, role: "status", "{status}" }
                    if !editing() && can_edit {
                        button { class: "wk-text-button", r#type: "button", onclick: move |_| start_editing(),
                            Icon { paths: icon::PENCIL, size: 14 }
                            "Edit"
                        }
                    }
                }

                if editing() {
                    div { class: "wk-toolbar", role: "toolbar", "aria-label": "Formatting",
                        for group in TOOL_GROUPS {
                            div { class: "wk-tool-group",
                                for format in group.iter().copied() {
                                    button {
                                        class: "wk-tool",
                                        r#type: "button",
                                        title: "{format.hint()}",
                                        "aria-label": "{format.label()}",
                                        disabled: preview(),
                                        // Keeps the textarea's focus and selection.
                                        onmousedown: |event| event.prevent_default(),
                                        onclick: move |_| async move { apply_format(format).await },
                                        {
                                            match format.icon() {
                                                Some(paths) => rsx! { Icon { paths, size: 16 } },
                                                None => rsx! { span { class: "wk-tool-text", "{format.text()}" } },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "wk-toolbar-end",
                            button {
                                class: if preview() { "wk-text-button wk-text-button-on" } else { "wk-text-button" },
                                r#type: "button",
                                "aria-pressed": preview(),
                                onclick: move |_| preview.toggle(),
                                Icon { paths: EYE, size: 14 }
                                "Preview"
                            }
                            button { class: "button button-primary button-small", r#type: "button", onclick: move |_| done(), "Done" }
                        }
                    }
                    if preview() {
                        div { class: "wk-body",
                            if is_wiki {
                                WikiMarkdown { source, links: links.clone(), empty: "Nothing to preview yet." }
                            } else {
                                Markdown { source, empty: "Nothing to preview yet." }
                            }
                        }
                    } else {
                        textarea {
                            id: EDITOR_ID,
                            class: "wk-editor",
                            value: "{body}",
                            placeholder: "Write in Markdown: # for a heading, - for a list, **bold**, [links](https://…)",
                            maxlength: Page::MAX_BODY as i64,
                            spellcheck: true,
                            "aria-label": "Page body, in Markdown",
                            oninput: move |event| {
                                body.set(event.value());
                                draft.edited();
                            },
                            onkeydown: move |event: KeyboardEvent| {
                                if event.key() == Key::Escape {
                                    done();
                                    return;
                                }
                                if !command(&event) {
                                    return;
                                }
                                let format = match event.key() {
                                    Key::Character(c) if c.eq_ignore_ascii_case("b") => Format::Bold,
                                    Key::Character(c) if c.eq_ignore_ascii_case("i") => Format::Italic,
                                    Key::Character(c) if c.eq_ignore_ascii_case("k") => Format::Link,
                                    _ => return,
                                };
                                event.prevent_default();
                                spawn(apply_format(format));
                            },
                        }
                    }
                } else if empty && can_edit {
                    button { class: "wk-body wk-start", r#type: "button", onclick: move |_| start_editing(),
                        "This page is empty. Click here to start writing: notes, a plan, a checklist. Markdown works."
                    }
                } else if empty {
                    p { class: "wk-body wk-start", "Nothing's been written here yet." }
                } else {
                    div { class: "wk-body",
                        if is_wiki {
                            WikiMarkdown { source, links: links.clone() }
                        } else {
                            Markdown { source }
                        }
                    }
                }

                if let Some(err) = error() {
                    p { class: "form-error", role: "alert", "{err}" }
                }

                section { class: "wk-children", "aria-label": "Pages inside",
                    if can_edit || !children.is_empty() {
                        h2 { "Pages inside" }
                    }
                    if !children.is_empty() {
                        ul { class: "wk-children-list",
                            for child in children {
                                li { key: "{child.id}",
                                    Link { class: "wk-child", to: Route::PageView { id: board, page: child.id },
                                        Icon { paths: icon::PAGE, size: 16 }
                                        span { class: if child.title.is_empty() { "wk-child-title wk-untitled" } else { "wk-child-title" },
                                            "{child.display_title()}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if can_edit {
                        button { class: "wk-text-button wk-add-inside", r#type: "button", disabled: busy(), onclick: move |_| add_subpage(page_id),
                            Icon { paths: icon::PLUS, size: 14 }
                            "Add a page inside"
                        }
                    }
                }
            }
        }
    }
}

/// Ctrl, or Cmd on a Mac.
fn command(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META)
}

/// Grows the textarea to fit, where CSS's `field-sizing` can't, keeping the
/// scroll position (setting the height to `auto` would jump it).
const GROW_JS: &str = "requestAnimationFrame(() => {
    const el = document.getElementById('wk-editor');
    if (!el || (window.CSS && CSS.supports('field-sizing', 'content'))) return;
    const box = el.closest('.bw-scroll');
    const top = box ? box.scrollTop : 0;
    const y = window.scrollY;
    el.style.height = 'auto';
    el.style.height = el.scrollHeight + 'px';
    if (box) box.scrollTop = top;
    window.scrollTo(window.scrollX, y);
});";

/// Focuses the textarea, with the cursor at the end, once it's been drawn.
const FOCUS_EDITOR_JS: &str = "let tries = 0;
(function focus() {
    const el = document.getElementById('wk-editor');
    if (el) {
        el.focus({ preventScroll: true });
        el.setSelectionRange(el.value.length, el.value.length);
    } else if (tries++ < 20) {
        requestAnimationFrame(focus);
    }
})();";

/// The textarea's text and selection (in UTF-16 units, as JS counts).
const READ_SELECTION_JS: &str = "const el = document.getElementById('wk-editor');
if (!el) return null;
return [el.value, el.selectionStart, el.selectionEnd];";

/// Replaces part of the textarea's text and selects, as `Edit` says. Goes
/// through `insertText` where it can, so Ctrl+Z undoes it; either way it
/// fires `input`, which updates the draft like typing would.
const APPLY_EDIT_JS: &str = "const [start, end, text, a, b] = await dioxus.recv();
const el = document.getElementById('wk-editor');
if (!el) return;
el.focus();
el.setSelectionRange(start, end);
let done = false;
if (text) {
    try { done = document.execCommand('insertText', false, text); } catch (_) {}
}
if (!done) {
    el.setRangeText(text, start, end);
    el.dispatchEvent(new Event('input', { bubbles: true }));
}
el.setSelectionRange(a, b);";

/// Applies a toolbar button to the textarea's selection.
async fn apply_format(format: Format) {
    let Ok(Some((text, a, b))) = document::eval(READ_SELECTION_JS).join::<Option<(String, usize, usize)>>().await else {
        return;
    };
    let start = utf16_to_byte(&text, a.min(b));
    let end = utf16_to_byte(&text, a.max(b));
    let edit = format_edit(&text, start, end, format);
    let after = edit.apply(&text);
    let args = (
        byte_to_utf16(&text, edit.start),
        byte_to_utf16(&text, edit.end),
        edit.insert,
        byte_to_utf16(&after, edit.select.0),
        byte_to_utf16(&after, edit.select.1),
    );
    let _ = document::eval(APPLY_EDIT_JS).send(args);
}

/// What the trash button says it does.
fn trash_label(below: usize) -> String {
    match below {
        0 => "Move to trash".to_owned(),
        1 => "Move to trash, with the page under it".to_owned(),
        n => format!("Move to trash, with the {n} pages under it"),
    }
}

/// The pages above the one whose parent is `parent`, top first. Bounded, in
/// case of a cycle.
fn ancestors(pages: &[PageSummary], parent: Option<Uuid>) -> Vec<&PageSummary> {
    let mut chain = Vec::new();
    let mut at = parent;
    while let Some(id) = at {
        let Some(page) = pages.iter().find(|p| p.id == id) else {
            break;
        };
        if chain.len() == pages.len() {
            break;
        }
        chain.push(page);
        at = page.parent_id;
    }
    chain.reverse();
    chain
}

/// How many pages sit somewhere under `page`: what trashing it takes along.
fn count_descendants(pages: &[PageSummary], page: Uuid) -> usize {
    let mut found: Vec<Uuid> = Vec::new();
    let mut next = vec![page];
    while let Some(id) = next.pop() {
        for child in pages.iter().filter(|p| p.parent_id == Some(id)) {
            // Each page once, so a cycle ends.
            if child.id != page && !found.contains(&child.id) {
                found.push(child.id);
                next.push(child.id);
            }
        }
    }
    found.len()
}

// ---- The formatting toolbar ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    H1,
    H2,
    Bold,
    Italic,
    Bullets,
    Checklist,
    Quote,
    Code,
    Link,
}

/// The toolbar's buttons, in groups with a gap between.
const TOOL_GROUPS: [&[Format]; 4] = [
    &[Format::H1, Format::H2],
    &[Format::Bold, Format::Italic],
    &[Format::Bullets, Format::Checklist, Format::Quote],
    &[Format::Code, Format::Link],
];

impl Format {
    fn label(self) -> &'static str {
        match self {
            Format::H1 => "Heading",
            Format::H2 => "Subheading",
            Format::Bold => "Bold",
            Format::Italic => "Italic",
            Format::Bullets => "Bulleted list",
            Format::Checklist => "Checklist",
            Format::Quote => "Quote",
            Format::Code => "Code",
            Format::Link => "Link",
        }
    }

    /// The tooltip: the label, and its shortcut if it has one.
    fn hint(self) -> String {
        match self {
            Format::Bold => "Bold (Ctrl+B)".to_owned(),
            Format::Italic => "Italic (Ctrl+I)".to_owned(),
            Format::Link => "Link (Ctrl+K)".to_owned(),
            other => other.label().to_owned(),
        }
    }

    fn icon(self) -> Option<&'static [&'static str]> {
        match self {
            Format::H1 | Format::H2 => None,
            Format::Bold => Some(BOLD),
            Format::Italic => Some(ITALIC),
            Format::Bullets => Some(icon::LIST),
            Format::Checklist => Some(CHECKLIST),
            Format::Quote => Some(QUOTE),
            Format::Code => Some(CODE),
            Format::Link => Some(LINK),
        }
    }

    /// The text on buttons without an icon.
    fn text(self) -> &'static str {
        match self {
            Format::H1 => "H1",
            Format::H2 => "H2",
            _ => "",
        }
    }
}

// Toolbar icons, on `Icon`'s 20×20 grid.
const BOLD: &[&str] = &["M6 4h4.75a3 3 0 0 1 0 6H6Z", "M6 10h5.5a3 3 0 0 1 0 6H6Z"];
const ITALIC: &[&str] = &["M9 4h6", "M5 16h6", "M12 4 8 16"];
const CHECKLIST: &[&str] = &["M3 5.5 4.5 7 7.5 4", "M3.5 12h4v4h-4Z", "M10.5 5.5h6", "M10.5 14h6"];
const QUOTE: &[&str] = &["M4.5 4.5v11", "M8.5 6.5h7", "M8.5 10h7", "M8.5 13.5h4.5"];
const CODE: &[&str] = &["M7 6 3 10l4 4", "M13 6l4 4-4 4"];
const LINK: &[&str] = &[
    "M8.5 11.5a3 3 0 0 0 4.24 0l2.5-2.5a3 3 0 0 0-4.24-4.24l-.75.75",
    "M11.5 8.5a3 3 0 0 0-4.24 0l-2.5 2.5a3 3 0 0 0 4.24 4.24l.75-.75",
];
const EYE: &[&str] = &[
    "M2 10s3-5.5 8-5.5S18 10 18 10s-3 5.5-8 5.5S2 10 2 10Z",
    "M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
];

/// A change to the body: `start..end` (byte offsets) becomes `insert`, and
/// then `select` (byte offsets in the new text) is selected.
#[derive(Debug, PartialEq)]
struct Edit {
    start: usize,
    end: usize,
    insert: String,
    select: (usize, usize),
}

impl Edit {
    fn apply(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.start], self.insert, &text[self.end..])
    }
}

/// What a toolbar button does to `text` with `start..end` selected (byte
/// offsets on character boundaries). Each one is a toggle: pressing it
/// again takes the formatting off.
fn format_edit(text: &str, start: usize, end: usize, format: Format) -> Edit {
    let end = end.min(text.len());
    let start = start.min(end);
    match format {
        Format::H1 => line_edit(text, start, end, LineKind::Heading(1)),
        Format::H2 => line_edit(text, start, end, LineKind::Heading(2)),
        Format::Bullets => line_edit(text, start, end, LineKind::Bullet),
        Format::Checklist => line_edit(text, start, end, LineKind::Task),
        Format::Quote => line_edit(text, start, end, LineKind::Quote),
        Format::Bold => wrap_edit(text, start, end, "**"),
        Format::Italic => wrap_edit(text, start, end, "_"),
        Format::Code if text[start..end].contains('\n') => fence_edit(text, start, end),
        Format::Code => wrap_edit(text, start, end, "`"),
        Format::Link => link_edit(text, start, end),
    }
}

/// Puts `mark` either side of the selection (or takes it off, if it's
/// there already). Spaces at the selection's ends stay outside, since
/// `** bold**` isn't bold.
fn wrap_edit(text: &str, start: usize, end: usize, mark: &str) -> Edit {
    let m = mark.len();
    let selected = &text[start..end];
    if text[..start].ends_with(mark) && text[end..].starts_with(mark) {
        return Edit { start: start - m, end: end + m, insert: selected.to_owned(), select: (start - m, end - m) };
    }
    if selected.len() >= 2 * m && selected.starts_with(mark) && selected.ends_with(mark) {
        let inner = &selected[m..selected.len() - m];
        return Edit { start, end, insert: inner.to_owned(), select: (start, start + inner.len()) };
    }
    let core = selected.trim();
    if core.is_empty() {
        let at = end;
        return Edit { start: at, end: at, insert: format!("{mark}{mark}"), select: (at + m, at + m) };
    }
    let s = start + (selected.len() - selected.trim_start().len());
    let e = s + core.len();
    Edit { start: s, end: e, insert: format!("{mark}{core}{mark}"), select: (s + m, s + m + core.len()) }
}

/// A link: the selection becomes its text, with the address selected to
/// type over; a selected address becomes the address instead.
fn link_edit(text: &str, start: usize, end: usize) -> Edit {
    let selected = &text[start..end];
    let core = selected.trim();
    let (s, e) = match core.is_empty() {
        true => (end, end),
        false => {
            let s = start + (selected.len() - selected.trim_start().len());
            (s, s + core.len())
        }
    };
    if core.starts_with("http://") || core.starts_with("https://") {
        let insert = format!("[link text]({core})");
        return Edit { start: s, end: e, insert, select: (s + 1, s + 1 + "link text".len()) };
    }
    let label = if core.is_empty() { "link text" } else { core };
    let insert = format!("[{label}](https://)");
    let url_at = s + 1 + label.len() + 2;
    match core.is_empty() {
        true => Edit { start: s, end: e, insert, select: (s + 1, s + 1 + label.len()) },
        false => Edit { start: s, end: e, insert, select: (url_at, url_at + "https://".len()) },
    }
}

/// The whole lines the selection touches: `start..end` of the text.
fn line_span(text: &str, start: usize, end: usize) -> (usize, usize) {
    // A selection ending just after a line break doesn't take in the next
    // line.
    let end = if end > start && text[..end].ends_with('\n') { end - 1 } else { end };
    let from = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let to = text[end..].find('\n').map_or(text.len(), |i| end + i);
    (from, to.max(from))
}

/// A fenced code block around the lines selected, or not, if they're one
/// already.
fn fence_edit(text: &str, start: usize, end: usize) -> Edit {
    let (from, to) = line_span(text, start, end);
    let block = &text[from..to];
    let lines: Vec<&str> = block.split('\n').collect();
    if lines.len() >= 2 && lines[0].trim_start().starts_with("```") && lines[lines.len() - 1].trim() == "```" {
        let inner = lines[1..lines.len() - 1].join("\n");
        let len = inner.len();
        return Edit { start: from, end: to, insert: inner, select: (from, from + len) };
    }
    let insert = format!("```\n{block}\n```");
    Edit { start: from, end: to, insert, select: (from + 4, from + 4 + block.len()) }
}

/// What a line-level button puts at the start of each line.
#[derive(Clone, Copy, PartialEq, Debug)]
enum LineKind {
    Heading(usize),
    Bullet,
    Task,
    Quote,
}

impl LineKind {
    fn prefix(self) -> String {
        match self {
            LineKind::Heading(level) => format!("{} ", "#".repeat(level)),
            LineKind::Bullet => "- ".to_owned(),
            LineKind::Task => "- [ ] ".to_owned(),
            LineKind::Quote => "> ".to_owned(),
        }
    }

    /// How much of `line` (after its indent) is this kind's prefix, if it
    /// has it.
    fn found(self, line: &str) -> Option<usize> {
        match self {
            LineKind::Heading(level) => {
                let hashes = line.len() - line.trim_start_matches('#').len();
                (hashes == level && line[hashes..].starts_with(' ')).then_some(level + 1)
            }
            LineKind::Bullet if task_prefix(line).is_some() => None,
            LineKind::Bullet => bullet_prefix(line),
            LineKind::Task => task_prefix(line),
            LineKind::Quote => line.starts_with("> ").then_some(2).or(line.starts_with('>').then_some(1)),
        }
    }

    /// The prefix another kind has that this one replaces (a heading's
    /// level, a bullet turning into a task or back), so they don't stack.
    fn replaces(self, line: &str) -> usize {
        match self {
            LineKind::Heading(_) => {
                let hashes = line.len() - line.trim_start_matches('#').len();
                if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') { hashes + 1 } else { 0 }
            }
            LineKind::Bullet | LineKind::Task => task_prefix(line).or(bullet_prefix(line)).unwrap_or(0),
            LineKind::Quote => 0,
        }
    }
}

fn bullet_prefix(line: &str) -> Option<usize> {
    (line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ")).then_some(2)
}

fn task_prefix(line: &str) -> Option<usize> {
    let rest = line.get(2..)?;
    let bullet = bullet_prefix(line).is_some();
    (bullet && (rest.starts_with("[ ] ") || rest.starts_with("[x] ") || rest.starts_with("[X] "))).then_some(6)
}

/// Adds `kind`'s prefix to each line the selection touches, or, if they
/// all have it already, takes it off. Blank lines in a multi-line
/// selection are left alone. The selection moves with the text.
fn line_edit(text: &str, start: usize, end: usize, kind: LineKind) -> Edit {
    let (from, to) = line_span(text, start, end);
    let lines: Vec<&str> = text[from..to].split('\n').collect();
    let single = lines.len() == 1;
    let touched = |line: &str| single || !line.trim().is_empty();
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let all_have = lines.iter().filter(|line| touched(line)).all(|line| kind.found(&line[indent(line)..]).is_some());

    // Per line: where it starts (old and new), its indent, and how many
    // bytes of prefix went for how many came.
    let mut changes = Vec::with_capacity(lines.len());
    let mut insert = String::with_capacity(to - from + lines.len() * 6);
    let mut old_at = from;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            insert.push('\n');
        }
        let ind = indent(line);
        let rest = &line[ind..];
        let (removed, added) = match (touched(line), all_have) {
            (false, _) => (0, String::new()),
            (true, true) => (kind.found(rest).unwrap_or(0), String::new()),
            (true, false) => (kind.replaces(rest), kind.prefix()),
        };
        changes.push((old_at, line.len(), from + insert.len(), ind, removed, added.len()));
        insert.push_str(&line[..ind]);
        insert.push_str(&added);
        insert.push_str(&rest[removed..]);
        old_at += line.len() + 1;
    }

    // Where a position ends up. At the very start of a line's text, a
    // cursor goes after a new prefix, while a selection's start stays put.
    let map = |pos: usize, after_prefix: bool| {
        let &(old, _, new, ind, removed, added) = changes
            .iter()
            .find(|(old, len, ..)| pos >= *old && pos <= old + len)
            .unwrap_or(&changes[changes.len() - 1]);
        let rel = pos - old;
        let moved = if rel < ind || (rel == ind && !after_prefix) {
            rel
        } else if rel <= ind + removed {
            ind + added
        } else {
            rel - removed + added
        };
        new + moved
    };
    let select = match start == end {
        true => (map(start, true), map(start, true)),
        false => (map(start, false), map(end, true)),
    };
    Edit { start: from, end: to, select, insert }
}

/// A JS (UTF-16) offset into `text` as a byte offset.
fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut counted = 0;
    for (i, c) in text.char_indices() {
        if counted >= units {
            return i;
        }
        counted += c.len_utf16();
    }
    text.len()
}

/// A byte offset into `text` as a JS (UTF-16) one.
fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text.get(..byte).map_or_else(|| text.encode_utf16().count(), |head| head.encode_utf16().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a button on `marked`, where `[` and `]` mark the selection (or
    /// `|` the cursor), and returns the result marked the same way.
    fn run(marked: &str, format: Format) -> String {
        let (text, start, end) = unmark(marked);
        let edit = format_edit(&text, start, end, format);
        let out = edit.apply(&text);
        let (a, b) = edit.select;
        if a == b { format!("{}|{}", &out[..a], &out[a..]) } else { format!("{}[{}]{}", &out[..a], &out[a..b], &out[b..]) }
    }

    fn unmark(marked: &str) -> (String, usize, usize) {
        if let Some(at) = marked.find('|') {
            return (marked.replacen('|', "", 1), at, at);
        }
        let start = marked.find('[').unwrap();
        let end = marked.find(']').unwrap() - 1;
        (marked.replacen('[', "", 1).replacen(']', "", 1), start, end)
    }

    #[test]
    fn bold_wraps_and_unwraps() {
        assert_eq!(run("a [word] b", Format::Bold), "a **[word]** b");
        assert_eq!(run("a **[word]** b", Format::Bold), "a [word] b");
        assert_eq!(run("a [**word**] b", Format::Bold), "a [word] b");
        assert_eq!(run("a[ word ]b", Format::Bold), "a **[word]** b");
        assert_eq!(run("a |b", Format::Bold), "a **|**b");
    }

    #[test]
    fn italic_and_inline_code_wrap() {
        assert_eq!(run("[x]", Format::Italic), "_[x]_");
        assert_eq!(run("run [cargo test]", Format::Code), "run `[cargo test]`");
        assert_eq!(run("|", Format::Code), "`|`");
    }

    #[test]
    fn code_over_lines_is_a_fenced_block() {
        assert_eq!(run("[a\nb]", Format::Code), "```\n[a\nb]\n```");
        assert_eq!(run("[```\na\nb\n```]", Format::Code), "[a\nb]");
    }

    #[test]
    fn headings_toggle_and_replace_each_other() {
        assert_eq!(run("Ti|tle", Format::H1), "# Ti|tle");
        assert_eq!(run("# Ti|tle", Format::H1), "Ti|tle");
        assert_eq!(run("# Ti|tle", Format::H2), "## Ti|tle");
        assert_eq!(run("|", Format::H2), "## |");
        assert_eq!(run("one\nt|wo\nthree", Format::H1), "one\n# t|wo\nthree");
    }

    #[test]
    fn lists_cover_every_line_selected() {
        assert_eq!(run("[a\nb]", Format::Bullets), "[- a\n- b]");
        assert_eq!(run("[- a\n- b]", Format::Bullets), "[a\nb]");
        assert_eq!(run("[a\n\nb]", Format::Bullets), "[- a\n\n- b]");
        assert_eq!(run("[- a\nb]", Format::Bullets), "[- a\n- b]");
        assert_eq!(run("  in|dented", Format::Bullets), "  - in|dented");
    }

    #[test]
    fn checklists_turn_bullets_into_tasks_and_back() {
        assert_eq!(run("- bu|y milk", Format::Checklist), "- [ ] bu|y milk");
        assert_eq!(run("- [x] bu|y milk", Format::Checklist), "bu|y milk");
        assert_eq!(run("- [ ] bu|y milk", Format::Bullets), "- bu|y milk");
        assert_eq!(run("|", Format::Checklist), "- [ ] |");
    }

    #[test]
    fn quotes_toggle() {
        assert_eq!(run("[said]", Format::Quote), "[> said]");
        assert_eq!(run("> sa|id", Format::Quote), "sa|id");
        // The cursor in the removed prefix lands at the line's start.
        assert_eq!(run(">| said", Format::Quote), "|said");
    }

    #[test]
    fn a_selection_ending_at_a_line_break_skips_the_next_line() {
        assert_eq!(run("[a\n]b", Format::Quote), "[> a\n]b");
    }

    #[test]
    fn links_select_what_to_type_next() {
        assert_eq!(run("see [docs] now", Format::Link), "see [docs]([https://]) now");
        assert_eq!(run("|", Format::Link), "[[link text]](https://)");
        assert_eq!(run("[https://x.dev]", Format::Link), "[[link text]](https://x.dev)");
    }

    #[test]
    fn offsets_convert_between_js_and_rust() {
        let text = "é😀a";
        // é is 1 UTF-16 unit and 2 bytes; 😀 is 2 units and 4 bytes.
        assert_eq!(utf16_to_byte(text, 0), 0);
        assert_eq!(utf16_to_byte(text, 1), 2);
        assert_eq!(utf16_to_byte(text, 3), 6);
        assert_eq!(utf16_to_byte(text, 4), 7);
        assert_eq!(utf16_to_byte(text, 99), 7);
        assert_eq!(byte_to_utf16(text, 6), 3);
        assert_eq!(byte_to_utf16(text, 7), 4);
    }

    #[test]
    fn non_ascii_text_formats_on_boundaries() {
        assert_eq!(run("é [😀] a", Format::Bold), "é **[😀]** a");
        assert_eq!(run("é|😀", Format::H1), "# é|😀");
    }

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: format!("p{id}"),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn breadcrumbs_run_from_the_top() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2))];
        let titles: Vec<&str> = ancestors(&pages, Some(Uuid::from_u128(3))).iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["p1", "p2", "p3"]);
        assert!(ancestors(&pages, None).is_empty());
        // A cycle stops.
        let cycle = [page(1, Some(2)), page(2, Some(1))];
        assert_eq!(ancestors(&cycle, Some(Uuid::from_u128(1))).len(), 2);
    }

    #[test]
    fn descendants_are_counted_all_the_way_down() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2)), page(4, Some(1)), page(5, None)];
        let id = Uuid::from_u128;
        assert_eq!(count_descendants(&pages, id(1)), 3);
        assert_eq!(count_descendants(&pages, id(2)), 1);
        assert_eq!(count_descendants(&pages, id(5)), 0);
        let cycle = [page(1, Some(2)), page(2, Some(1))];
        assert_eq!(count_descendants(&cycle, id(1)), 1);
    }

    #[test]
    fn the_trash_button_counts_whats_under_it() {
        assert_eq!(trash_label(0), "Move to trash");
        assert_eq!(trash_label(1), "Move to trash, with the page under it");
        assert_eq!(trash_label(4), "Move to trash, with the 4 pages under it");
    }
}
