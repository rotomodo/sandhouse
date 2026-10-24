//! The Access tokens section (`/account/tokens`): how an AI assistant or
//! another tool works in your boards as you, over MCP (docs/guides/mcp.md).
//! Apps that connected by signing in here (OAuth, `models::oauth`) are
//! listed to disconnect; personal access tokens, for tools that can't sign
//! in, are made here, shown once, and revoked here.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::{
        board::BoardSummary,
        oauth::ConnectedApp,
        token::{ApiToken, CreatedToken, NewToken, TokenAccess, TokenBoard, expiry_label},
    },
    ui::{components::ago, error_text},
};

#[component]
pub fn AccessTokens() -> Element {
    let mut tokens = use_signal(Vec::<ApiToken>::new);
    let mut boards = use_signal(Vec::<BoardSummary>::new);
    let mut error = use_signal(|| None::<String>);
    let mut loaded = use_signal(|| false);
    // The token just made, shown once until dismissed.
    let created = use_signal(|| None::<CreatedToken>);

    use_effect(move || {
        spawn(async move {
            match api::tokens::my_tokens().await {
                Ok(list) => tokens.set(list),
                Err(err) => error.set(Some(error_text(&err))),
            }
            if let Ok(Some(mine)) = api::boards::my_boards().await {
                boards.set(mine.boards.into_iter().filter(|board| board.membership.is_member()).collect());
            }
            loaded.set(true);
        });
    });

    rsx! {
        header { class: "account-section-head",
            h1 { "Access tokens" }
            p { "Let an AI assistant or another tool work in your boards as you, over MCP." }
        }
        HowItWorks {}
        ConnectedApps {}
        if let Some(made) = created() {
            Created { made, created }
        }
        NewTokenForm { boards, tokens, created }
        section { class: "card", "aria-labelledby": "tokens-heading",
            h2 { id: "tokens-heading", "Your tokens" }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "Couldn't load your tokens: {err}" }
            } else if !loaded() {
                p { class: "form-hint", "Loading…" }
            } else if tokens.read().is_empty() {
                p { class: "form-hint", "None yet." }
            } else {
                ul { class: "token-list",
                    for token in tokens() {
                        TokenRow { key: "{token.id}", token, tokens }
                    }
                }
            }
        }
    }
}

/// What a token is for, and where it goes.
#[component]
fn HowItWorks() -> Element {
    let url = use_resource(|| async { api::tokens::mcp_url().await.unwrap_or_else(|_| "/mcp".into()) });
    let url = url.read().clone().unwrap_or_else(|| "…/mcp".into());
    rsx! {
        section { class: "card", "aria-labelledby": "mcp-heading",
            h2 { id: "mcp-heading", "Connecting a tool" }
            p { class: "form-hint",
                "An MCP client (Claude, an editor, a script) can read and write pages, work items, flash cards and spaces for you. "
                "It can only do what your role on each board allows, and only on boards whose settings have MCP turned on."
            }
            p { class: "form-hint", "Give it the server's address, and it will send you here to sign in and choose what it may do:" }
            pre { class: "token-code", code { "{url}" } }
            p { class: "form-hint", "In Claude, add it under Settings → Connectors → Add custom connector. With Claude Code:" }
            pre { class: "token-code", code { "claude mcp add --transport http sandhouse {url}" } }
            p { class: "form-hint",
                "Then run /mcp in Claude Code and pick sandhouse to sign in. "
                "For a tool that can't sign in, make a token below and send it as a header: "
            }
            pre { class: "token-code",
                code { "Authorization: Bearer <your token>" }
            }
        }
    }
}

