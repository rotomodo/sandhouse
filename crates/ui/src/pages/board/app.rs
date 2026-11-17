//! `/boards/<id>/s/<space>` for an app space: the board's own app, one HTML
//! file, run in a sandboxed frame (see `models::app`).
//!
//! The frame gets `allow-scripts` but not `allow-same-origin`, so it runs
//! with an opaque origin: it can't read our cookies, our page or our API,
//! and calls it makes to the site go without anyone signed in. What it can
//! reach is `sandhouse` (`models::app::BRIDGE`), which posts messages to
//! this page; `app.js` hands them to `serve` here, which makes the call as
//! the viewer, with their permissions, and answers. When the gateway says
//! the space has changed (every few seconds while it can't), this page also
//! checks whether what the app keeps has, and if so tells the frame
//! (`onChange`).
//!
//! A bar above the frame says it's the board's own app, since it can draw
//! anything, a sign-in form included. Those who can set up spaces edit the
//! HTML here; anyone else just uses it.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{PaneHeader, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use models::{
    app::{App, AppEntry, MAX_SOURCE, STARTER, validate_source, with_bridge},
    board::Permission,
    gateway::Topic,
    space::Space,
};
use crate::{
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        ErrorLine, LoadError,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
    gateway::use_topic,
    shell::use_me,
};

/// The page's half of the bridge.
const PAGE_JS: &str = include_str!("app.js");

/// How often to check whether what the app keeps has changed while the
/// gateway isn't saying, in milliseconds.
const POLL_MS: u32 = 4_000;

#[component]
pub fn AppSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let can_write = ctx.can_in(space_id, Permission::Spaces);
    let board_name = ctx.board.read().name.clone();
    // The source being edited, while the editor's open.
    let mut draft = use_signal(|| None::<String>);
    // What was saved here since it loaded, in place of what loaded.
    let mut saved = use_signal(|| None::<Option<App>>);
    // Saving it; also what goes wrong in the ⋯ menu.
    let saving = use_mutation();

    // An app seen before shows at once, from the cache, and is fetched
    // again here.
    let loaded = use_cached(
        (board, space_id),
        |(_, space)| CacheKey::App(*space),
        |_| true,
        |(board, space_id)| async move { api::apps::get_app(board, space_id).await.map_err(|err| error_text(&err)) },
    )?;
    let app: Result<Option<App>, String> = match saved() {
        Some(app) => Ok(app),
        None => match &loaded.result {
            Some(found) => found.clone(),
            None => Ok(None),
        },
    };
    // Shown from the cache: fetched again at once, and shown in its place
    // only if it changed (a new source restarts the frame).
    let stale = loaded.stale.then(|| app.clone().ok().flatten());
    use_future(move || {
        let shown = stale.clone();
        async move {
            let Some(shown) = shown else { return };
            if let Ok(fresh) = api::apps::get_app(board, space_id).await
                && saved.peek().is_none()
                && fresh != shown
            {
                saved.set(Some(fresh));
            }
        }
    });
    // What's saved here or fetched since is what's kept, so coming back
    // shows the latest.
    let cache = use_cache();
    use_effect(move || {
        if let Some(app) = saved() {
            cache.put(CacheKey::App(space_id), app);
        }
    });

    let save = move |source: String| {
        if saving.busy() {
            return;
        }
        if let Err(err) = validate_source(&source) {
            saving.fail(err);
            return;
        }
        saving.run_as("save it", api::apps::save_app(board, space_id, source.clone()), move |version| {
            let app = (!source.trim().is_empty()).then(|| App {
                space_id,
                source,
                version,
                updated_at: chrono::Utc::now(),
                updated_by: None,
            });
            saved.set(Some(app));
            draft.set(None);
            // The overview's "not written yet" changes.
            ctx.refresh_nav();
        });
    };

    let current_source = app.as_ref().ok().cloned().flatten().map(|app| app.source);
    let actions = rsx! {
        SpaceActions { space: space.clone(), place: "head", onerror: move |err| saving.fail(err) }
        if can_write {
            if let Some(text) = draft() {
                button { class: "button button-ghost button-small", r#type: "button", disabled: saving.busy(),
                    onclick: move |_| { draft.set(None); saving.clear(); },
                    "Cancel"
                }
                button { class: "button button-primary button-small", r#type: "button", disabled: saving.busy(),
                    onclick: move |_| save(text.clone()),
                    if saving.busy() { "Saving…" } else { "Save" }
                }
            } else if let Some(source) = current_source.clone() {
                button { class: "button button-ghost button-small", r#type: "button",
                    onclick: move |_| draft.set(Some(source.clone())),
                    Icon { paths: icon::PENCIL, size: 14 }
                    "Edit app"
                }
            }
        }
    };

    let body = match (&app, draft()) {
        (_, Some(text)) => rsx! {
            AppEditor { text, busy: saving.busy(),
                onchange: move |text| draft.set(Some(text)),
                onsave: save,
            }
        },
        (Err(err), None) => rsx! { LoadError { what: "open this app", err } },
        (Ok(None), None) => rsx! {
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::APP, size: 24 } }
                    h2 { "No app here yet" }
                    p {
                        "A custom app is a small web page of your board's own: a scoreboard, a poll, a "
                        "planner, a game. It's one HTML file, and it can keep what people enter, shared by "
                        "everyone on the board."
                    }
                    if can_write {
                        p {
                            "Start from the example, write your own, or ask an AI assistant connected to this "
                            "board (Settings, then MCP) to write it for you with its "
                            code { "set_app" }
                            " tool."
                        }
                        div { class: "ap-empty-actions",
                            button { class: "button button-primary button-small", r#type: "button",
                                onclick: move |_| draft.set(Some(STARTER.to_owned())),
                                "Start from the example"
                            }
                            button { class: "button button-ghost button-small", r#type: "button",
                                onclick: move |_| draft.set(Some(String::new())),
                                "Start from nothing"
                            }
                        }
                    } else {
                        p { "Someone who can set up spaces on this board can write it." }
                    }
                }
            }
        },
        (Ok(Some(found)), None) => rsx! {
            div { class: "ap-bar", role: "note",
                Icon { paths: icon::APP, size: 14 }
                span { "A custom app made on {board_name}. It can't see your account or the rest of SandHouse." }
            }
            AppFrame { space_id, source: found.source.clone() }
        },
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader { actions,
            SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
            span { "{space.title}" }
        }
        ErrorLine { error: saving.error(), class: "feed-note feed-error ap-error" }
        {body}
    }
}

