//! An editor's save status beside its title: "Saving…", "Saved", "Not
//! sent yet", or why a change couldn't be saved. While someone types it
//! flips between "Saving…" and "Saved" every few hundred milliseconds, so
//! it only shows once it has held still (`use_settled`).

use dioxus::{core::Task, prelude::*};

use crate::device_docs::{SaveLine, SaveStatus};

/// How long a save status has to stay the same before it shows, in
/// milliseconds: about a pause in typing.
const SETTLE_MS: u32 = 3_000;

/// `value` once it has stayed the same for `SETTLE_MS`, and `None` while
/// it's changing. With `at_once` (a problem the user should hear about
/// now) it shows straight away. What it starts as shows at once too.
pub(crate) fn use_settled<T: Clone + PartialEq + 'static>(value: T, at_once: bool) -> Option<T> {
    let mut shown = use_signal(|| Some(value.clone()));
    let mut waiting = use_signal(|| None::<Task>);
    use_effect(use_reactive!(|value, at_once| {
        if let Some(task) = waiting.write().take() {
            task.cancel();
        }
        if shown.peek().as_ref() == Some(&value) {
            return;
        }
        if at_once {
            shown.set(Some(value));
            return;
        }
        shown.set(None);
        waiting.set(Some(spawn(async move {
            crate::sleep(SETTLE_MS).await;
            shown.set(Some(value));
            waiting.set(None);
        })));
    }));
    shown()
}

/// Whether `line` says something's wrong (not sent, or refused), which
/// shows without waiting for it to settle.
pub(crate) fn is_urgent(line: &SaveLine) -> bool {
    line.failed() || line.status == SaveStatus::NotSent
}

/// `line` as a `span.{class}` (with `{class}-error` when a change couldn't
/// be saved), once it has settled (`use_settled`); nothing when it says
/// nothing.
#[component]
pub(crate) fn SaveStatusBadge(line: SaveLine, class: &'static str) -> Element {
    let urgent = is_urgent(&line);
    let Some(line) = use_settled(line, urgent) else {
        return rsx! {};
    };
    let text = line.text();
    if text.is_empty() {
        return rsx! {};
    }
    let class = if line.failed() { format!("{class} {class}-error") } else { class.to_owned() };
    rsx! {
        span { class, role: "status", "{text}" }
    }
}
