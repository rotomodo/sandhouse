//! `/boards/<id>/settings?tab=…`: the board's settings, in tabs down the
//! side (a row along the top on phones). Each tab shows only for those
//! whose role has something to do in it (`Tab::visible`), and the page
//! only for those with any (`Access::sees_settings`):
//!
//! - General (`general.rs`): what the overview shows.
//! - Members (`members.rs`): who's on the board in what role, and what
//!   people who join start as.
//! - Roles (`roles.rs`): the built-in roles and the board's own, and what
//!   each allows, IAM style.
//!
//! What's here is loaded once (`BoardSettings`) and shared by the tabs
//! (`SettingsCtx`), which reload it after a change.

use dioxus::prelude::*;
use uuid::Uuid;

mod general;
mod members;
mod roles;

use super::{PaneHeader, use_board};
use crate::{
    api,
    models::board::{Access, BoardSettings, Permission},
    ui::{
        Route,
        components::icon::{self, Icon},
        error_text,
    },
};

/// A section of the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    General,
    Members,
    Roles,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::General, Tab::Members, Tab::Roles];

    fn slug(self) -> &'static str {
        match self {
            Tab::General => "general",
            Tab::Members => "members",
            Tab::Roles => "roles",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Members => "Members",
            Tab::Roles => "Roles and permissions",
        }
    }

    fn icon(self) -> &'static [&'static str] {
        match self {
            Tab::General => icon::SLIDERS,
            Tab::Members => icon::PEOPLE,
            Tab::Roles => icon::SHIELD,
        }
    }

    /// Whether someone with `access` has anything to see or do in it.
    fn visible(self, access: &Access) -> bool {
        match self {
            Tab::General => access.can(Permission::Customize),
            Tab::Members => access.can(Permission::Members) || access.can(Permission::Invite),
            // Anyone on the settings page can see what the roles allow.
            Tab::Roles => true,
        }
    }
}

/// The settings, as loaded, for the tabs.
#[derive(Clone, Copy)]
pub(super) struct SettingsCtx {
    pub settings: Signal<BoardSettings>,
    /// Who's looking, since nobody changes their own role.
    pub me: Option<Uuid>,
    reload: Signal<u64>,
}

impl SettingsCtx {
    /// Loads the settings again, after a change.
    pub fn reload(mut self) {
        *self.reload.write() += 1;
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
    if !access.sees_settings() {
        return rsx! {
            document::Title { "Settings · {board_name} · SandHouse" }
            SettingsHeader { label: "Settings" }
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::GEAR, size: 24 } }
                    h2 { "Nothing to change here" }
                    p { "Your role on this board doesn't include any of its settings. Its owner and admins can change them." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
                }
            }
        };
    }
    let tabs: Vec<Tab> = Tab::ALL.into_iter().filter(|tab| tab.visible(&access)).collect();
    let current = tabs.iter().copied().find(|t| t.slug() == tab).unwrap_or(tabs[0]);

    let reload = use_signal(|| 0u64);
    let loaded = use_server_future(use_reactive!(|id| async move {
        let _ = reload();
        let settings = api::boards::board_settings(id).await.map_err(|err| error_text(&err))?;
        let me = api::current_user().await.ok().flatten().map(|user| user.id);
        Ok::<_, String>((settings, me))
    }))?;

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load the settings: {err}" } },
        Some(Ok((settings, me))) => rsx! {
            Loaded { key: "{id}", settings: settings.clone(), me: *me, reload, tab: current }
        },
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
fn Loaded(settings: BoardSettings, me: Option<Uuid>, reload: Signal<u64>, tab: Tab) -> Element {
    let mut shared = use_signal(|| settings.clone());
    // A reload brings new settings; the signal follows.
    use_effect(use_reactive!(|settings| shared.set(settings)));
    use_context_provider(|| SettingsCtx { settings: shared, me, reload });
    match tab {
        Tab::General => rsx! { general::General {} },
        Tab::Members => rsx! { members::Members {} },
        Tab::Roles => rsx! { roles::Roles {} },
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

/// Errors read as lowercase phrases; on their own, they start with a
/// capital.
pub(super) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A short saying of what's saved or what went wrong, under a section.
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
