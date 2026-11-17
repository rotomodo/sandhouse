//! `/boards/<id>/settings?tab=…`: the board's settings, in tabs down the
//! side (a row along the top on phones). Each tab shows only for those
//! whose role has something to do in it (`Tab::visible`), and the page
//! only for those with any (`Access::sees_settings`):
//!
//! - General (`general.rs`): the board's name and description, and what
//!   the overview shows.
//! - Appearance (`appearance.rs`): its picture, tile color, theme and
//!   background.
//! - Members: who's on the board in what role, Invite, and what people who
//!   join start as: the members card (`board::members::Members`), as
//!   `/boards/<id>/members` shows it to everyone else.
//! - Roles (`roles.rs`): the built-in roles and the board's own, and what
//!   each allows, IAM style.
//! - Access (`access.rs`): who can see the board and how people join.
//! - Posts (`posts.rs`): the posts about it on Discover.
//! - MCP (`mcp.rs`): whether AI assistants and other tools may work in
//!   it, and which roles they may do it for.
//! - Integrations (`integrations.rs`): webhooks, which let other apps
//!   post in the board's channels.
//! - History (`history.rs`): the owner's, for bringing the board's spaces
//!   back to how they were.
//! - Delete (`danger.rs`): the owner's, for deleting the board.
//!
//! What's here is loaded once (`BoardSettings`) and shared by the tabs
//! (`SettingsCtx`), which reload it after a change.
//!
//! A guest (not signed in, on a board they started) gets only the tabs
//! about the board itself (`Tab::for_guests`): the rest are about other
//! people, which takes signing in.

use dioxus::prelude::*;
use uuid::Uuid;

mod access;
mod appearance;
mod danger;
mod general;
mod history;
mod integrations;
mod mcp;
mod posts;
mod roles;
mod toggle;

use super::{PaneHeader, use_board};
use models::board::{Access, BoardSettings, Permission};
use crate::{
    Route,
    cache::{loaded, use_reloaded},
    components::{
        EmptyState, capitalized,
        icon::{self, Icon},
    },
    error_text,
    shell::use_me,
};

/// A section of the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    General,
    Appearance,
    Members,
    Roles,
    Access,
    Posts,
    Mcp,
    Integrations,
    History,
    Danger,
}

impl Tab {
    const ALL: [Tab; 10] = [
        Tab::General,
        Tab::Appearance,
        Tab::Members,
        Tab::Roles,
        Tab::Access,
        Tab::Posts,
        Tab::Mcp,
        Tab::Integrations,
        Tab::History,
        Tab::Danger,
    ];

    fn slug(self) -> &'static str {
        match self {
            Tab::General => "general",
            Tab::Appearance => "appearance",
            Tab::Members => "members",
            Tab::Roles => "roles",
            Tab::Access => "access",
            Tab::Posts => "posts",
            Tab::Mcp => "mcp",
            Tab::Integrations => "integrations",
            Tab::History => "history",
            Tab::Danger => "delete",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Appearance => "Appearance",
            Tab::Members => "Members",
            Tab::Roles => "Roles and permissions",
            Tab::Access => "Access",
            Tab::Posts => "Posts",
            Tab::Mcp => "MCP",
            Tab::Integrations => "Integrations",
            Tab::History => "History",
            Tab::Danger => "Delete board",
        }
    }

    fn icon(self) -> &'static [&'static str] {
        match self {
            Tab::General => icon::SLIDERS,
            Tab::Appearance => icon::PALETTE,
            Tab::Members => icon::PEOPLE,
            Tab::Roles => icon::SHIELD,
            Tab::Access => icon::GLOBE,
            Tab::Posts => icon::POSTS,
            Tab::Mcp => icon::PLUG,
            Tab::Integrations => icon::LINK,
            Tab::History => icon::HISTORY,
            Tab::Danger => icon::ALERT,
        }
    }

    /// Whether a guest gets it: not the tabs about other people, whose
    /// changes need an account (`api::boards` keeps them `CurrentUser`).
    fn for_guests(self) -> bool {
        matches!(self, Tab::General | Tab::Appearance | Tab::History | Tab::Danger)
    }

    /// Whether someone with `access` has anything to see or do in it.
    fn visible(self, access: &Access) -> bool {
        match self {
            Tab::General | Tab::Appearance => access.can(Permission::Customize),
            Tab::Members => access.can(Permission::Members) || access.can(Permission::Invite),
            // Anyone on the settings page can see what the roles allow.
            Tab::Roles => true,
            Tab::Access => access.can(Permission::Settings),
            Tab::Posts => access.can(Permission::Settings) || access.can(Permission::Post),
            Tab::Mcp => access.can(Permission::Settings),
            Tab::Integrations => access.can(Permission::Integrations),
            Tab::History | Tab::Danger => access.is_owner(),
        }
    }
}

/// The settings, as loaded, for the tabs.
#[derive(Clone, Copy)]
pub(super) struct SettingsCtx {
    pub settings: Signal<BoardSettings>,
    board: Uuid,
}

