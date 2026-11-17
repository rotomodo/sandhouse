//! `/boards/<id>/pages/<page>`: one page of a space (pages, a wiki's, a
//! study space's notes), to read and to edit, Notion style.
//! The title is always editable, and so is the body: it reads as rendered
//! Markdown, and clicking any of it types there (the live editor,
//! `components::editor`, with `/` commands, a + on each block and a
//! formatting menu on right-click).
//!
//! The page is a document on the device (`device_docs`, `PAGE`), so it
//! opens and can be edited with no connection in the apps. Everyone with
//! the page open edits it together: typing becomes small edits of it
//! (`shared_text`, `models::collab`) that go to the server with the board's
//! next push and merge with everyone else's, so nobody's typing is lost or
//! saved over. Others' edits come in with the board's pulls and show as
//! soon as you're not typing in the block they're in. The title, icon and
//! template mark are the document's too, written there as they change.
//! Every stretch of editing is kept in the page's history (`history.rs`).
//!
//! Viewers read it only, kept up to date the same way.
//!
//! A wiki's pages open here too, for those who can edit the wiki (see
//! `wiki.rs`); viewers get the wiki's reader instead.

use std::{future::Future, pin::Pin};

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader, new_page,
    page_actions::trash,
    pages_space::when_edited,
    space::{SpaceIcon, space_route},
    templates::template_source,
    trash::TrashedView,
    use_board,
    wiki::is_home,
};
use crate::components::editor::shared_text::{Hooks, use_shared_text};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownLink, EmojiPicker, ErrorLine, Loading, NotHere, PageIcon, PdfButton,
        PdfMenuItem, PopoverDialog, PublicButton, ago, board_page_pdf,
        editor::LiveEditor,
        fit_to_text,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        pictures::{PictureTarget, use_pictures},
        popover,
    },
    device_docs::use_doc,
    keyed,
    pages::public_wiki::{ReadAt, SearchPlace, WikiSearch},
    sleep,
};
use models::{
    board::Permission,
    collab::DocOf,
    item::{ItemKind, ItemRef},
    page::{PAGE, Page, PageFile, PageSummary},
    sync::DocMeta,
};

/// How long after the last keystroke in the title it's written: a whole
/// write of the page, so it waits for a pause.
const TITLE_MS: u32 = 500;

/// The title's input, and the body's editor.
const TITLE_ID: &str = "wk-title";
const BODY_ID: &str = "wk-body";
/// Where the page's icon is picked.
const ICON_DIALOG: &str = "page-icon-dialog";