/// The HTML being edited, and what `sandhouse` offers.
#[component]
fn AppEditor(text: String, busy: bool, onchange: EventHandler<String>, onsave: EventHandler<String>) -> Element {
    let size = text.len();
    let current = text.clone();
    rsx! {
        div { class: "ap-editor",
            div { class: "ap-source",
                textarea {
                    class: "ap-textarea",
                    spellcheck: "false",
                    "aria-label": "The app's HTML",
                    placeholder: "<!doctype html>\n<html>\n  …\n</html>",
                    value: "{text}",
                    disabled: busy,
                    oninput: move |event| onchange.call(event.value()),
                    onkeydown: move |event| {
                        let modifiers = event.modifiers();
                        if (modifiers.ctrl() || modifiers.meta()) && event.key() == Key::Character("s".into()) {
                            event.prevent_default();
                            onsave.call(current.clone());
                        }
                    },
                }
                div { class: "ap-source-foot",
                    span { "{size / 1024} of {MAX_SOURCE / 1024} KB" }
                    button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                        onclick: move |_| onchange.call(STARTER.to_owned()),
                        "Replace with the example"
                    }
                }
            }
            aside { class: "ap-help",
                h2 { "Writing an app" }
                p {
                    "One HTML file, with its styles and scripts inside it. It runs sandboxed: it can't see "
                    "anyone's account or the rest of SandHouse. Scripts from CDNs and calls to other sites work."
                }
                p { "It talks to the board through " code { "sandhouse" } ", where every call returns a promise:" }
                dl {
                    dt { code { "get(key)" } }
                    dd { "The value kept under a key, or null." }
                    dt { code { "set(key, value)" } }
                    dd { "Keeps any JSON value under a key, for everyone on the board." }
                    dt { code { "delete(key)" } }
                    dd { "Forgets a key." }
                    dt { code { "list(prefix)" } }
                    dd { "Every key starting with prefix: " code { "{{ key, value, updatedAt, updatedBy }}" } ", by key." }
                    dt { code { "me()" } }
                    dd { code { "{{ id, username, canEdit }}" } ": who's using it, and whether they may change things." }
                    dt { code { "board()" } }
                    dd { code { "{{ id, name }}" } }
                    dt { code { "onChange(callback)" } }
                    dd { "Calls back with every entry when anyone changes something (it's checked every few seconds)." }
                }
                p {
                    "Changing what's kept needs the board's edit permission; for anyone without it, "
                    code { "set" } " and " code { "delete" } " fail with a message to show them."
                }
                p { class: "ap-help-limits",
                    "Keys up to 200 characters; values up to 64 KB of JSON; 2,000 keys and 4 MB per app. "
                    span { class: "for-mouse", "Save with Ctrl or ⌘ S." }
                }
            }
        }
    }
}

