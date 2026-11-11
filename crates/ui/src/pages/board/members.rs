//! Who's on a board, each with their role: `MembersList`, a scrolling list
//! sorted by role (or by who joined last), a page at a time. Where there's
//! room it sits beside the overview (`overview.rs`, board.css); where
//! there isn't, the overview shows the owner and admins as faces
//! (`MembersSummary`) and a link to `/boards/<id>/members`
//! (`BoardMembers`), which is the same list on a page of its own.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, use_board};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine,
        icon::{self, Icon},
    },
    error_text,
};
use models::{
    board::{BoardMember, MEMBERS_PAGE, MemberOrder, Permission, Role},
    user::PublicUser,
};

/// The list as loaded so far. `Copy`, for handlers to hold; made by
/// `use_members`.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MembersState {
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
pub(super) fn use_members(board: Uuid) -> MembersState {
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
    pub(super) fn reload(self) {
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
}

/// The list: a header with the count and the order, then a row each (their
/// face, name and role), then Show more while there may be more. With
/// `manage` (the viewer's role has `Permission::Members`), a link to change
/// roles in the board's settings. Takes what it needs as props: outsiders
/// on a public board see it too, without the board's context.
#[component]
pub(super) fn MembersList(state: MembersState, count: usize, manage: bool) -> Element {
    let id = state.board;
    let order = (state.order)();
    let list = state.list.read();

    rsx! {
        section { class: "card board-members", "aria-labelledby": "board-members-title",
            div { class: "board-members-head",
                h2 { id: "board-members-title",
                    "Members"
                    span { class: "board-members-count", "{count}" }
                }
                div { class: "board-members-sort", role: "group", "aria-label": "Sort members",
                    for (choice, label) in [(MemberOrder::Role, "Role"), (MemberOrder::Recent, "Recent")] {
                        button {
                            key: "{label}",
                            class: if order == choice { "board-members-sort-on" },
                            r#type: "button",
                            "aria-pressed": order == choice,
                            onclick: move |_| state.sort(choice),
                            "{label}"
                        }
                    }
                }
            }
            ErrorLine { error: (state.error)() }
            ul { class: "board-members-list",
                for member in list.iter() {
                    li { key: "{member.user.id}",
                        Link { class: "board-person", to: Route::Profile { handle: member.user.handle() },
                            Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 28 }
                            span { class: "board-person-name", "{member.user.display_name()}" }
                            span { class: role_class(member), "{member.access.role_name}" }
                        }
                    }
                }
            }
            if (state.more)() {
                button {
                    class: "button button-ghost button-small board-members-more",
                    r#type: "button",
                    disabled: (state.loading)(),
                    onclick: move |_| state.load_more(),
                    if (state.loading)() { "Loading…" } else { "Show more" }
                }
            }
            if manage {
                Link { class: "board-members-manage", to: Route::BoardSettingsPage { id, tab: "members".into() },
                    Icon { paths: icon::GEAR, size: 14 }
                    "Change roles"
                }
            }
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

/// Where the list doesn't fit beside the overview: the owner and admins as
/// faces, and the way to everyone (`BoardMembers`, for members only).
#[component]
pub(super) fn MembersSummary(state: MembersState, count: usize, manage: bool, owner: PublicUser) -> Element {
    let id = state.board;
    // The list's first page, by role, has them first; until it's in, the
    // owner, whom the board already knows.
    let leaders: Vec<_> = {
        let list = state.list.read();
        let found: Vec<_> = list
            .iter()
            .filter(|member| {
                member.access.custom_role.is_none() && matches!(member.access.role, Role::Owner | Role::Admin)
            })
            .map(|member| member.user.clone())
            .collect();
        if found.is_empty() { vec![owner] } else { found }
    };

    rsx! {
        section { class: "card board-members-summary", "aria-label": "Members",
            ul { class: "board-members-faces",
                for user in leaders.iter().take(8) {
                    li { key: "{user.id}",
                        Link { to: Route::Profile { handle: user.handle() }, title: "{user.display_name()}",
                            "aria-label": "{user.display_name()}",
                            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 32 }
                        }
                    }
                }
            }
            Link { class: "button button-ghost button-small", to: Route::BoardMembers { id },
                Icon { paths: icon::PEOPLE, size: 14 }
                if manage { "Manage members" } else { "All members" }
                span { class: "board-members-count", "{count}" }
            }
        }
    }
}

/// `/boards/<id>/members`: the list on a page of its own, where the
/// overview has no room beside it.
#[component]
pub fn BoardMembers(id: Uuid) -> Element {
    let ctx = use_board();
    let (name, count) = {
        let board = ctx.board.read();
        (board.name.clone(), board.members.len())
    };
    let manage = ctx.can(Permission::Members);
    let state = use_members(id);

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
                MembersList { state, count, manage }
            }
        }
    }
}
