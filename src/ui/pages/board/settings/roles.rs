//! The Roles tab: every role on the board and what it allows, IAM style.
//! The built-in roles come with a default set of permissions that the
//! board can change (all but the owner's), and the board can add roles of
//! its own, each started from any other's set. Anyone on the settings page
//! sees them; changing them takes `Permission::Roles`, and only for roles
//! that allow less than yours, to less than yours (`Access::can_grant`).

use dioxus::prelude::*;

use super::{Notice, capitalized, refresh_board, use_settings};
use crate::{
    api,
    models::{
        board::{Access, BuiltinRole, CustomRole, CustomRoleInput, Permission, Permissions, Role},
        permission::PERMISSION_GROUPS,
    },
    ui::{
        components::icon::{self, Icon},
        error_text,
        pages::board::use_board,
    },
};

/// Which role a card is about.
#[derive(Clone, PartialEq)]
enum Which {
    Builtin(BuiltinRole),
    Custom(CustomRole),
}

impl Which {
    fn name(&self) -> String {
        match self {
            Which::Builtin(role) => role.role.label().to_owned(),
            Which::Custom(role) => role.name.clone(),
        }
    }

    fn description(&self) -> String {
        match self {
            Which::Builtin(role) => role.role.description().to_owned(),
            Which::Custom(role) => role.description.clone(),
        }
    }

    fn permissions(&self) -> Permissions {
        match self {
            Which::Builtin(role) => role.permissions,
            Which::Custom(role) => role.permissions,
        }
    }

    fn member_count(&self) -> i64 {
        match self {
            Which::Builtin(role) => role.member_count,
            Which::Custom(role) => role.member_count,
        }
    }

    fn key(&self) -> String {
        match self {
            Which::Builtin(role) => role.role.slug().to_owned(),
            Which::Custom(role) => role.id.to_string(),
        }
    }
}

#[component]
pub(super) fn Roles() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let settings = shared.settings.read().clone();
    let mine = ctx.access();
    let can_edit = mine.can(Permission::Roles);
    let mut adding = use_signal(|| false);
    let at_limit = settings.custom_roles.len() as i64 >= CustomRole::MAX_PER_BOARD;

    // What a new role can start from: any role there is.
    let starts: Vec<(String, Permissions)> = settings
        .builtin_roles
        .iter()
        .map(|role| (role.role.label().to_owned(), role.permissions))
        .chain(settings.custom_roles.iter().map(|role| (role.name.clone(), role.permissions)))
        .collect();

    rsx! {
        section { class: "card settings-section",
            h2 { "Roles" }
            p { class: "settings-hint",
                "A role is a set of permissions. Change what the built-in roles allow on this board, or add roles of your own, starting from any other. "
                if !mine.is_owner() {
                    "You can only change roles that allow less than yours, and only to less than yours."
                }
            }
        }
        section { class: "card settings-section",
            h2 { "Built-in roles" }
            ul { class: "bs-roles",
                for role in settings.builtin_roles.clone() {
                    RoleCard { key: "{role.role.slug()}", which: Which::Builtin(role), mine: mine.clone() }
                }
            }
        }
        section { class: "card settings-section",
            div { class: "bs-section-head",
                h2 { "This board's roles" }
                if can_edit && !adding() && !at_limit {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| adding.set(true),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New role"
                    }
                }
            }
            if settings.custom_roles.is_empty() && !adding() {
                p { class: "settings-hint",
                    if can_edit {
                        "None yet. Make one when the built-in roles don't fit, like a moderator who lets people in but can't delete anything."
                    } else {
                        "None yet."
                    }
                }
            }
            if adding() {
                RoleEditor {
                    which: None,
                    mine: mine.clone(),
                    starts,
                    on_done: move |_| adding.set(false),
                }
            }
            ul { class: "bs-roles",
                for role in settings.custom_roles.clone() {
                    RoleCard { key: "{role.id}", which: Which::Custom(role), mine: mine.clone() }
                }
            }
            if at_limit {
                p { class: "settings-hint", "That's as many roles as a board can have." }
            }
        }
    }
}

