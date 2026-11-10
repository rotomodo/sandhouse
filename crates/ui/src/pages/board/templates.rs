//! Page templates: any page can be one (its ⋯ menu's "Use as template",
//! `Page::is_template`), and "New page from template…" (a page's ⋯ menu,
//! for a page inside it; a space's, for one at its top) opens
//! `TemplateDialog` to pick which. The new page is a copy of the template
//! and the pages under it, its placeholders filled in
//! (`models::page::TemplateFill`, at the maker's local time), made on this
//! device (`device_docs`) as any new page is, and opens.
//! The templates listed are those in the side panel's tree: every page
//! marked as one that the viewer can see, on the whole board, the space
//! it's going in first. `/template` in the editor offers the same list
//! (`template_source`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, dnd::is_ancestor, pages_space::tree_rows, use_board};
use crate::{
    Route,
    components::{
        ErrorLine, PageIcon, PopoverDialog,
        editor::templates::{TemplateChoice, TemplateSource, local_now},
        popover,
    },
    keyed,
    shell::use_me,
};
use models::{
    page::{PAGE, Page, PageFile, PageSummary, TemplateFill, display_title},
    space::Space,
    user::PublicUser,
};

const DIALOG: &str = "template-dialog";

/// Where a page made from a template goes: `space`, under `parent` if
/// given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TemplateFor {
    pub space: Uuid,
    pub parent: Option<Uuid>,
}

/// Opens `TemplateDialog`, for a new page in `space` (under `parent`).
pub(super) fn open(ctx: BoardCtx, space: Uuid, parent: Option<Uuid>) {
    let mut template = ctx.template;
    let opened = template.peek().0 + 1;
    template.set((opened, Some(TemplateFor { space, parent })));
    popover::show(DIALOG);
}

/// The board's templates, grouped by space: `first`'s, then the others'
/// in the side panel's order. Each space with its templates in tree order.
fn by_space(ctx: BoardCtx, first: Uuid) -> Vec<(Space, Vec<PageSummary>)> {
    let pages = ctx.pages.read();
    let mut groups: Vec<(Space, Vec<PageSummary>)> = ctx
        .nav
        .read()
        .spaces
        .iter()
        .filter_map(|space| {
            let templates: Vec<PageSummary> =
                pages.iter().filter(|page| page.is_template && page.space_id == space.id).cloned().collect();
            (!templates.is_empty()).then(|| (space.clone(), templates))
        })
        .collect();
    groups.sort_by_key(|(space, _)| space.id != first);
    groups
}

/// What `/template` offers in a page of `space`: the board's templates,
/// that space's first, but `page` itself.
pub(super) fn template_source(ctx: BoardCtx, space: Uuid, page: Uuid) -> TemplateSource {
    let choices = use_memo(move || {
        by_space(ctx, space)
            .into_iter()
            .flat_map(|(space, templates)| {
                templates.into_iter().filter(|template| template.id != page).map(move |template| TemplateChoice {
                    id: template.id,
                    title: template.title,
                    emoji: template.emoji,
                    space: space.title.clone(),
                })
            })
            .collect()
    });
    let name = use_me().map(|me| PublicUser::from(me).display_name().to_owned()).unwrap_or_default();
    let me = use_memo(move || name.clone());
    TemplateSource { board: ctx.id(), docs: ctx.docs, choices, me }
}

/// One per board: the templates to make a new page from.
#[component]
pub(super) fn TemplateDialog() -> Element {
    let ctx = use_board();
    let (opened, target) = *ctx.template.read();
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog template-dialog", title: "New page from template",
            if let Some(target) = target {
                {keyed(rsx! { TemplateList { key: "{opened}", target } })}
            }
        }
    }
}

#[component]
fn TemplateList(target: TemplateFor) -> Element {
    let ctx = use_board();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let groups = by_space(ctx, target.space);
    let name = use_me().map(|me| PublicUser::from(me).display_name().to_owned()).unwrap_or_else(|| "someone".into());
    let me = use_signal(|| name);
    let mut make = move |template: Uuid| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let me = me.peek().clone();
        spawn(async move {
            match create(ctx, template, target, &me).await {
                Ok(()) => popover::hide(DIALOG),
                Err(err) => error.set(Some(format!("Couldn't make the page: {err}"))),
            }
            busy.set(false);
        });
    };
    rsx! {
        div { class: "form template-list",
            if groups.is_empty() {
                p { class: "template-empty",
                    "No templates yet. Mark any page as a template from its ⋯ menu, then make new pages from it here."
                }
            }
            for (space, templates) in groups {
                section { key: "{space.id}", class: "template-group",
                    h3 { class: "template-space", "{space.title}" }
                    ul {
                        for template in templates {
                            li { key: "{template.id}",
                                button {
                                    class: "template-choice",
                                    r#type: "button",
                                    disabled: busy(),
                                    onclick: move |_| make(template.id),
                                    PageIcon { emoji: template.emoji.clone(), size: 16 }
                                    span { "{display_title(&template.title)}" }
                                }
                            }
                        }
                    }
                }
            }
            p { class: "template-hint",
                "Templates fill in "
                code { "{{{{date}}}}" }
                ", "
                code { "{{{{time}}}}" }
                " and "
                code { "{{{{me}}}}" }
                " as the new page is made."
            }
            ErrorLine { error: error() }
        }
    }
}

/// Makes the page, with copies of the pages under the template, each
/// title and body with its placeholders filled in (and cut to fit), and
/// opens it. The copies aren't templates.
async fn create(ctx: BoardCtx, template: Uuid, target: TemplateFor, me: &str) -> Result<(), String> {
    let board = ctx.id();
    let fill = TemplateFill::at(local_now().await, me);
    // The template, then the pages under it, parents first.
    let tree: Vec<(Uuid, Option<Uuid>)> = {
        let pages = ctx.pages.peek();
        let mine: Vec<PageSummary> = pages
            .iter()
            .filter(|page| !page.folder && (page.id == template || is_ancestor(&pages, template, page.id)))
            .cloned()
            .collect();
        let rows = tree_rows(&mine);
        let rest = rows.iter().filter(|(page, _)| page.id != template).map(|(page, _)| (page.id, page.parent_id));
        std::iter::once((template, None)).chain(rest).collect()
    };
    let mut made: Vec<(Uuid, Uuid)> = Vec::with_capacity(tree.len());
    for (old, parent) in tree {
        if !ctx.docs.fetch(board, old).await {
            return Err("the template isn't on this device, and the server can't be reached".to_owned());
        }
        let value = ctx.docs.peek_value(board, old).ok_or("that template is gone")?;
        let mut file: PageFile = serde_json::from_value(value).map_err(|err| err.to_string())?;
        file.title = fill.title(&file.title);
        file.body = fill.fill(&file.body).chars().take(Page::MAX_BODY).collect();
        file.template = false;
        let under = match made.first() {
            None => target.parent,
            Some(_) => made.iter().find(|(was, _)| Some(*was) == parent).map(|(_, copy)| *copy),
        };
        let value = serde_json::to_value(file).map_err(|err| err.to_string())?;
        made.push((old, ctx.docs.create(board, target.space, under, &PAGE, &value)?));
    }
    if let Some((_, page)) = made.first() {
        navigator().push(Route::PageView { id: board, page: *page });
    }
    Ok(())
}
