//! Who's on a board, and getting people on it: `Members`, one card in two
//! sizes. On the overview (`overview.rs`) it's collapsed: the first few
//! members, anyone asking to join, Invite, and a link to the rest: the
//! settings' Members tab for those who manage members (`settings/mod.rs`),
//! else `/boards/<id>/members` (`BoardMembers`). Both show it whole, sorted
//! by role or by who joined last, a page at a time, where those whose role
//! may (`Permission::Members`) change roles, take people off and pick what
//! people who join start as. You change only those who hold less than you,
//! and give only roles that allow less than yours (`Access::can_handle`,
//! `Access::can_grant`), so only the owner makes or removes admins.
//!
//! Outsiders on a public board see the overview's card too, without the
//! board's context; having no way into the page, they page through it
//! there.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader,
    invite::{InviteDialog, use_invite_dialog},
    pages_space::when_edited,
    settings::Notice,
    use_board,
};
use crate::{
    Route,
    components::{
        Avatar, ConfirmAction, ErrorLine, Mutation, ago,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
    shell::{use_me, use_my_boards},
};
use models::board::{
    Access, Board, BoardMember, BoardSettings, JoinRequest, MEMBERS_PAGE, MemberOrder, Permission, Role, RoleRef,
};

/// How many members the overview's card shows before "See all".
const COLLAPSED_ROWS: usize = 8;

/// The list as loaded so far. `Copy`, for handlers to hold; made by
/// `use_members`.
#[derive(Clone, Copy, PartialEq)]
struct MembersState {
    board: Uuid,
    order: Signal<MemberOrder>,
    list: Signal<Vec<BoardMember>>,
    /// The last page was full: there may be more.
    more: Signal<bool>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    /// Bumped to fetch the first page again.
    reloads: Signal<u64>,
}

/// The first page, fetched again whenever the order changes or `reload`
/// is called.
fn use_members(board: Uuid) -> MembersState {
    let state = MembersState {
        board,
        order: use_signal(MemberOrder::default),
        list: use_signal(Vec::new),
        more: use_signal(|| false),
        loading: use_signal(|| true),
        error: use_signal(|| None),
        reloads: use_signal(|| 0),
    };
    use_effect(move || {
        let order = (state.order)();
        let _ = (state.reloads)();
        spawn(async move { state.fetch(order, 0).await });
    });
    state
}

impl MembersState {
    async fn fetch(self, order: MemberOrder, offset: i64) {
        let (mut list, mut more, mut loading, mut error) = (self.list, self.more, self.loading, self.error);
        loading.set(true);
        let result = api::boards::board_members(self.board, order, offset).await;
        // Sorted another way since: that fetch has it.
        if *self.order.peek() != order {
            return;
        }
        match result {
            Ok(page) => {
                more.set(page.len() as i64 == MEMBERS_PAGE);
                if offset == 0 {
                    list.set(page);
                } else {
                    let mut list = list.write();
                    let fresh: Vec<BoardMember> = page
                        .into_iter()
                        .filter(|member| !list.iter().any(|seen| seen.user.id == member.user.id))
                        .collect();
                    list.extend(fresh);
                }
                error.set(None);
            }
            Err(err) => error.set(Some(error_text(&err))),
        }
        loading.set(false);
    }

    /// Fetches the first page again (someone was let in).
    fn reload(self) {
        let mut reloads = self.reloads;
        reloads += 1;
    }

    fn sort(self, order: MemberOrder) {
        let mut current = self.order;
        if *current.peek() != order {
            current.set(order);
        }
    }

    fn load_more(self) {
        let order = *self.order.peek();
        let offset = self.list.peek().len() as i64;
        spawn(async move { self.fetch(order, offset).await });
    }

    /// Takes `user` off the list, once they're off the board.
    fn drop_member(self, user: Uuid) {
        let mut list = self.list;
        list.write().retain(|member| member.user.id != user);
    }
}

/// The card: a header with the count (and on the page, the order) and
/// Invite, those asking to join for whoever lets people in, then a row each
/// (their face, name and role, or on the page, a menu to change it), then
/// See all, or Show more while there may be more.
#[component]
pub(super) fn Members(
    board: Board,
    #[props(default)] collapsed: bool,
    /// After a role, the default role or who's on it changed (the settings
    /// page reloads what its other tabs show).
    on_change: Option<EventHandler<()>>,
) -> Element {
    let changed = move || {
        if let Some(on_change) = on_change {
            on_change.call(());
        }
    };
    let id = board.id;
    let state = use_members(id);
    let mut requests = use_signal(|| board.requests.clone());
    let mut count = use_signal(|| board.members.len());
    let shared = try_use_context::<BoardCtx>();
    let my_boards = use_my_boards();
    let me = use_me().map(|me| me.id);
    let is_member = board.membership.is_member();
    let invite = use_invite_dialog();
    // Guests (on a board they started signed out) have nobody to invite.
    let can_invite = me.is_some() && board.can(Permission::Invite);
    let manage = me.is_some() && !collapsed && board.can(Permission::Members);
    // Whether the settings have a Members tab for them (`settings::Tab`).
    let manages = me.is_some() && (board.can(Permission::Members) || board.can(Permission::Invite));
    // The roles, for the menus: only for those who change them.
    let mut loaded_roles = use_resource(move || async move {
        match manage {
            true => api::boards::board_settings(id).await.ok(),
            false => None,
        }
    });
    let roles = loaded_roles.read().clone().flatten().filter(|_| manage);
    let mine = board.access.clone().unwrap_or_default();
    let error = use_signal(|| None::<String>);

    let answered = move |(request, accepted): (JoinRequest, bool)| {
        requests.write().retain(|r| r.user.id != request.user.id);
        // The board everything else inside it reads too (assignee pickers,
        // and the overview when it's opened again).
        if let Some(shared) = shared {
            let mut board = shared.board;
            let mut board = board.write();
            board.requests.retain(|r| r.user.id != request.user.id);
            if accepted {
                board.members.push(request.user.clone());
            }
        }
        if accepted {
            count += 1;
            state.reload();
        }
        // The switchers' counts of who's waiting.
        my_boards.refresh();
    };
    let removed = move |user: Uuid| {
        changed();
        state.drop_member(user);
        count -= 1;
        if let Some(shared) = shared {
            let mut board = shared.board;
            board.write().members.retain(|member| member.id != user);
        }
    };

    let order = (state.order)();
    let list = state.list.read();
    // The overview shows members a few, and the page the rest.
    let truncated = collapsed && is_member;
    let shown = if truncated { list.len().min(COLLAPSED_ROWS) } else { list.len() };
    let total = count();

    rsx! {
        section { class: "card board-members", "aria-labelledby": "board-members-title",
            div { class: "board-members-head",
                h2 { id: "board-members-title",
                    "Members"
                    span { class: "board-members-count", "{total}" }
                }
                if !collapsed {
                    div { class: "segmented", role: "group", "aria-label": "Sort members",
                        for (choice, label) in [(MemberOrder::Role, "Role"), (MemberOrder::Recent, "Recent")] {
                            button {
                                key: "{label}",
                                class: if order == choice { "segmented-on" },
                                r#type: "button",
                                "aria-pressed": order == choice,
                                onclick: move |_| state.sort(choice),
                                "{label}"
                            }
                        }
                    }
                }
                if can_invite {
                    button {
                        class: "button button-primary button-small board-members-invite",
                        r#type: "button",
                        onclick: move |_| invite.open(()),
                        Icon { paths: icon::PLUS, size: 14 }
                        "Invite"
                    }
                }
            }
            if !requests.read().is_empty() {
                div { class: "board-members-requests",
                    h3 { "Asking to join" }
                    ul { class: "board-people",
                        for request in requests() {
                            li { key: "{request.user.id}",
                                RequestRow { board_id: id, request, onanswer: answered }
                            }
                        }
                    }
                }
            }
            ErrorLine { error: (state.error)() }
            ErrorLine { error: error() }
            ul { class: "board-members-list",
                for member in list.iter().take(shown).cloned() {
                    if let Some(roles) = roles.as_ref() {
                        MemberRow {
                            key: "{member.user.id}",
                            board: id,
                            is_me: Some(member.user.id) == me,
                            choices: choices(roles, &Role::ASSIGNABLE),
                            member,
                            mine: mine.clone(),
                            error,
                            onremove: removed,
                            onchange: move |_| changed(),
                        }
                    } else {
                        li { key: "{member.user.id}",
                            Link { class: "board-person", to: Route::Profile { handle: member.user.handle() },
                                Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 28 }
                                span { class: "board-person-name", "{member.user.display_name()}" }
                                span { class: role_class(&member), "{member.access.role_name}" }
                            }
                        }
                    }
                }
            }
            if truncated {
                // Those who manage members do it in the settings, among the
                // rest of them; everyone else gets the list on its own page.
                if manages {
                    Link { class: "board-members-all", to: Route::BoardSettingsPage { id, tab: "members".into() },
                        "Manage members"
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                } else {
                    Link { class: "board-members-all", to: Route::BoardMembers { id },
                        "See all members"
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                }
            } else if (state.more)() {
                button {
                    class: "button button-ghost button-small board-members-more",
                    r#type: "button",
                    disabled: (state.loading)(),
                    onclick: move |_| state.load_more(),
                    if (state.loading)() { "Loading…" } else { "Show more" }
                }
            }
        }
        if let Some(settings) = roles.clone() {
            DefaultRole {
                key: "{settings.default_role.value()}",
                board: id,
                settings,
                mine: mine.clone(),
                onchange: move |_| {
                    loaded_roles.restart();
                    changed();
                },
            }
        }
        if can_invite {
            InviteDialog { slot: invite, board: board.clone() }
        }
    }
}

/// The owner's role stands out; admins' a little.
fn role_class(member: &BoardMember) -> &'static str {
    match (member.access.custom_role, member.access.role) {
        (None, Role::Owner) => "board-role board-role-owner",
        (None, Role::Admin) => "board-role board-role-admin",
        _ => "board-role",
    }
}

#[component]
fn RequestRow(board_id: Uuid, request: JoinRequest, onanswer: EventHandler<(JoinRequest, bool)>) -> Element {
    let answering = use_mutation();
    let name = request.user.display_name().to_owned();
    let member = request.user.id;
    let answered = request.clone();

    let answer = move |accept: bool| {
        let request = answered.clone();
        let call = async move {
            match accept {
                true => api::boards::accept_member(board_id, member).await,
                false => api::boards::decline_member(board_id, member).await,
            }
        };
        answering.run(call, move |()| onanswer.call((request, accept)));
    };
    let accept = answer.clone();
    let decline = answer;

    rsx! {
        div { class: "board-person",
            Link { class: "board-person-link", to: Route::Profile { handle: request.user.handle() },
                Avatar { user_id: request.user.id, url: request.user.avatar_url.clone(), size: 28 }
                span { class: "board-person-name", "{name}" }
            }
            span { class: "board-when", "{ago(request.requested_at)}" }
            button { class: "button button-primary button-small", r#type: "button", disabled: answering.busy(),
                onclick: move |_| accept(true), "Let in"
            }
            button { class: "button button-ghost button-small", r#type: "button", disabled: answering.busy(),
                title: "They won't be told.",
                onclick: move |_| decline(false), "Decline"
            }
        }
        ErrorLine { error: answering.error() }
    }
}

/// A role to pick from a menu: what it's called, and what it allows.
#[derive(Clone, PartialEq)]
struct Choice {
    role: RoleRef,
    name: String,
    permissions: models::board::Permissions,
}

/// Every role there is on the board of those in `builtin`, built-in first.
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

/// A member on the page, for someone who changes roles: when they joined,
/// their role (a menu, if you may change it) and Remove.
#[component]
fn MemberRow(
    board: Uuid,
    member: BoardMember,
    is_me: bool,
    choices: Vec<Choice>,
    mine: Access,
    /// Shown above the list, shared by every row.
    error: Signal<Option<String>>,
    onremove: EventHandler<Uuid>,
    onchange: EventHandler<()>,
) -> Element {
    let user = member.user.clone();
    let id = user.id;
    let name = user.display_name().to_owned();
    let mut role = use_signal(|| member.access.role_ref());
    let mut confirming = use_signal(|| false);
    let action = Mutation { busy: use_signal(|| false), error };
    // Not yourself, and only those your role handles.
    let changeable = !is_me && mine.can_handle(&member.access);
    let joined = when_edited(&ago(member.joined_at));
    let options: Vec<Choice> = choices
        .into_iter()
        .filter(|choice| {
            choice.role == member.access.role_ref() || mine.can_grant(Permission::Members, choice.permissions)
        })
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
        action.clear();
        action.run_with(
            api::boards::set_member_role(board, id, to),
            move |()| onchange.call(()),
            move |err| {
                role.set(before);
                Some(format!("Couldn't change their role: {}", error_text(&err)))
            },
        );
    };
    let remove = move |_| {
        action.clear();
        action.run_as("remove them", api::boards::remove_member(board, id), move |()| onremove.call(id));
    };

    rsx! {
        li { class: "settings-member board-member-row",
            Link { class: "settings-who", to: Route::Profile { handle: user.handle() },
                Avatar { user_id: id, url: user.avatar_url.clone(), size: 28 }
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
                    disabled: action.busy(),
                    onchange: pick,
                    for option in options {
                        option { key: "{option.role.value()}", value: option.role.value(), selected: option.role == role(), "{option.name}" }
                    }
                }
                if confirming() {
                    span { class: "settings-confirm",
                        "Take {name} off the board?"
                        ConfirmAction { mutation: action, open: confirming, label: "Remove", on_confirm: remove }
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
                span { class: role_class(&member), "{member.access.role_name}" }
            }
        }
    }
}

/// What people who join start as, for those who change roles.
#[component]
fn DefaultRole(board: Uuid, settings: BoardSettings, mine: Access, onchange: EventHandler<()>) -> Element {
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
        let name =
            names.iter().find(|choice| choice.role == role).map(|choice| choice.name.clone()).unwrap_or_default();
        spawn(async move {
            match api::boards::set_default_role(board, role).await {
                Ok(()) => {
                    saved.set(Some(format!("People who join now start as {name}.")));
                    onchange.call(());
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
            p { class: "settings-hint",
                "Users that join start with this role. "
                Link { to: Route::BoardSettingsPage { id: board, tab: "roles".into() }, "What each role allows" }
            }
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

/// `/boards/<id>/members`: the whole list, and what managing it takes.
#[component]
pub fn BoardMembers(id: Uuid) -> Element {
    let ctx = use_board();
    let board = ctx.board.read().clone();
    let name = board.name.clone();

    rsx! {
        document::Title { "Members · {name} · SandHouse" }
        PaneHeader {
            Link { class: "wk-crumb", to: Route::BoardPage { id },
                Icon { paths: icon::HOME, size: 16 }
                span { class: "wk-crumb-label", "Overview" }
            }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::PEOPLE, size: 16 }
                span { class: "wk-crumb-label", "Members" }
            }
        }
        div { class: "bw-scroll",
            div { class: "board-page board-members-page",
                Members { key: "{id}", board }
            }
        }
    }
}