/// A role: its name, who has it and what it allows, with Edit (and for the
/// board's own, Delete; for a changed built-in, Reset).
#[component]
fn RoleCard(which: Which, mine: Access) -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let board = ctx.id();
    let mut editing = use_signal(|| false);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let error = use_signal(|| None::<String>);
    let saved = use_signal(|| None::<String>);
    let permissions = which.permissions();
    let is_owner_role = matches!(&which, Which::Builtin(role) if role.role == Role::Owner);
    // Not the owner's, and only roles allowing less than yours.
    let editable = !is_owner_role && mine.can_grant(Permission::Roles, permissions);
    let count = which.member_count();
    let who = match count {
        0 => "Nobody".to_owned(),
        1 => "1 member".to_owned(),
        n => format!("{n} members"),
    };
    let summary = match (is_owner_role, permissions.count()) {
        (true, _) => "Everything".to_owned(),
        (_, 0) => "Reads and chats only".to_owned(),
        (_, 1) => "1 permission".to_owned(),
        (_, n) => format!("{n} permissions"),
    };
    let customized = matches!(&which, Which::Builtin(role) if role.customized);

    let reset = {
        let which = which.clone();
        move |_| {
            let Which::Builtin(role) = &which else {
                return;
            };
            let role = role.role;
            let mut error = error;
            let mut saved = saved;
            busy.set(true);
            error.set(None);
            spawn(async move {
                match api::boards::set_builtin_role_permissions(board, role, role.default_permissions()).await {
                    Ok(()) => {
                        saved.set(Some(format!("{} is back to its defaults.", role.label())));
                        shared.reload();
                        refresh_board(ctx).await;
                    }
                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                }
                busy.set(false);
            });
        }
    };
    let delete = {
        let which = which.clone();
        move |_| {
            let Which::Custom(role) = &which else {
                return;
            };
            let id = role.id;
            let mut error = error;
            busy.set(true);
            error.set(None);
            spawn(async move {
                match api::boards::delete_custom_role(board, id).await {
                    Ok(()) => shared.reload(),
                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                }
                busy.set(false);
                confirming.set(false);
            });
        }
    };

    rsx! {
        li { class: "bs-role",
            div { class: "bs-role-head",
                div { class: "bs-role-title",
                    strong { "{which.name()}" }
                    if matches!(which, Which::Builtin(_)) {
                        span { class: "bs-badge", "Built in" }
                    }
                    if customized {
                        span { class: "bs-badge bs-badge-accent", "Changed" }
                    }
                }
                span { class: "bs-role-meta", "{who} · {summary}" }
                if editable && !editing() {
                    div { class: "bs-role-actions",
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| editing.set(true),
                            Icon { paths: icon::PENCIL, size: 14 }
                            "Edit"
                        }
                        if customized {
                            button { class: "button button-ghost button-small", r#type: "button", disabled: busy(), onclick: reset, "Reset" }
                        }
                        if matches!(which, Which::Custom(_)) {
                            button {
                                class: "wk-icon-button wk-delete",
                                r#type: "button",
                                title: "Delete this role",
                                "aria-label": "Delete the {which.name()} role",
                                onclick: move |_| confirming.set(true),
                                Icon { paths: icon::TRASH, size: 16 }
                            }
                        }
                    }
                }
            }
            if confirming() {
                p { class: "settings-confirm",
                    if count > 0 { "Delete it? Whoever has it becomes a viewer." } else { "Delete it?" }
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete, "Delete" }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                }
            }
            if editing() {
                RoleEditor { which: Some(which.clone()), mine: mine.clone(), starts: Vec::new(), on_done: move |_| editing.set(false) }
            } else {
                if !which.description().is_empty() {
                    p { class: "bs-role-description", "{which.description()}" }
                }
                if !is_owner_role && !permissions.is_empty() {
                    ul { class: "bs-chips", "aria-label": "What it allows",
                        for permission in permissions.iter() {
                            li { key: "{permission.slug()}", class: "bs-chip", title: "{permission.description()}", "{permission.label()}" }
                        }
                    }
                }
            }
            Notice { saved, error }
        }
    }
}