#[component]
pub fn PageView(id: Uuid, page: Uuid) -> Element {
    let found = use_doc::<PageFile>(id, page, &PAGE);
    match found {
        None => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            Loading {}
        },
        // Keyed, so moving to another page starts fresh.
        Some(Ok((meta, file))) if meta.trashed_at.is_some() => keyed(rsx! {
            TrashedView { key: "{page}-trashed", meta, file }
        }),
        Some(Ok((meta, file))) => keyed(rsx! {
            PageEditor { key: "{page}", meta, file }
        }),
        Some(Err(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            div { class: "bw-scroll",
                NotHere { icon: icon::PAGE, noun: "page", back: Route::BoardPage { id },
                    hint: "It may have been deleted for good, along with the page or space it was in.",
                }
            }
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
                SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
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

/// The page as you're editing it: `meta` and `file` are the device's copy,
/// as it is now. Its body is edited together (`SharedText`); its title is
/// written to the document once typing in it pauses.
#[component]
fn PageEditor(meta: DocMeta, file: PageFile) -> Element {
    let ctx = use_board();
    let docs = ctx.docs;
    let board = ctx.id();
    let page_id = meta.id;
    let space_id = meta.space;
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let can_delete = ctx.can_in(space_id, Permission::Delete);
    let space = ctx.space(space_id);
    let is_wiki = space.as_ref().is_some_and(|space| space.kind.reads_as_wiki());
    let is_public_wiki = is_wiki && space.as_ref().is_some_and(|space| space.is_public);
    // A wiki page's [[links]], resolved against its wiki's pages, so the
    // preview shows them as the reader will.
    // The wiki's home page has a search box atop it, as in the reader.
    let (links, home) = if is_wiki {
        let pages: Vec<PageSummary> =
            ctx.pages.read().iter().filter(|page| page.space_id == space_id && !page.folder).cloned().collect();
        let links = models::wiki::link_table(&pages, |page| Route::WikiReader { id: board, page: page.id }.to_string());
        (links, is_home(space.as_ref(), &pages, page_id))
    } else {
        (Vec::new(), false)
    };
    let text = use_shared_text(board, Some(DocOf::Page(page_id)), &file.body, Hooks::default());
    // The title as typed, and as last written to the document.
    let mut title = use_signal(|| file.title.clone());
    let mut written = use_signal(|| file.title.clone());
    let mut title_edits = use_signal(|| 0u64);
    let title_error = use_signal(|| None::<String>);
    // Someone else's title, if this one's untouched.
    let theirs = file.title.clone();
    use_effect(use_reactive!(|theirs| {
        if title.peek().trim() == written.peek().as_str() && *written.peek() != theirs {
            title.set(theirs.clone());
            written.set(theirs);
        }
    }));
    // Writes the title, if it's changed.
    let save_title = move || {
        let (mut written, mut title_error) = (written, title_error);
        let Ok(next) = title.try_peek().map(|title| title.trim().to_owned()) else { return };
        if written.try_peek().is_ok_and(|written| *written == next) {
            return;
        }
        let done = docs.change::<PageFile, _>(board, page_id, |page| page.title = next.clone());
        if let Ok(mut written) = written.try_write() {
            *written = next;
        }
        if let Ok(mut error) = title_error.try_write() {
            *error = done.err();
        }
    };
    // The title box fits its title as it changes, typed here or by others.
    use_effect(move || {
        title.read();
        fit_to_text(TITLE_ID);
    });
    // Its links to other things, looked up as its readers see them, and
    // made with `/link`.
    let item_links = use_link_source(board, ItemRef::new(ItemKind::Page, page_id), false);
    use_links_in(item_links, text.shown.read().clone());
    // Where `/image` keeps its pictures.
    use_pictures(PictureTarget::Page { board, page: page_id });
    // What `/template` offers: the board's templates.
    let templates = template_source(ctx, space_id, page_id);
    use_context_provider(|| templates);
    // Bumped by Enter in the title, to go on to the body.
    let mut to_body = use_signal(|| 0u64);
    let mut error = use_signal(|| None::<String>);
    let emoji = file.emoji.clone();

    use_drop(save_title);

    // A new icon (or none), here and in the side panel at once.
    let pick_emoji = move |picked: Option<String>| {
        popover::hide(ICON_DIALOG);
        if let Err(err) = docs.change::<PageFile, _>(board, page_id, |page| page.emoji = picked) {
            error.set(Some(format!("Couldn't change the icon: {err}")));
        }
    };

    // Once the title box is there: fitted to its title, and on a new, empty
    // page, focused, to go straight to the title.
    let title_mounted = move |event: MountedEvent| async move {
        fit_to_text(TITLE_ID);
        if can_edit && title.peek().is_empty() && text.shown.peek().is_empty() {
            let _ = event.set_focus(true).await;
        }
    };

    let mut add_subpage = move |parent: Uuid| {
        error.set(None);
        if let Err(err) = new_page(ctx, space_id, Some(parent)) {
            error.set(Some(format!("Couldn't add a page: {err}")));
        }
    };

    // From the side panel's tree: where this page sits, and what's in it.
    let (trail, children) = {
        let pages = ctx.pages.read();
        let trail: Vec<PageSummary> = ancestors(&pages, meta.parent).into_iter().cloned().collect();
        let children: Vec<PageSummary> = pages.iter().filter(|p| p.parent_id == Some(page_id)).cloned().collect();
        (trail, children)
    };

    // Into the trash, with the pages under it; then on to the page it was
    // in. Nothing to confirm: it can be put back from there.
    let to_trash = move |()| trash(ctx, page_id, Some(page_id));

    // Ctrl/Cmd+S anywhere on the page writes the title now (the body's
    // written as it's typed), and keeps the browser's Save dialog away.
    let shortcuts = move |event: KeyboardEvent| {
        if command(&event) && matches!(event.key(), Key::Character(c) if c.eq_ignore_ascii_case("s")) {
            event.prevent_default();
            save_title();
        }
    };

    let current_title = title.read().clone();
    let shown_title =
        if current_title.trim().is_empty() { "Untitled".to_owned() } else { current_title.trim().to_owned() };
    let board_name = ctx.board.read().name.clone();
    let byline = match meta.updated_by.and_then(|user| ctx.member_name(user)) {
        Some(by) => format!("Edited {} by {by}", when_edited(&ago(meta.updated_at))),
        None => format!("Edited {}", when_edited(&ago(meta.updated_at))),
    };
    let problem = title_error().or_else(|| text.error.read().clone());
    let status = docs.status(board, page_id);
    let failed = problem.is_some() || status == crate::device_docs::SaveStatus::NotSent;
    let status = status.line(problem.as_deref(), can_edit);
    let source = text.shown.read().clone();
    let mid = trail.len().saturating_sub(1);

    // What's typed reaches the server before it's exported: the body's
    // block being edited is left (which writes its Markdown back), the
    // title's written, and then it waits for the board's push.
    let flush_draft = Callback::new(move |_| {
        Box::pin(async move {
            document::eval("document.activeElement?.blur?.();");
            sleep(150).await;
            save_title();
            // Sends take well under a second; don't hold the export forever.
            docs.until_sent(board, page_id, 10_000).await;
        }) as Pin<Box<dyn Future<Output = ()>>>
    });

    rsx! {
        document::Title { "{shown_title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if home {
                    WikiSearch { space: space_id, at: ReadAt::Board(board), place: SearchPlace::Head }
                }
                // A public wiki's page: how anyone with the link (and search
                // engines) reads it, in a new tab so the editing stays put;
                // in the apps, its link to copy.
                if is_public_wiki {
                    PublicButton { route: Route::PublicWikiPage { space: space_id, page: page_id } }
                }
                if can_edit {
                    button {
                        class: "button button-ghost button-small wk-head-button",
                        r#type: "button",
                        title: "Add a page inside this one",
                        "aria-label": "Add subpage",
                        onclick: move |_| add_subpage(page_id),
                        Icon { paths: icon::PLUS, size: 14 }
                        span { class: "wk-head-label", "Add subpage" }
                    }
                }
                // Export, history and trash: icons, folded into "⋯" on
                // phones (`wk-wide`, `wk-narrow`).
                PdfButton {
                    class: "wk-icon-button wk-wide",
                    href: board_page_pdf(board, page_id),
                    title: shown_title.clone(),
                    onerror: move |err| error.set(Some(err)),
                    before: Some(flush_draft),
                }
                Link { class: "wk-icon-button wk-wide", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
                if can_delete {
                    button {
                        class: "wk-icon-button wk-delete wk-wide",
                        r#type: "button",
                        title: "Move to trash",
                        "aria-label": "Move to trash",
                        onclick: move |_| to_trash(()),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
                Dropdown {
                    id: "page-more-{page_id}",
                    class: "wk-icon-button wk-narrow",
                    label: "More",
                    align_end: true,
                    trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                    PdfMenuItem {
                        href: board_page_pdf(board, page_id),
                        title: shown_title.clone(),
                        onerror: move |err| error.set(Some(err)),
                        before: Some(flush_draft),
                    }
                    DropdownLink { to: Route::History { id: board, page: page_id },
                        Icon { paths: icon::HISTORY, size: 16 }
                        "History"
                    }
                    if can_delete {
                        DropdownAction { danger: true, onclick: move |_| to_trash(()),
                            Icon { paths: icon::TRASH, size: 16 }
                            "Move to trash"
                        }
                    }
                }
            },
            // On phones only the way back; "Parent", under the page, leads
            // up (wiki.css).
            span { class: "wk-path",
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
                        Link { class: "wk-crumb", to: up_to(board, ancestor),
                            if ancestor.folder {
                                Icon { paths: icon::FOLDER, size: 14 }
                            }
                            if let Some(emoji) = &ancestor.emoji {
                                span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                            }
                            span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                        }
                    }
                }
                span { class: "wk-sep", "aria-hidden": "true", "›" }
                span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                    if let Some(emoji) = &emoji {
                        span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                    }
                    span { class: "wk-crumb-label", "{shown_title}" }
                }
            }
        }

        div { class: "bw-scroll",
            article { class: "wk-doc", onkeydown: shortcuts,
                if home {
                    WikiSearch { space: space_id, at: ReadAt::Board(board), place: SearchPlace::Top }
                }
                // Its icon, Notion style: big above the title, to click and
                // change; without one, "Add icon" shows on hover.
                match (emoji.clone(), can_edit) {
                    (Some(emoji), true) => rsx! {
                        button {
                            class: "wk-emoji",
                            r#type: "button",
                            title: "Change icon",
                            "aria-label": "Change icon",
                            "popovertarget": ICON_DIALOG,
                            "{emoji}"
                        }
                    },
                    (Some(emoji), false) => rsx! {
                        div { class: "wk-emoji wk-emoji-static", "aria-hidden": "true", "{emoji}" }
                    },
                    (None, true) => rsx! {
                        div { class: "wk-icon-row",
                            button { class: "wk-text-button wk-add-icon", r#type: "button", "popovertarget": ICON_DIALOG,
                                Icon { paths: icon::SMILE, size: 14 }
                                "Add icon"
                            }
                        }
                    },
                    (None, false) => rsx! {},
                }
                if can_edit {
                    PopoverDialog { id: ICON_DIALOG, class: "space-dialog", title: "Page icon",
                        div { class: "form space-form",
                            EmojiPicker { current: emoji.clone(), reset: "Remove icon", onpick: pick_emoji }
                        }
                    }
                }
                // A textarea, so a long title wraps onto more lines instead
                // of running off the side; one line of text all the same.
                textarea {
                    id: TITLE_ID,
                    class: "wk-title",
                    rows: "1",
                    value: "{title}",
                    placeholder: "Untitled",
                    maxlength: Page::MAX_TITLE as i64,
                    readonly: !can_edit,
                    "aria-label": "Title",
                    onmounted: title_mounted,
                    oninput: move |event| {
                        // No line breaks in a title, even pasted ones.
                        title.set(event.value().replace(['\r', '\n'], " "));
                        title_edits += 1;
                        let seen = *title_edits.peek();
                        spawn(async move {
                            sleep(TITLE_MS).await;
                            if *title_edits.peek() == seen {
                                save_title();
                            }
                        });
                    },
                    onblur: move |_| save_title(),
                    // Enter goes on to the body, as in Notion.
                    onkeydown: move |event| {
                        if event.key() == Key::Named(NamedKey::Enter) && can_edit {
                            event.prevent_default();
                            to_body += 1;
                        }
                    },
                }
                div { class: "wk-meta",
                    if file.template {
                        span { class: "wk-template-badge",
                            title: "New pages can be made from this one: its space's or a page's ⋯ menu, New page from template",
                            Icon { paths: icon::TEMPLATE, size: 12 }
                            "Template"
                        }
                    }
                    span { class: "wk-byline", "{byline}" }
                    span { class: if failed { "wk-status wk-status-failed" } else { "wk-status" }, role: "status", "{status}" }
                }

                div { class: "wk-body",
                    LiveEditor {
                        id: BODY_ID,
                        source,
                        // The editor from the start, read only until its
                        // document's open, so the text never changes look.
                        editable: can_edit,
                        wiki_links: is_wiki.then(|| links.clone()),
                        empty: "Nothing's been written here yet.",
                        start: to_body,
                        shared: text,
                    }
                }

                ErrorLine { error: error() }

                section { class: "wk-children", "aria-label": "Pages inside",
                    if can_edit || !children.is_empty() {
                        h2 { "Pages inside" }
                    }
                    if !children.is_empty() {
                        ul { class: "wk-children-list",
                            for child in children {
                                li { key: "{child.id}",
                                    Link { class: "wk-child", to: Route::PageView { id: board, page: child.id },
                                        PageIcon { emoji: child.emoji.clone() }
                                        span { class: if child.title.is_empty() { "wk-child-title wk-untitled" } else { "wk-child-title" },
                                            "{child.display_title()}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if can_edit {
                        button { class: "wk-text-button wk-add-inside", r#type: "button", onclick: move |_| add_subpage(page_id),
                            Icon { paths: icon::PLUS, size: 14 }
                            "Add a page inside"
                        }
                    }
                }
                if let Some(parent) = trail.last() {
                    section { class: "wk-children wk-parent", "aria-label": "Parent",
                        h2 { "Parent" }
                        Link { class: "wk-child", to: up_to(board, parent),
                            if parent.folder {
                                Icon { paths: icon::FOLDER, size: 16 }
                            } else {
                                PageIcon { emoji: parent.emoji.clone() }
                            }
                            span { class: if parent.title.is_empty() { "wk-child-title wk-untitled" } else { "wk-child-title" },
                                "{parent.display_title()}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Where a page's breadcrumb or "Parent" goes for `up`, a page or folder
/// above it: the page, or the folder in its space.
fn up_to(board: Uuid, up: &PageSummary) -> Route {
    if up.folder {
        Route::SpacePage { id: board, space: up.space_id, folder: Some(up.id), layout: String::new() }
    } else {
        Route::PageView { id: board, page: up.id }
    }
}

/// Ctrl, or Cmd on a Mac.
fn command(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META)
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

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: format!("p{id}"),
            emoji: None,
            is_template: false,
            updated_at: Utc::now(),
            folder: false,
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
}
