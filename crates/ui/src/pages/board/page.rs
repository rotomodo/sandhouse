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
    page_trail::{PageTrail, ancestors, edited_byline},
    space::{SpaceIcon, space_route},
    space_dialog::IconFor,
    templates::template_source,
    trash::TrashedView,
    use_board,
    wiki::is_home,
};
use crate::components::editor::shared_text::{Hooks, use_shared_text};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownLink, ErrorLine, IconButton, Loading, NotHere, PageIcon, PdfButton,
        PdfMenuItem, PublicButton, board_page_pdf,
        editor::LiveEditor,
        fit_to_text,
        icon::{self, Icon},
        is_urgent,
        item_links::{use_link_source, use_links_in},
        pictures::{PictureTarget, use_pictures},
        use_settled,
    },
    device_docs::{SaveLine, use_doc},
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

/// What `PdfButton` waits on before exporting: what's typed, sent.
type Flush = Callback<(), Pin<Box<dyn Future<Output = ()>>>>;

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
    let can_delete = ctx.can_bin(&meta);
    let space = ctx.space(space_id);
    let is_wiki = space.as_ref().is_some_and(|space| space.kind.reads_as_wiki());
    let is_public_wiki = is_wiki && space.as_ref().is_some_and(|space| space.is_public);
    // A wiki page's [[links]], resolved against its wiki's pages, so the
    // preview shows them as the reader will; and whether it's the wiki's
    // home page, which has a search box atop it, as in the reader. Worked
    // out when the board's pages change, not with each key typed.
    let wiki = use_memo(use_reactive!(|space_id| {
        let Some(space) = ctx.space(space_id).filter(|space| space.kind.reads_as_wiki()) else {
            return (None, false);
        };
        let pages: Vec<PageSummary> =
            ctx.pages.read().iter().filter(|page| page.space_id == space_id && !page.folder).cloned().collect();
        let links = models::wiki::link_table(&pages, |page| Route::WikiReader { id: board, page: page.id }.to_string());
        (Some(links), is_home(Some(&space), &pages, page_id))
    }));
    let home = wiki.read().1;
    // From the side panel's tree: where this page sits, and what's in it.
    let parent = meta.parent;
    let trail = use_memo(use_reactive!(|parent| {
        let pages = ctx.pages.read();
        ancestors(&pages, parent).into_iter().cloned().collect::<Vec<PageSummary>>()
    }));
    let inside = use_memo(move || {
        ctx.pages.read().iter().filter(|page| page.parent_id == Some(page_id)).cloned().collect::<Vec<PageSummary>>()
    });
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
    let error = use_signal(|| None::<String>);
    let emoji = file.emoji.clone();

    use_drop(save_title);

    // Its icon, in the board's icon dialog as its ⋯ menu opens it: changed
    // here and in the side panel at once.
    let change_icon = move |_| {
        let found = ctx.pages.peek().iter().find(|page| page.id == page_id).cloned();
        if let Some(page) = found {
            ctx.icon.open(IconFor::Page(page));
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
    let editor = meta.updated_by.and_then(|user| ctx.member_name(user));
    let byline = edited_byline(meta.updated_at, editor.as_deref());
    let problem = title_error().or_else(|| text.error.read().clone());
    let line = SaveLine { status: docs.status(board, page_id), error: problem, can_edit };
    let failed = is_urgent(&line);
    // Typing flips it between "Saving…" and "Saved": it shows once it holds.
    let status = use_settled(line, failed).map(|line| line.text()).unwrap_or_default();
    let source = text.shown.read().clone();

    // What's typed reaches the server before it's exported: the body's
    // block being edited is left (which writes its Markdown back), the
    // title's written, and then it waits for the board's push.
    let flush_draft = use_callback(move |()| {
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
                PageHeadActions {
                    page: page_id,
                    space: space_id,
                    title: shown_title.clone(),
                    home,
                    public: is_public_wiki,
                    can_edit,
                    can_delete,
                    flush_draft,
                    error,
                }
            },
            PageTrail {
                space: space_id,
                trail: trail(),
                here: shown_title.clone(),
                emoji: emoji.clone(),
                route_for: move |up: PageSummary| up_to(board, &up),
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
                            onclick: change_icon,
                            "{emoji}"
                        }
                    },
                    (Some(emoji), false) => rsx! {
                        div { class: "wk-emoji wk-emoji-static", "aria-hidden": "true", "{emoji}" }
                    },
                    (None, true) => rsx! {
                        div { class: "wk-icon-row",
                            button { class: "wk-text-button wk-add-icon", r#type: "button", onclick: change_icon,
                                Icon { paths: icon::SMILE, size: 14 }
                                "Add icon"
                            }
                        }
                    },
                    (None, false) => rsx! {},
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
                        wiki_links: wiki.read().0.clone(),
                        empty: "Nothing's been written here yet.",
                        start: to_body,
                        shared: text,
                    }
                }

                ErrorLine { error: error() }

                PageChildren { page: page_id, space: space_id, inside, trail, can_edit, error }
            }
        }
    }
}