/// The token just made, with its secret, once.
#[component]
fn Created(made: CreatedToken, created: Signal<Option<CreatedToken>>) -> Element {
    let mut created = created;
    let mut copied = use_signal(|| false);
    let secret = made.secret.clone();
    rsx! {
        section { class: "card token-created", role: "status", "aria-labelledby": "created-heading",
            h2 { id: "created-heading", "Your new token: {made.token.name}" }
            p { class: "form-hint", "Copy it now. It won't be shown again; if you lose it, revoke it and make another." }
            pre { class: "token-code token-secret", code { "{made.secret}" } }
            div { class: "token-actions",
                button {
                    class: "button button-primary button-small",
                    r#type: "button",
                    onclick: move |_| {
                        let secret = secret.clone();
                        spawn(async move {
                            let script = format!("await navigator.clipboard.writeText({secret:?}); return true;");
                            copied.set(document::eval(&script).join::<bool>().await.is_ok());
                        });
                    },
                    if copied() { "Copied" } else { "Copy" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| created.set(None), "Done" }
            }
        }
    }
}

#[component]
fn NewTokenForm(boards: Signal<Vec<BoardSummary>>, tokens: Signal<Vec<ApiToken>>, created: Signal<Option<CreatedToken>>) -> Element {
    let mut tokens = tokens;
    let mut created = created;
    let mut name = use_signal(String::new);
    let mut access = use_signal(|| TokenAccess::Read);
    let mut all_boards = use_signal(|| true);
    let mut picked = use_signal(Vec::<Uuid>::new);
    let mut expiry = use_signal(|| Some(90_i64));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let input = NewToken {
            name: name.peek().trim().to_owned(),
            access: *access.peek(),
            boards: if *all_boards.peek() { None } else { Some(picked.peek().clone()) },
            expires_in_days: *expiry.peek(),
        };
        if let Err(err) = input.validate() {
            error.set(Some(capitalized(&err)));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::tokens::create_token(input).await {
                Ok(made) => {
                    tokens.write().insert(0, made.token.clone());
                    created.set(Some(made));
                    name.set(String::new());
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "card", "aria-labelledby": "new-token-heading",
            h2 { id: "new-token-heading", "New token" }
            form { class: "form token-form", onsubmit: submit, novalidate: true,
                label { r#for: "token-name", "Name" }
                input {
                    id: "token-name",
                    r#type: "text",
                    maxlength: NewToken::MAX_NAME as i64,
                    placeholder: "Claude Code on my laptop",
                    autocomplete: "off",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                fieldset { class: "token-fieldset",
                    legend { "What it can do" }
                    for option in TokenAccess::ALL {
                        label { key: "{option.slug()}", class: "settings-check",
                            input {
                                r#type: "radio",
                                name: "token-access",
                                checked: access() == option,
                                onchange: move |_| access.set(option),
                            }
                            span { strong { "{option.label()}" } " {option.description()}" }
                        }
                    }
                }
                fieldset { class: "token-fieldset",
                    legend { "Boards" }
                    label { class: "settings-check",
                        input { r#type: "radio", name: "token-boards", checked: all_boards(), onchange: move |_| all_boards.set(true) }
                        span { strong { "All your boards" } " Including ones you join later." }
                    }
                    label { class: "settings-check",
                        input { r#type: "radio", name: "token-boards", checked: !all_boards(), onchange: move |_| all_boards.set(false) }
                        span { strong { "Only these" } }
                    }
                    if !all_boards() {
                        div { class: "token-boards",
                            if boards.read().is_empty() {
                                p { class: "form-hint", "You aren't on any boards yet." }
                            }
                            for board in boards() {
                                label { key: "{board.id}", class: "settings-check",
                                    input {
                                        r#type: "checkbox",
                                        checked: picked.read().contains(&board.id),
                                        onchange: move |event: FormEvent| {
                                            let mut picked = picked.write();
                                            picked.retain(|id| *id != board.id);
                                            if event.checked() {
                                                picked.push(board.id);
                                            }
                                        },
                                    }
                                    span { "{board.name}" }
                                }
                            }
                        }
                    }
                }
                label { r#for: "token-expiry", "Expires" }
                select {
                    id: "token-expiry",
                    onchange: move |event| expiry.set(event.value().parse::<i64>().ok()),
                    for days in NewToken::EXPIRY_CHOICES {
                        option {
                            key: "{days:?}",
                            value: days.map(|days| days.to_string()).unwrap_or_else(|| "never".into()),
                            selected: expiry() == days,
                            "{expiry_label(days)}"
                        }
                    }
                }
                if let Some(err) = error() {
                    p { class: "form-error", role: "alert", "{err}" }
                }
                div {
                    button { class: "button button-primary", r#type: "submit", disabled: busy(), "Make token" }
                }
            }
        }
    }
}

#[component]
fn TokenRow(token: ApiToken, tokens: Signal<Vec<ApiToken>>) -> Element {
    let mut tokens = tokens;
    let mut confirming = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let id = token.id;
    let boards = boards_label(token.boards.as_deref());
    let used = token.last_used_at.map_or_else(|| "Never used".to_owned(), |at| format!("Used {}", ago_phrase(at)));
    let expires = match token.expires_at {
        _ if token.expired(Utc::now()) => "Expired".to_owned(),
        None => "Never expires".to_owned(),
        Some(at) => format!("Expires {}", at.format("%b %-d, %Y")),
    };

    rsx! {
        li { class: "token-row",
            div { class: "token-info",
                p { class: "token-name",
                    strong { "{token.name}" }
                    span { class: "token-badge", "{token.access.label()}" }
                }
                p { class: "token-meta", code { "{token.prefix}…" } " · {boards}" }
                p { class: "token-meta", "{used} · {expires}" }
                if let Some(err) = error() {
                    p { class: "form-error", role: "alert", "{err}" }
                }
            }
            div { class: "token-actions",
                if confirming() {
                    button {
                        class: "button button-danger button-small",
                        r#type: "button",
                        onclick: move |_| {
                            spawn(async move {
                                match api::tokens::revoke_token(id).await {
                                    Ok(()) => tokens.write().retain(|token| token.id != id),
                                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                                }
                            });
                        },
                        "Revoke"
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Keep" }
                } else {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true), "Revoke…" }
                }
            }
        }
    }
}

/// Apps that connected by signing in here, to see and disconnect.
#[component]
fn ConnectedApps() -> Element {
    let mut apps = use_signal(Vec::<ConnectedApp>::new);
    let mut error = use_signal(|| None::<String>);
    let mut loaded = use_signal(|| false);

    use_effect(move || {
        spawn(async move {
            match api::oauth::connected_apps().await {
                Ok(list) => apps.set(list),
                Err(err) => error.set(Some(error_text(&err))),
            }
            loaded.set(true);
        });
    });

    rsx! {
        section { class: "card", "aria-labelledby": "apps-heading",
            h2 { id: "apps-heading", "Connected apps" }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "Couldn't load your apps: {err}" }
            } else if !loaded() {
                p { class: "form-hint", "Loading…" }
            } else if apps.read().is_empty() {
                p { class: "form-hint", "None yet. Apps you connect by signing in show here." }
            } else {
                ul { class: "token-list",
                    for app in apps() {
                        AppRow { key: "{app.id}", app, apps }
                    }
                }
            }
        }
    }
}

#[component]
fn AppRow(app: ConnectedApp, apps: Signal<Vec<ConnectedApp>>) -> Element {
    let mut apps = apps;
    let mut confirming = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let id = app.id;
    let boards = boards_label(app.boards.as_deref());
    let used = app.last_used_at.map_or_else(|| "Never used".to_owned(), |at| format!("Used {}", ago_phrase(at)));
    let connected = app.connected_at.format("%b %-d, %Y").to_string();

    rsx! {
        li { class: "token-row",
            div { class: "token-info",
                p { class: "token-name",
                    strong { "{app.client_name}" }
                    span { class: "token-badge", "{app.access.label()}" }
                }
                p { class: "token-meta", "{boards}" }
                p { class: "token-meta", "Connected {connected} · {used}" }
                if let Some(err) = error() {
                    p { class: "form-error", role: "alert", "{err}" }
                }
            }
            div { class: "token-actions",
                if confirming() {
                    button {
                        class: "button button-danger button-small",
                        r#type: "button",
                        onclick: move |_| {
                            spawn(async move {
                                match api::oauth::disconnect_app(id).await {
                                    Ok(()) => apps.write().retain(|app| app.id != id),
                                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                                }
                            });
                        },
                        "Disconnect"
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Keep" }
                } else {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true), "Disconnect…" }
                }
            }
        }
    }
}

/// "All your boards", or the boards named.
fn boards_label(boards: Option<&[TokenBoard]>) -> String {
    match boards {
        None => "All your boards".to_owned(),
        Some(boards) => boards.iter().map(|board| board.name.clone().unwrap_or_else(|| "a deleted board".into())).collect::<Vec<_>>().join(", "),
    }
}

fn ago_phrase(at: chrono::DateTime<Utc>) -> String {
    match ago(at) {
        now if now == "just now" => now,
        short if short.ends_with(['m', 'h', 'd']) => format!("{short} ago"),
        date => format!("on {date}"),
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
