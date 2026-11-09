//! Single-key shortcuts, Linear style (`C` to add, `/` to search), for as
//! long as the component using them is on the page. A key counts only when
//! nothing is being typed into (an input, a text area, an editor), no
//! modifier is held, and no menu or dialog is open, so they never get in
//! the way of writing.

use dioxus::prelude::*;

/// What the script listens for, then (anything) when to stop.
const LISTEN: &str = "
    const keys = await dioxus.recv();
    const typing = (el) => el && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));
    const handler = (event) => {
        if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || event.repeat) return;
        if (typing(event.target) || typing(document.activeElement)) return;
        if (document.querySelector(':popover-open, dialog[open]')) return;
        const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
        if (!keys.includes(key)) return;
        event.preventDefault();
        dioxus.send(key);
    };
    document.addEventListener('keydown', handler);
    await dioxus.recv();
    document.removeEventListener('keydown', handler);
";

/// Calls `on_key` with each of `keys` (lowercase letters, or `/`) pressed
/// while the calling component is mounted.
pub fn use_shortcuts(keys: &'static [&'static str], mut on_key: impl FnMut(&str) + 'static) {
    let on_key = use_callback(move |key: String| on_key(&key));
    let eval = use_hook(|| {
        let eval = document::eval(LISTEN);
        let _ = eval.send(keys);
        eval
    });
    use_future(move || {
        let mut eval = eval;
        async move {
            while let Ok(key) = eval.recv::<String>().await {
                on_key.call(key);
            }
        }
    });
    use_drop(move || {
        let _ = eval.send(true);
    });
}
