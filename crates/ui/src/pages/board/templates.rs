//! Page templates: any page can be one (its ⋯ menu's "Use as template",
//! `Page::is_template`), and "New page from template…" (a page's ⋯ menu,
//! for a page inside it; a space's, for one at its top) opens
//! `TemplateDialog` to pick which. The new page is a copy of the template
//! and the pages under it, its placeholders filled in
//! (`models::page::TemplateFill`, at the maker's local time), and opens.
//! The templates listed are those in the side panel's tree: every page
//! marked as one that the viewer can see, on the whole board, the space
//! it's going in first. `/template` in the editor offers the same list
//! (`template_source`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, use_board};
use models::{
    board::BoardNav,
    page::{PageSummary, display_title},
    space::Space,
    user::PublicUser,
};
use crate::{
    Route,
    components::{
        ErrorLine, PageIcon, PopoverDialog,
        editor::templates::{TemplateChoice, TemplateSource, local_now},
        popover,
    },
    error_text, keyed,
    shell::use_me,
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

/// The templates `nav` shows, grouped by space: `first`'s, then the
/// others' in the side panel's order. Each space with its templates in
/// tree order.
fn by_space(nav: &BoardNav, first: Uuid) -> Vec<(Space, Vec<PageSummary>)> {
    let mut groups: Vec<(Space, Vec<PageSummary>)> = nav
        .spaces
        .iter()
        .filter_map(|space| {
            let templates: Vec<PageSummary> =
                nav.pages.iter().filter(|page| page.is_template && page.space_id == space.id).cloned().collect();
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
        by_space(&ctx.nav.read(), space)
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
    TemplateSource { board: ctx.id(), choices, me }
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
    let groups = by_space(&ctx.nav.read(), target.space);
    let mut make = move |template: Uuid| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            match create(ctx, template, target).await {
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

/// Makes the page and opens it.
async fn create(ctx: BoardCtx, template: Uuid, target: TemplateFor) -> Result<(), String> {
    let board = ctx.id();
    let at = local_now().await;
    let page = api::pages::create_page_from_template(board, template, target.space, target.parent, Some(at))
        .await
        .map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    navigator().push(Route::PageView { id: board, page });
    Ok(())
}
