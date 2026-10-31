//! The CodeMirror Markdown editor, Obsidian style: the text stays Markdown,
//! shown styled as it's typed, with its marks (`## `, `**`, a link's URL)
//! hidden but where the cursor is. It's replacing the block editor
//! (`Editing`) a stage at a time; until it does everything that one does,
//! it's off unless switched on (`use_code_editor`, `set_code_editor`).
//!
//! The editor itself is JavaScript (`crates/ui/js/src/markdown/`, bundled
//! into `assets/markdown/`), run through `cm_bridge.js`. This side owns the
//! text, and takes the same props as `LiveEditor`, with the same promise
//! about outside changes (`on_shown`): one that comes while there's typing
//! it hasn't heard yet waits for it.

use dioxus::{document::Eval, prelude::*};
use serde::{Deserialize, Serialize};

use super::PLACEHOLDER;
use crate::components::markdown::{Markdown, WikiMarkdown};

const BRIDGE: &str = include_str!("cm_bridge.js");
const MODULES: Asset = asset!("/assets/markdown", AssetOptions::folder());
/// Where the switch is kept, on this device.
const SWITCH_KEY: &str = "sandhouse.code-editor";

/// What the bridge is told.
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToJs<'a> {
    Init { mount: &'a str, base: String, text: &'a str, placeholder: &'a str },
    Offer { text: &'a str },
    Start,
    Destroy,
}

/// What it says.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromJs {
    Ready,
    Typed { text: String },
    Shown { text: String },
    Leave,
    Failed { message: String },
}

/// Whether this device uses this editor: `None` until it's been read from
/// the browser's storage.
static SWITCH: GlobalSignal<Option<bool>> = Signal::global(|| None);

/// Whether to use this editor rather than the block one. Off on the server
/// and until the browser says.
pub fn use_code_editor() -> bool {
    use_effect(|| {
        if SWITCH.peek().is_none() {
            spawn(async {
                let on = document::eval(&format!("return localStorage.getItem({SWITCH_KEY:?}) === '1'"))
                    .join::<bool>()
                    .await
                    .unwrap_or(false);
                *SWITCH.write() = Some(on);
            });
        }
    });
    SWITCH().unwrap_or(false)
}

/// Switches this editor on or off, on this device.
pub fn set_code_editor(on: bool) {
    let script = match on {
        true => format!("localStorage.setItem({SWITCH_KEY:?}, '1')"),
        false => format!("localStorage.removeItem({SWITCH_KEY:?})"),
    };
    document::eval(&script);
    *SWITCH.write() = Some(on);
}

#[component]
pub(super) fn CodeEditor(
    id: String,
    source: String,
    on_change: EventHandler<String>,
    on_leave: EventHandler<()>,
    wiki_links: Option<Vec<(String, String)>>,
    start: Option<Signal<u64>>,
    on_shown: Option<EventHandler<String>>,
) -> Element {
    let mount = format!("{id}-cm");
    let mut js = use_signal(|| None::<Eval>);
    let mut ready = use_signal(|| false);
    let mut failed = use_signal(|| None::<String>);
    // The text the editor was last known to show: what it started with, or
    // last said it typed or took in.
    let mut known = use_signal(|| source.clone());

    {
        let mount = mount.clone();
        let text = source.clone();
        use_hook(move || {
            let eval = document::eval(BRIDGE);
            let _ = eval.send(ToJs::Init { mount: &mount, base: MODULES.to_string(), text: &text, placeholder: PLACEHOLDER });
            js.set(Some(eval));
            spawn(async move {
                let mut eval = eval;
                while let Ok(msg) = eval.recv::<FromJs>().await {
                    match msg {
                        FromJs::Ready => ready.set(true),
                        FromJs::Typed { text } => {
                            known.set(text.clone());
                            on_change.call(text);
                        }
                        FromJs::Shown { text } => {
                            known.set(text.clone());
                            if let Some(on_shown) = on_shown {
                                on_shown.call(text);
                            }
                        }
                        FromJs::Leave => on_leave.call(()),
                        FromJs::Failed { message } => failed.set(Some(message)),
                    }
                }
            });
        });
    }

    // A change from outside: offered, and taken in unless there's typing on
    // its way, which comes back first.
    use_effect(use_reactive!(|source| {
        if source != *known.peek()
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Offer { text: &source });
        }
    }));

    // Enter in a page's title: to the top of the text. Counted from where
    // it was when the editor opened.
    let opened_at = use_hook(|| start.map(|start| *start.peek()));
    use_effect(move || {
        if let (Some(start), Some(opened_at)) = (start, opened_at)
            && start() != opened_at
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Start);
        }
    });

    use_drop(move || {
        if let Some(js) = *js.peek() {
            let _ = js.send(ToJs::Destroy);
        }
    });

    rsx! {
        div { id: "{id}", class: "le le-code",
            // CodeMirror's, run by the bridge; never by Dioxus.
            div { id: "{mount}", class: "le-code-mount markdown", hidden: !ready() }
            // Until it's in: the text as it reads.
            if !ready() {
                match wiki_links {
                    Some(links) => rsx! { WikiMarkdown { source: source.clone(), links, empty: PLACEHOLDER } },
                    None => rsx! { Markdown { source: source.clone(), empty: PLACEHOLDER } },
                }
            }
            if let Some(message) = failed() {
                p { class: "form-error", "The editor couldn't load ({message}). Reload the page to try again." }
            }
        }
    }
}
