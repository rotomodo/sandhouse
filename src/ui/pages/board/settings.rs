//! `/boards/<id>/settings`: who's on the board in what role, for its owner
//! and admins. They pick what people who join start as, change members'
//! roles and take people off the board; only the owner makes or removes
//! admins (`Role::can_assign`). What each role may do is spelled out, since
//! the names alone don't say.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, pages_space::when_edited, use_board};
use crate::{
    api,
    models::board::{BoardMember, BoardSettings, Permission, Role},
    ui::{
        Route,
        components::{
            Avatar, ago,
            icon::{self, Icon},
        },
        error_text,
    },
};

#[component]
pub fn BoardSettingsPage(id: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    if !ctx.can(Permission::Manage) {
        return rsx! {
            document::Title { "Members and roles · {board_name} · SandHouse" }
            SettingsHeader {}
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::GEAR, size: 24 } }
                    h2 { "For the board's owner and admins" }
                    p { "They decide who's on the board and what each person can do here." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
                }
            }
        };
    }

    // With who's looking, since nobody changes their own role.
    let mut loaded = use_server_future(use_reactive!(|id| async move {
        let settings = api::boards::board_settings(id).await.map_err(|err| error_text(&err))?;
        let me = api::current_user().await.ok().flatten().map(|user| user.id);
        Ok::<_, String>((settings, me))
    }))?;

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load the members: {err}" } },
        Some(Ok((settings, me))) => rsx! {
            SettingsView { key: "{id}", settings: settings.clone(), me: *me, on_change: move |_| loaded.restart() }
        },
    };

    rsx! {
        document::Title { "Members and roles · {board_name} · SandHouse" }
        SettingsHeader {}
        div { class: "bw-scroll", {body} }
    }
}

#[component]
fn SettingsHeader() -> Element {
    rsx! {
        PaneHeader {
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::GEAR, size: 16 }
                span { class: "wk-crumb-label", "Members and roles" }
            }
        }
    }
}

#[component]
fn SettingsView(settings: BoardSettings, me: Option<Uuid>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mine = ctx.board.read().role.unwrap_or_default();
    let mut default_role = use_signal(|| settings.default_role);
    let mut show_meetings = use_signal(|| settings.show_meetings);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let pick_default = move |event: FormEvent| {
        let Some(role) = Role::from_slug(&event.value()) else {
            return;
        };
        let before = *default_role.peek();
        default_role.set(role);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_default_role(board, role).await {
                Ok(()) => saved.set(Some(format!("People who join now start as {}s.", role.label().to_lowercase()))),
                Err(err) => {
                    default_role.set(before);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    let toggle_meetings = move |event: FormEvent| {
        let show = event.checked();
        show_meetings.set(show);
        error.set(None);
        spawn(async move {
            match api::boards::set_show_meetings(board, show).await {
                Ok(()) => {
                    let mut shared = ctx.board;
                    shared.write().show_meetings = show;
                }
                Err(err) => {
                    show_meetings.set(!show);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        div { class: "settings-page",
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            section { class: "card settings-section",
                h2 { "Overview" }
                label { class: "settings-check",
                    input { r#type: "checkbox", checked: show_meetings(), onchange: toggle_meetings }
                    span {
                        strong { "Show upcoming meetings" }
                        " A \"Coming up\" card with the next few meetings. Meetings are always in the side panel."
                    }
                }
            }
            section { class: "card settings-section",
                h2 { "People who join" }
                p { class: "settings-hint", "Whoever you let in, or who takes up an invite, starts with this role. You can change anyone's role below." }
                label { class: "settings-default",
                    span { "Start as" }
                    select { "aria-label": "Role for people who join", onchange: pick_default,
                        for role in Role::DEFAULTS {
                            option { key: "{role.slug()}", value: role.slug(), selected: role == default_role(), "{role.label()}" }
                        }
                    }
                }
                if let Some(said) = saved() {
                    p { class: "form-saved", role: "status", "{said}" }
                }
            }

            section { class: "card settings-section",
                h2 { "Members" }
                ul { class: "settings-members",
                    for member in settings.members.clone() {
                        MemberRole { key: "{member.user.id}", is_me: Some(member.user.id) == me, member, mine, error, on_change }
                    }
                }
            }

            section { class: "card settings-section",
                h2 { "What each role can do" }
                dl { class: "settings-roles",
                    for role in Role::ALL {
                        div { key: "{role.slug()}", class: "settings-role",
                            dt { "{role.label()}" }
                            dd { "{role.description()}" }
                        }
                    }
                }
            }
        }
    }
}

/// A member, their role (a menu, if you may change it) and Remove.
#[component]
fn MemberRole(member: BoardMember, is_me: bool, mine: Role, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let user = member.user.clone();
    let id = user.id;
    let name = user.display_name().to_owned();
    let mut role = use_signal(|| member.role);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    // Not yourself, and only those your role handles.
    let changeable = !is_me && mine.can_assign(member.role);
    let joined = when_edited(&ago(member.joined_at));
    let options: Vec<Role> = Role::ASSIGNABLE.into_iter().filter(|option| mine.can_assign(*option)).collect();

    let pick = move |event: FormEvent| {
        let Some(to) = Role::from_slug(&event.value()) else {
            return;
        };
        let before = *role.peek();
        if to == before {
            return;
        }
        role.set(to);
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = api::boards::set_member_role(board, id, to).await {
                role.set(before);
                error.set(Some(format!("Couldn't change their role: {}", error_text(&err))));
            }
            busy.set(false);
        });
    };
    let remove = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::boards::remove_member(board, id).await {
                Ok(()) => {
                    let mut shared = ctx.board;
                    shared.write().members.retain(|user| user.id != id);
                    on_change.call(());
                }
                Err(err) => error.set(Some(format!("Couldn't remove them: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "settings-member",
            Link { class: "settings-who", to: Route::Profile { handle: user.handle() },
                Avatar { user_id: id, url: user.avatar_url.clone(), size: 32 }
                span { class: "settings-name",
                    span { class: "board-person-name", "{name}" }
                    span { class: "settings-joined",
                        if is_me { "You · " }
                        "Joined {joined}"
                    }
                }
            }
            if changeable {
                select {
                    class: "settings-role-select",
                    "aria-label": "{name}'s role",
                    disabled: busy(),
                    onchange: pick,
                    for option in options {
                        option { key: "{option.slug()}", value: option.slug(), selected: option == role(), "{option.label()}" }
                    }
                }
                if confirming() {
                    span { class: "settings-confirm",
                        "Take {name} off the board?"
                        button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: remove, "Remove" }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                    }
                } else {
                    button {
                        class: "wk-icon-button wk-delete",
                        r#type: "button",
                        title: "Remove from the board",
                        "aria-label": "Remove {name} from the board",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::CLOSE, size: 16 }
                    }
                }
            } else {
                span { class: "board-role", "{role().label()}" }
            }
        }
    }
}
