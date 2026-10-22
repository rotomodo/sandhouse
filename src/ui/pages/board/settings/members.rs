//! The Members tab: what people who join start as, and everyone on the
//! board with their role (a menu, where you may change it) and Remove.
//! You change only those who hold less than you, and give only roles that
//! allow less than yours (`Access::can_handle`, `Access::can_grant`), so
//! only the owner makes or removes admins.

use dioxus::prelude::*;

use super::{Notice, use_settings};
use crate::{
    api,
    models::board::{Access, BoardMember, BoardSettings, Permission, Permissions, Role, RoleRef},
    ui::{
        Route,
        components::{
            Avatar, ago,
            icon::{self, Icon},
        },
        error_text,
        pages::board::{pages_space::when_edited, use_board},
    },
};

/// A role to pick from a menu: what it's called, and what it allows.
#[derive(Clone, PartialEq)]
struct Choice {
    role: RoleRef,
    name: String,
    permissions: Permissions,
}

/// Every role there is on the board, built-in first.
fn choices(settings: &BoardSettings, builtin: &[Role]) -> Vec<Choice> {
    let builtins = settings.builtin_roles.iter().filter(|role| builtin.contains(&role.role)).map(|role| Choice {
        role: RoleRef::Builtin(role.role),
        name: role.role.label().to_owned(),
        permissions: role.permissions,
    });
    let custom = settings.custom_roles.iter().map(|role| Choice {
        role: RoleRef::Custom(role.id),
        name: role.name.clone(),
        permissions: role.permissions,
    });
    builtins.chain(custom).collect()
}

#[component]
pub(super) fn Members() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let settings = shared.settings.read().clone();
    let mine = ctx.access();
    let error = use_signal(|| None::<String>);
    let saved = use_signal(|| None::<String>);

    rsx! {
        if mine.can(Permission::Members) {
            DefaultRole { settings: settings.clone(), mine: mine.clone() }
        }
        section { class: "card settings-section",
            h2 { "Members" }
            p { class: "settings-hint",
                "You can change the role of anyone whose role allows less than yours. "
                Link { to: Route::BoardSettingsPage { id: ctx.id(), tab: "roles".into() }, "What each role allows" }
            }
            Notice { saved, error }
            ul { class: "settings-members",
                for member in settings.members.clone() {
                    MemberRole {
                        key: "{member.user.id}",
                        is_me: Some(member.user.id) == shared.me,
                        choices: choices(&settings, &Role::ASSIGNABLE),
                        member,
                        mine: mine.clone(),
                        error,
                    }
                }
            }
        }
    }
}

/// What people who join start as.
#[component]
fn DefaultRole(settings: BoardSettings, mine: Access) -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let board = ctx.id();
    let mut current = use_signal(|| settings.default_role);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);
    let options = choices(&settings, &Role::DEFAULTS);

    let names = options.clone();
    let pick = move |event: FormEvent| {
        let Some(role) = RoleRef::from_value(&event.value()) else {
            return;
        };
        let before = *current.peek();
        current.set(role);
        error.set(None);
        saved.set(None);
        let name = names.iter().find(|choice| choice.role == role).map(|choice| choice.name.clone()).unwrap_or_default();
        spawn(async move {
            match api::boards::set_default_role(board, role).await {
                Ok(()) => {
                    saved.set(Some(format!("People who join now start as {name}.")));
                    shared.reload();
                }
                Err(err) => {
                    current.set(before);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "People who join" }
            p { class: "settings-hint", "Whoever you let in, or who takes up an invite, starts with this role." }
            label { class: "settings-default",
                span { "Start as" }
                select { "aria-label": "Role for people who join", onchange: pick,
                    for choice in options {
                        option {
                            key: "{choice.role.value()}",
                            value: choice.role.value(),
                            selected: choice.role == current(),
                            disabled: !mine.can_grant(Permission::Members, choice.permissions),
                            "{choice.name}"
                        }
                    }
                }
            }
            Notice { saved, error }
        }
    }
}

/// A member, their role (a menu, if you may change it) and Remove.
#[component]
fn MemberRole(member: BoardMember, is_me: bool, choices: Vec<Choice>, mine: Access, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let board = ctx.id();
    let user = member.user.clone();
    let id = user.id;
    let name = user.display_name().to_owned();
    let mut role = use_signal(|| member.access.role_ref());
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    // Not yourself, and only those your role handles.
    let changeable = !is_me && mine.can_handle(&member.access);
    let joined = when_edited(&ago(member.joined_at));
    let options: Vec<Choice> = choices
        .into_iter()
        .filter(|choice| choice.role == member.access.role_ref() || mine.can_grant(Permission::Members, choice.permissions))
        .collect();

    let pick = move |event: FormEvent| {
        let Some(to) = RoleRef::from_value(&event.value()) else {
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
            match api::boards::set_member_role(board, id, to).await {
                Ok(()) => shared.reload(),
                Err(err) => {
                    role.set(before);
                    error.set(Some(format!("Couldn't change their role: {}", error_text(&err))));
                }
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
                    let mut board = ctx.board;
                    board.write().members.retain(|user| user.id != id);
                    shared.reload();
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
            if changeable && mine.can(Permission::Members) {
                select {
                    class: "settings-role-select",
                    "aria-label": "{name}'s role",
                    disabled: busy(),
                    onchange: pick,
                    for option in options {
                        option { key: "{option.role.value()}", value: option.role.value(), selected: option.role == role(), "{option.name}" }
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
                span { class: "board-role", "{member.access.role_name}" }
            }
        }
    }
}