/// The page's buttons in the header: the wiki's search on its home page,
/// a public wiki's page as anyone reads it (in a new tab, so the editing
/// stays put; in the apps, its link to copy), Add subpage, and export,
/// history and the trash: icons, folded into "⋯" on phones (`wk-wide`,
/// `wk-narrow`). What goes wrong shows in `error`.
#[component]
fn PageHeadActions(
    page: Uuid,
    space: Uuid,
    /// Its title as shown, for the PDF's name.
    title: String,
    home: bool,
    public: bool,
    can_edit: bool,
    can_delete: bool,
    flush_draft: Flush,
    error: Signal<Option<String>>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    // Into the trash, with the pages under it; then on to the page it was
    // in. Nothing to confirm: it can be put back from there.
    let to_trash = move || trash(ctx, page, Some(page));
    rsx! {
        if home {
            WikiSearch { space, at: ReadAt::Board(board), place: SearchPlace::Head }
        }
        if public {
            PublicButton { route: Route::PublicWikiPage { space, page } }
        }
        if can_edit {
            button {
                class: "button button-ghost button-small wk-head-button",
                r#type: "button",
                title: "Add a page inside this one",
                "aria-label": "Add subpage",
                onclick: move |_| error.set(new_page(ctx, space, Some(page)).err()),
                Icon { paths: icon::PLUS, size: 14 }
                span { class: "wk-head-label", "Add subpage" }
            }
        }
        PdfButton {
            class: "wk-icon-button wk-wide",
            href: board_page_pdf(board, page),
            title: title.clone(),
            onerror: move |err| error.set(Some(err)),
            before: Some(flush_draft),
        }
        Link { class: "wk-icon-button wk-wide", to: Route::History { id: board, page },
            title: "History",
            "aria-label": "History",
            Icon { paths: icon::HISTORY, size: 16 }
        }
        if can_delete {
            IconButton { class: "wk-icon-button wk-delete wk-wide", label: "Move to trash", icon: icon::TRASH, onclick: move |_| to_trash() }
        }
        Dropdown {
            id: "page-more-{page}",
            class: "wk-icon-button wk-narrow",
            label: "More",
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            PdfMenuItem {
                href: board_page_pdf(board, page),
                title: title.clone(),
                onerror: move |err| error.set(Some(err)),
                before: Some(flush_draft),
            }
            DropdownLink { to: Route::History { id: board, page }, icon: icon::HISTORY, label: "History" }
            if can_delete {
                DropdownAction { danger: true, onclick: move |_| to_trash(), icon: icon::TRASH, label: "Move to trash" }
            }
        }
    }
}

/// Under the page: the pages inside it (and, for those who can edit,
/// adding one), and on phones the page or folder it's in ("Parent",
/// wiki.css). Drawn again only when those change, not as the title's
/// typed.
#[component]
fn PageChildren(
    page: Uuid,
    space: Uuid,
    inside: Memo<Vec<PageSummary>>,
    trail: Memo<Vec<PageSummary>>,
    can_edit: bool,
    error: Signal<Option<String>>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let children = inside();
    let parent = trail.read().last().cloned();
    rsx! {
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
                button {
                    class: "wk-text-button wk-add-inside",
                    r#type: "button",
                    onclick: move |_| error.set(new_page(ctx, space, Some(page)).err()),
                    Icon { paths: icon::PLUS, size: 14 }
                    "Add a page inside"
                }
            }
        }
        if let Some(parent) = parent {
            section { class: "wk-children wk-parent", "aria-label": "Parent",
                h2 { "Parent" }
                Link { class: "wk-child", to: up_to(board, &parent),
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