/// The frame, and the page's half of its bridge.
#[component]
fn AppFrame(space_id: Uuid, source: String) -> Element {
    let ctx = use_board();
    let me = use_me();
    // Only in the browser, so the server's render doesn't carry the HTML
    // twice, and the frame starts once the bridge can listen.
    let mut shown = use_signal(|| false);
    use_effect(move || shown.set(true));
    let frame_id = format!("ap-frame-{space_id}");
    let news = use_topic(Topic::Space(space_id));

    let bridge_id = frame_id.clone();
    use_future(move || {
        let frame_id = bridge_id.clone();
        let me = me.clone();
        async move {
            let mut eval = document::eval(PAGE_JS);
            // The frame's id comes first (app.js).
            if eval.send(frame_id).is_err() {
                return;
            }
            let out = eval;
            let board = ctx.id();
            let who = Who {
                me: MeOut {
                    id: me.as_ref().map(|me| me.id.to_string()).unwrap_or_default(),
                    username: me.and_then(|me| me.username),
                    can_edit: ctx.can_in(space_id, Permission::Edit),
                },
                board: BoardOut { id: board.to_string(), name: ctx.board.peek().name.clone() },
            };
            let serve = async move {
                while let Ok(request) = eval.recv::<Request>().await {
                    let reply = serve(board, space_id, &who, request).await;
                    let _ = out.send(reply);
                }
            };
            let watch = async move {
                let mut last = api::apps::app_data_stamp(board, space_id).await.ok();
                loop {
                    news.changed(POLL_MS).await;
                    let Ok(now) = api::apps::app_data_stamp(board, space_id).await else { continue };
                    if last == Some(now) {
                        continue;
                    }
                    if let Ok(entries) = api::apps::app_data_list(board, space_id, String::new()).await {
                        last = Some(now);
                        let _ = out.send(Change {
                            tag: 1,
                            event: "change",
                            entries: entries.into_iter().map(EntryOut::from).collect(),
                        });
                    }
                }
            };
            futures_util::future::join(serve, watch).await;
        }
    });

    rsx! {
        div { class: "ap-frame-wrap",
            if shown() {
                iframe {
                    id: "{frame_id}",
                    class: "ap-frame",
                    title: "Custom app",
                    // What the frame may do: run scripts and forms, open
                    // links in new tabs (which leave the sandbox) and
                    // download files. Never `allow-same-origin` (it would
                    // make the frame part of the site) or
                    // `allow-top-navigation`. A literal, so it's part of the
                    // element from the start, before `srcdoc` loads.
                    "sandbox": "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads",
                    "referrerpolicy": "no-referrer",
                    srcdoc: with_bridge(&source),
                }
            }
        }
    }
}

/// A call from the frame, as `app.js` passes it on.
#[derive(Deserialize)]
struct Request {
    id: f64,
    op: String,
    key: Option<String>,
    value: Option<String>,
    prefix: Option<String>,
}

/// The answer to a call.
#[derive(Serialize)]
struct Reply {
    #[serde(rename = "__sandhouse")]
    tag: u8,
    id: f64,
    ok: bool,
    result: Out,
    error: Option<String>,
}

/// What a call gives back.
#[derive(Serialize)]
#[serde(untagged)]
enum Out {
    Nothing,
    Entry(EntryOut),
    Entries(Vec<EntryOut>),
    Me(MeOut),
    Board(BoardOut),
}

/// Something changed in what the app keeps: here's all of it.
#[derive(Serialize)]
struct Change {
    #[serde(rename = "__sandhouse")]
    tag: u8,
    event: &'static str,
    entries: Vec<EntryOut>,
}

/// An entry, as the frame sees it: the value still JSON text (the bridge
/// parses it), and who by their username.
#[derive(Serialize)]
struct EntryOut {
    key: String,
    value: String,
    #[serde(rename = "updatedAt")]
    updated_at: String,
    #[serde(rename = "updatedBy")]
    updated_by: Option<String>,
}

impl From<AppEntry> for EntryOut {
    fn from(entry: AppEntry) -> Self {
        EntryOut {
            key: entry.key,
            value: entry.value,
            updated_at: entry.updated_at.to_rfc3339(),
            updated_by: entry.updated_by.and_then(|user| user.username),
        }
    }
}

#[derive(Clone, Serialize)]
struct MeOut {
    id: String,
    username: Option<String>,
    #[serde(rename = "canEdit")]
    can_edit: bool,
}

#[derive(Clone, Serialize)]
struct BoardOut {
    id: String,
    name: String,
}

/// Who's using the app, and where.
struct Who {
    me: MeOut,
    board: BoardOut,
}

/// Does what the frame asked, as the viewer.
async fn serve(board: Uuid, space: Uuid, who: &Who, request: Request) -> Reply {
    let key = || request.key.clone().unwrap_or_default();
    let result = match request.op.as_str() {
        "get" => api::apps::app_data_get(board, space, key())
            .await
            .map(|found| found.map_or(Out::Nothing, |entry| Out::Entry(entry.into()))),
        "set" => api::apps::app_data_set(board, space, key(), request.value.clone().unwrap_or_default())
            .await
            .map(|()| Out::Nothing),
        "delete" => api::apps::app_data_delete(board, space, key()).await.map(|()| Out::Nothing),
        "list" => api::apps::app_data_list(board, space, request.prefix.clone().unwrap_or_default())
            .await
            .map(|entries| Out::Entries(entries.into_iter().map(EntryOut::from).collect())),
        "me" => Ok(Out::Me(who.me.clone())),
        "board" => Ok(Out::Board(who.board.clone())),
        other => {
            return Reply { tag: 1, id: request.id, ok: false, result: Out::Nothing, error: Some(format!("sandhouse has no {other}")) };
        }
    };
    match result {
        Ok(result) => Reply { tag: 1, id: request.id, ok: true, result, error: None },
        Err(err) => Reply { tag: 1, id: request.id, ok: false, result: Out::Nothing, error: Some(error_text(&err)) },
    }
}