impl SettingsCtx {
    /// Loads the settings again after a change, in the background: what's
    /// on screen stays until the new settings arrive.
    ///
    /// Not tied to the component asking, which is often about to go (an
    /// editor closing on save); if the page itself has gone, it's dropped.
    pub fn reload(self) {
        let mut settings = self.settings;
        dioxus::core::spawn_forever(async move {
            if let Ok(fresh) = api::boards::board_settings(self.board).await
                && let Ok(mut shown) = settings.try_write()
            {
                *shown = fresh;
            }
        });
    }
}

pub(super) fn use_settings() -> SettingsCtx {
    use_context::<SettingsCtx>()
}

#[component]
pub fn BoardSettingsPage(id: Uuid, tab: String) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let access = ctx.access();
    let guest = use_me().is_none();
    if !access.sees_settings() {
        return rsx! {
            document::Title { "Settings · {board_name} · SandHouse" }
            SettingsHeader { label: "Settings" }
            div { class: "bw-scroll",
                EmptyState { icon: icon::GEAR, title: "Nothing to change here",
                    action: rsx! { Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" } },
                    "Your role on this board doesn't include any of its settings. Its owner and admins can change them."
                }
            }
        };
    }
    let tabs: Vec<Tab> = Tab::ALL.into_iter().filter(|tab| tab.visible(&access) && (!guest || tab.for_guests())).collect();
    let current = tabs.iter().copied().find(|t| t.slug() == tab).unwrap_or(tabs[0]);
    // On phones the tabs are a row that scrolls; keep the open one in view.
    use_effect(use_reactive!(|current| {
        let _ = current;
        document::eval("document.querySelector('.bs-nav-item-on')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })");
    }));

    let fetched = use_reloaded(use_reactive!(|id| async move {
        api::boards::board_settings(id).await.map_err(|err| error_text(&err))
    }))?;

    let body = match loaded(fetched, "load the settings") {
        Ok(settings) => rsx! {
            Tabs { key: "{id}", settings, board: id, tab: current }
        },
        Err(shown) => shown,
    };

    rsx! {
        document::Title { "{current.label()} · Settings · {board_name} · SandHouse" }
        SettingsHeader { label: "Settings" }
        div { class: "bw-scroll",
            div { class: "bs-page",
                nav { class: "bs-nav", "aria-label": "Settings",
                    ul {
                        for tab in tabs {
                            li { key: "{tab.slug()}",
                                Link {
                                    class: if tab == current { "bs-nav-item bs-nav-item-on" } else { "bs-nav-item" },
                                    to: Route::BoardSettingsPage { id, tab: tab.slug().to_owned() },
                                    "aria-current": if tab == current { "page" } else { "false" },
                                    span { class: "bs-nav-icon", Icon { paths: tab.icon(), size: 16 } }
                                    span { "{tab.label()}" }
                                }
                            }
                        }
                    }
                }
                div { class: "bs-main", {body} }
            }
        }
    }
}

/// Puts what was loaded where the tabs find it, and shows the one open.
#[component]
fn Tabs(settings: BoardSettings, board: Uuid, tab: Tab) -> Element {
    let shared = use_signal(|| settings.clone());
    use_context_provider(|| SettingsCtx { settings: shared, board });
    match tab {
        Tab::General => rsx! { general::General {} },
        Tab::Appearance => rsx! { appearance::Appearance {} },
        Tab::Members => rsx! { MembersTab {} },
        Tab::Roles => rsx! { roles::Roles {} },
        Tab::Access => rsx! { access::Access {} },
        Tab::Posts => rsx! { posts::Posts {} },
        Tab::Mcp => rsx! { mcp::Mcp {} },
        Tab::Integrations => rsx! { integrations::Integrations {} },
        Tab::History => rsx! { history::History {} },
        Tab::Danger => rsx! { danger::Danger {} },
    }
}

/// The members card, in full, with what it changes reloading the
/// settings the other tabs show (the roles' member counts).
#[component]
fn MembersTab() -> Element {
    let board = use_board().board.read().clone();
    let shared = use_settings();
    rsx! {
        super::members::Members { key: "{board.id}", board, on_change: move |_| shared.reload() }
    }
}

#[component]
fn SettingsHeader(label: &'static str) -> Element {
    rsx! {
        PaneHeader {
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::GEAR, size: 16 }
                span { class: "wk-crumb-label", "{label}" }
            }
        }
    }
}

/// Fetches the board again, for what it says about you (your role's
/// permissions, its name and look) after a change here.
pub(super) async fn refresh_board(ctx: super::BoardCtx) {
    if let Ok(board) = api::boards::board_preview(ctx.id()).await {
        let mut shared = ctx.board;
        shared.set(board);
    }
}

/// A short saying of what's saved or what went wrong, under a section,
/// for tabs whose saying is made up (a role's name) or whose rows share
/// the error line; the others use `FormStatus` and `StatusLine`.
#[component]
pub(super) fn Notice(saved: Signal<Option<String>>, error: Signal<Option<String>>) -> Element {
    rsx! {
        if let Some(err) = error() {
            p { class: "form-error", role: "alert", "{err}" }
        } else if let Some(said) = saved() {
            p { class: "form-saved", role: "status", "{said}" }
        }
    }
}
