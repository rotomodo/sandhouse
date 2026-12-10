//! People: every signed-up account, newest first, narrowed by a search and
//! the filters down the side (Django's changelist); and each account's own
//! page. Read-only, but for lifting a suspension.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{NOT_ADMIN, PageHead, When, day, exact, reports::SuspendedRow, sources::SourceName};
use crate::{
    Route,
    cache::loaded,
    components::{
        Avatar, ErrorLine, ago,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
};
use models::admin::{
    AccountStatus, AdminBoard, AdminUser, AdminUserDetail, SignInWay, Since, SourceFilter, USERS_PAGE, UserFilter,
};

/// The Users page's address: each filter as its slug, empty for none.
#[derive(Clone, Debug, Default, PartialEq)]
struct Query {
    q: String,
    source: String,
    sign_in: String,
    status: String,
    joined: String,
}

impl Query {
    fn route(self) -> Route {
        let Query { q, source, sign_in, status, joined } = self;
        Route::AdminUsers { q, source, sign_in, status, joined }
    }

    /// What the server gets and the filters show as picked; what doesn't
    /// read as a filter is dropped.
    fn filter(&self) -> UserFilter {
        UserFilter::parse(&self.q, &self.source, &self.sign_in, &self.status, &self.joined).unwrap_or_default()
    }
}

/// `/admin/users`.
#[component]
pub fn AdminUsers(q: String, source: String, sign_in: String, status: String, joined: String) -> Element {
    let query = Query { q, source, sign_in, status, joined };
    let tags = use_resource(|| async { api::admin::source_tags().await.map_err(|err| error_text(&err)) });
    let mut typed = use_signal(|| query.q.clone());
    // Typing goes into the box; following a filter link puts its search there.
    use_effect(use_reactive!(|query| typed.set(query.q.clone())));

    let search = {
        let query = query.clone();
        move |evt: FormEvent| {
            evt.prevent_default();
            navigator().push(Query { q: typed().trim().to_owned(), ..query.clone() }.route());
        }
    };
    let filtered = !query.filter().is_empty();
    let tags = tags.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().flatten().unwrap_or_default();
    // A new address starts the list again, "Show more" and all.
    let key = format!("{query:?}");

    rsx! {
        PageHead { title: "Users", trail: vec![(super::users_route(), "Users")] }
        div { class: "admin-changelist",
            div { class: "admin-changelist-main",
                div { class: "admin-toolbar",
                    form { class: "search admin-search", role: "search", onsubmit: search,
                        Icon { paths: icon::SEARCH, size: 16 }
                        input {
                            r#type: "search",
                            placeholder: "Email or username",
                            "aria-label": "Search accounts",
                            value: "{typed}",
                            oninput: move |evt| typed.set(evt.value()),
                        }
                    }
                    if filtered {
                        Link { class: "admin-clear", to: super::users_route(), "Clear filters" }
                    }
                }
                UserList { key: "{key}", filter: query.filter() }
            }
            aside { class: "admin-filters", "aria-label": "Filters",
                h2 { "Filter" }
                FilterGroup {
                    title: "Source",
                    choices: std::iter::once((SourceFilter::UNTAGGED.to_owned(), "No tag".to_owned()))
                        .chain(tags.into_iter().map(|(tag, n)| {
                            let label = format!("{tag} ({n})");
                            (tag, label)
                        }))
                        .map(|(slug, label)| (Query { source: slug.clone(), ..query.clone() }.route(), label, query.source == slug))
                        .collect(),
                    all: Query { source: String::new(), ..query.clone() }.route(),
                    any_picked: !query.source.is_empty(),
                }
                FilterGroup {
                    title: "Sign-in",
                    choices: SignInWay::ALL
                        .iter()
                        .map(|way| (Query { sign_in: way.slug().to_owned(), ..query.clone() }.route(), way.label().to_owned(), query.sign_in == way.slug()))
                        .collect(),
                    all: Query { sign_in: String::new(), ..query.clone() }.route(),
                    any_picked: SignInWay::from_slug(&query.sign_in).is_some(),
                }
                FilterGroup {
                    title: "Status",
                    choices: AccountStatus::ALL
                        .iter()
                        .map(|status| (Query { status: status.slug().to_owned(), ..query.clone() }.route(), status.label().to_owned(), query.status == status.slug()))
                        .collect(),
                    all: Query { status: String::new(), ..query.clone() }.route(),
                    any_picked: AccountStatus::from_slug(&query.status).is_some(),
                }
                FilterGroup {
                    title: "Joined",
                    choices: Since::ALL
                        .iter()
                        .map(|since| (Query { joined: since.slug().to_owned(), ..query.clone() }.route(), since.label().to_owned(), query.joined == since.slug()))
                        .collect(),
                    all: Query { joined: String::new(), ..query.clone() }.route(),
                    any_picked: Since::from_slug(&query.joined).is_some(),
                }
            }
        }
    }
}

/// One of the filters down the side: "All", then each choice, the picked
/// one marked.
#[component]
fn FilterGroup(title: &'static str, choices: Vec<(Route, String, bool)>, all: Route, any_picked: bool) -> Element {
    rsx! {
        section { class: "admin-filter",
            h3 { "By {title.to_lowercase()}" }
            ul {
                li {
                    Link { class: if any_picked { "" } else { "admin-filter-on" }, to: all, "All" }
                }
                for (to, label, picked) in choices {
                    li { key: "{label}",
                        Link {
                            class: if picked { "admin-filter-on" } else { "" },
                            "aria-current": if picked { "true" } else { "false" },
                            to,
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

/// The accounts `filter` lets through, a page at a time.
#[component]
fn UserList(filter: UserFilter) -> Element {
    let first = {
        let filter = filter.clone();
        use_resource(move || list(filter.clone(), None))
    };
    // Pages after the first, from "Show more".
    let mut more = use_signal(Vec::<AdminUser>::new);
    let mut exhausted = use_signal(|| false);
    let load_more = use_mutation();

    let page = match loaded(first, "load accounts") {
        Err(shown) => return shown,
        Ok(None) => return rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(page)) => page,
    };
    let full_page = |len: usize| i64::try_from(len).is_ok_and(|len| len >= USERS_PAGE);
    let has_more = full_page(page.len()) && !exhausted();
    let rows: Vec<AdminUser> = page.into_iter().chain(more.read().iter().cloned()).collect();
    let oldest = rows.last().map(|row| row.created_at);
    let shown = rows.len();

    let show_more = move |_| {
        let Some(before) = oldest else { return };
        load_more.clear();
        load_more.run(list_call(filter.clone(), Some(before)), move |next: Option<Vec<AdminUser>>| {
            let next = next.unwrap_or_default();
            if !full_page(next.len()) {
                exhausted.set(true);
            }
            more.write().extend(next);
        });
    };

    rsx! {
        if rows.is_empty() {
            p { class: "form-hint", "No accounts found." }
        } else {
            p { class: "admin-count",
                if has_more { "{shown} shown, newest first" } else if shown == 1 { "1 account" } else { "{shown} accounts" }
            }
            div { class: "admin-table-wrap",
                table { class: "admin-table",
                    thead {
                        tr {
                            th { scope: "col", "Account" }
                            th { scope: "col", "Joined" }
                            th { scope: "col", "Source" }
                            th { scope: "col", "Sign-in" }
                            th { scope: "col", "Using it for" }
                            th { scope: "col", class: "admin-num", "Boards" }
                            th { scope: "col", "Last sign-in" }
                        }
                    }
                    tbody {
                        for account in rows {
                            UserRow { key: "{account.user.id}", account }
                        }
                    }
                }
            }
        }
        if has_more {
            button { class: "button button-ghost admin-more", r#type: "button", disabled: load_more.busy(), onclick: show_more,
                "Show more"
            }
        }
        ErrorLine { error: load_more.error() }
    }
}

async fn list(
    filter: UserFilter,
    before: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<Option<Vec<AdminUser>>, String> {
    list_call(filter, before).await.map_err(|err| error_text(&err))
}

/// `api::admin::list_users` with `filter` as the address has it.
fn list_call(
    filter: UserFilter,
    before: Option<chrono::DateTime<chrono::Utc>>,
) -> impl Future<Output = Result<Option<Vec<AdminUser>>, HttpError>> {
    api::admin::list_users(
        filter.text.unwrap_or_default(),
        filter.source.map(|source| source.slug().to_owned()).unwrap_or_default(),
        filter.sign_in.map(|way| way.slug().to_owned()).unwrap_or_default(),
        filter.status.map(|status| status.slug().to_owned()).unwrap_or_default(),
        filter.joined.map(|since| since.slug().to_owned()).unwrap_or_default(),
        before,
    )
}

#[component]
fn UserRow(account: AdminUser) -> Element {
    let joined = account.created_at;
    rsx! {
        tr {
            td { Who { account: account.clone(), link: true } }
            td { When { at: joined, text: day(joined) } }
            td { SourceName { source: account.source.clone(), link: true } }
            td { "{sign_in(&account)}" }
            td {
                if let Some(intent) = account.intent {
                    div { "{intent.label()}" }
                }
                if let Some(who) = member_and_school(&account) {
                    div { class: "form-hint", "{who}" }
                }
            }
            td { class: "admin-num", "{account.boards}" }
            td {
                match account.last_sign_in {
                    Some(at) => rsx! { When { at, text: ago(at) } },
                    None => rsx! { span { class: "form-hint", "—" } },
                }
            }
        }
    }
}

/// Avatar, username (to the account's admin page with `link`), email and
/// badges.
#[component]
fn Who(account: AdminUser, link: bool) -> Element {
    let user = &account.user;
    let name = match &user.username {
        Some(name) => rsx! { "{name}" },
        None => rsx! { span { class: "form-hint", "No username" } },
    };
    rsx! {
        div { class: "admin-who",
            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 28 }
            div { class: "admin-who-text",
                if link {
                    Link { class: "admin-who-name", to: Route::AdminUserPage { user: user.id }, {name} }
                } else {
                    span { class: "admin-who-name", {name} }
                }
                span { class: "admin-email", "{account.email}" }
                Badges { account: account.clone() }
            }
        }
    }
}

#[component]
fn Badges(account: AdminUser) -> Element {
    rsx! {
        span { class: "admin-badges",
            if account.is_superuser {
                span { class: "admin-badge", "Admin" }
            }
            if account.suspended {
                span { class: "admin-badge admin-badge-bad", "Suspended" }
            }
            if !account.email_verified {
                span { class: "admin-badge admin-badge-warn", "Unverified" }
            }
            if account.verified_student() {
                span { class: "admin-badge admin-badge-ok", "Student ✓" }
            }
        }
    }
}

/// `/admin/users/:user`: one account in full.
#[component]
pub fn AdminUserPage(user: Uuid) -> Element {
    let mut resource = use_resource(use_reactive!(|user| async move {
        api::admin::user_detail(user).await.map_err(|err| error_text(&err))
    }));
    match loaded(resource, "load this account") {
        Err(shown) => shown,
        Ok(None) => rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(detail)) => rsx! { Detail { detail, on_change: move |_| resource.restart() } },
    }
}

#[component]
fn Detail(detail: AdminUserDetail, on_change: EventHandler<()>) -> Element {
    let account = &detail.account;
    let user = &account.user;
    let name = user.display_name().to_owned();
    let using_for = account.intent.map(|intent| intent.label()).unwrap_or("—");
    let who = member_and_school(account).unwrap_or_else(|| "—".to_owned());

    rsx! {
        PageHead { title: "{name}", trail: vec![(super::users_route(), "Users"), (Route::AdminUserPage { user: user.id }, "Account")],
            Link { class: "button button-ghost button-small", to: Route::Profile { handle: user.handle() }, "View profile" }
        }
        div { class: "admin-detail",
            div { class: "admin-detail-who", Who { account: account.clone(), link: false } }
            if account.suspended {
                ul { class: "blocked-list",
                    SuspendedRow { id: user.id, name: name.clone(), since: String::new(), on_done: on_change }
                }
            }
            Fieldset { legend: "Account",
                Field { label: "Email",
                    "{account.email} "
                    span { class: "form-hint", if account.email_verified { "(verified)" } else { "(not verified)" } }
                }
                Field { label: "Joined", "{exact(account.created_at)}" }
                Field { label: "Sign-in", "{sign_in(account)}" }
                Field { label: "Last sign-in",
                    match account.last_sign_in {
                        Some(at) => rsx! { When { at, text: ago(at) } },
                        None => rsx! { "—" },
                    }
                }
                Field { label: "Active sessions", "{detail.sessions}" }
            }
            Fieldset { legend: "Sign-up",
                Field { label: "Source", SourceName { source: account.source.clone(), link: true } }
                Field { label: "Using it for", "{using_for}" }
                Field { label: "I'm a…", "{who}" }
                if let Some(bio) = &detail.bio {
                    Field { label: "Bio", span { class: "admin-pre", "{bio}" } }
                }
            }
            Fieldset { legend: "Activity",
                Field { label: "Friends", "{detail.friends}" }
                Field { label: "Posts", "{detail.posts}" }
                Field { label: "Reports about them", "{detail.reports_about}" }
                Field { label: "Reports they made", "{detail.reports_made}" }
            }
            section { class: "admin-fieldset",
                h2 { "Boards ({detail.boards.len()})" }
                if detail.boards.is_empty() {
                    p { class: "form-hint", "None." }
                } else {
                    div { class: "admin-table-wrap",
                        table { class: "admin-table",
                            thead {
                                tr {
                                    th { scope: "col", "Board" }
                                    th { scope: "col", "Role" }
                                    th { scope: "col", class: "admin-num", "Members" }
                                    th { scope: "col", "Joined" }
                                    th { scope: "col", "Last visit" }
                                }
                            }
                            tbody {
                                for board in detail.boards.clone() {
                                    BoardRow { key: "{board.id}", board }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn BoardRow(board: AdminBoard) -> Element {
    rsx! {
        tr {
            td { Link { to: Route::BoardPage { id: board.id }, "{board.name}" } }
            td { "{board.role.label()}" }
            td { class: "admin-num", "{board.members}" }
            td {
                match board.joined_at {
                    Some(at) => rsx! { When { at, text: day(at) } },
                    None => rsx! { span { class: "form-hint", "Asked to join" } },
                }
            }
            td {
                match board.last_visited_at {
                    Some(at) => rsx! { When { at, text: ago(at) } },
                    None => rsx! { span { class: "form-hint", "—" } },
                }
            }
        }
    }
}

/// A group of fields under a heading, Django's fieldset.
#[component]
fn Fieldset(legend: &'static str, children: Element) -> Element {
    rsx! {
        section { class: "admin-fieldset",
            h2 { "{legend}" }
            dl { class: "admin-fields", {children} }
        }
    }
}

#[component]
fn Field(label: &'static str, children: Element) -> Element {
    rsx! {
        div { class: "admin-field",
            dt { "{label}" }
            dd { {children} }
        }
    }
}

/// "Password, Google".
fn sign_in(account: &AdminUser) -> String {
    account
        .sign_in
        .iter()
        .map(|way| SignInWay::from_slug(way).map_or(way.as_str(), |way| way.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// "Student · Rice University", from their Find people profile.
fn member_and_school(account: &AdminUser) -> Option<String> {
    match (account.member, &account.school) {
        (Some(member), Some(school)) => Some(format!("{} · {school}", member.label())),
        (Some(member), None) => Some(member.label().to_owned()),
        (None, Some(school)) => Some(school.clone()),
        (None, None) => None,
    }
}