/// Changes a role (`which`), or makes a new one (`None`): for the board's
/// own, a name and a description; for any, what it allows, by group.
/// Permissions you don't hold can't be ticked, unless you're the owner.
#[component]
fn RoleEditor(which: Option<Which>, mine: Access, starts: Vec<(String, Permissions)>, on_done: EventHandler<()>) -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let board = ctx.id();
    let is_custom = !matches!(which, Some(Which::Builtin(_)));
    let mut name = use_signal(|| which.as_ref().map(Which::name).filter(|_| is_custom).unwrap_or_default());
    let mut description = use_signal(|| which.as_ref().map(Which::description).filter(|_| is_custom).unwrap_or_default());
    let mut permissions = use_signal(|| which.as_ref().map_or(Permissions::NONE, Which::permissions));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let field = which.as_ref().map_or_else(|| "new".to_owned(), Which::key);

    let submit = {
        let which = which.clone();
        let mine = mine.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let set = *permissions.peek();
            if !mine.can_grant(Permission::Roles, set) {
                error.set(Some("A role you change can only allow less than yours: leave at least one of your permissions off.".into()));
                return;
            }
            let mut input = CustomRoleInput { name: name.peek().clone(), description: description.peek().clone(), permissions: set };
            if is_custom {
                input.normalize();
                if let Err(err) = input.validate() {
                    error.set(Some(capitalized(&err)));
                    return;
                }
            }
            busy.set(true);
            error.set(None);
            let which = which.clone();
            spawn(async move {
                let result = match &which {
                    None => api::boards::create_custom_role(board, input).await.map(|_| ()),
                    Some(Which::Custom(role)) => api::boards::update_custom_role(board, role.id, input).await,
                    Some(Which::Builtin(role)) => api::boards::set_builtin_role_permissions(board, role.role, set).await,
                };
                match result {
                    Ok(()) => {
                        shared.reload();
                        refresh_board(ctx).await;
                        on_done.call(());
                    }
                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                }
                busy.set(false);
            });
        }
    };

    let start_options = starts.clone();
    let start_from = {
        let mine = mine.clone();
        move |event: FormEvent| {
            if let Some((_, set)) = starts.iter().find(|(label, _)| *label == event.value()) {
                // Only what you could hand out yourself.
                let allowed: Vec<Permission> = set.iter().filter(|p| mine.can(*p)).collect();
                permissions.set(Permissions::of(&allowed));
            }
        }
    };
    let holds = mine.permissions;
    let owner = mine.is_owner();
    rsx! {
        form { class: "form bs-role-editor", onsubmit: submit, novalidate: true,
            if is_custom {
                label { r#for: "role-name-{field}", "Name" }
                input {
                    id: "role-name-{field}",
                    r#type: "text",
                    maxlength: CustomRole::MAX_NAME as i64,
                    placeholder: "Moderator",
                    autocomplete: "off",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                label { r#for: "role-description-{field}", "What it's for" }
                input {
                    id: "role-description-{field}",
                    r#type: "text",
                    maxlength: CustomRole::MAX_DESCRIPTION as i64,
                    placeholder: "Lets people in and keeps the chat tidy",
                    autocomplete: "off",
                    value: "{description}",
                    oninput: move |event| description.set(event.value()),
                }
            }
            if which.is_none() && !start_options.is_empty() {
                label { class: "settings-default",
                    span { "Start from" }
                    select {
                        "aria-label": "Start from another role's permissions",
                        onchange: start_from,
                        option { value: "", "Nothing" }
                        for (label, _) in start_options {
                            option { key: "{label}", value: "{label}", "{label}" }
                        }
                    }
                }
            }
            for (group, list) in PERMISSION_GROUPS {
                fieldset { key: "{group}", class: "bs-group",
                    legend { "{group}" }
                    for permission in list.iter().copied() {
                        label { key: "{permission.slug()}", class: "settings-check bs-permission",
                            input {
                                r#type: "checkbox",
                                checked: permissions().has(permission),
                                disabled: busy() || !(owner || holds.has(permission)),
                                onchange: move |event: FormEvent| {
                                    let set = permissions.peek().with(permission, event.checked());
                                    permissions.set(set);
                                },
                            }
                            span {
                                strong { "{permission.label()}" }
                                " {permission.description()}"
                            }
                        }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            div { class: "bs-editor-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                    if which.is_none() { "Create role" } else { "Save" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
            }
        }
    }
}
