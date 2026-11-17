//! A setting that's on or off (meetings, MCP): a checkbox that shows the
//! change at once, says so once it's saved, and goes back if it isn't.

use std::{future::Future, pin::Pin};

use dioxus::prelude::*;

use crate::{
    components::{FormStatus, StatusLine},
    error_text,
};

/// Saving a `SettingToggle`'s new value (`true` for on), and whatever
/// else follows from it here.
pub(super) type SaveFuture = Pin<Box<dyn Future<Output = Result<(), HttpError>>>>;

/// The checkbox, with `children` beside it (what it is, in a `strong`, and
/// what it does). `checked` is how it starts; `call` saves a change, then
/// it says `on_msg` or `off_msg`, or why not ("Couldn't change that: …").
#[component]
pub(super) fn SettingToggle(
    checked: bool,
    call: Callback<bool, SaveFuture>,
    on_msg: &'static str,
    off_msg: &'static str,
    children: Element,
) -> Element {
    let mut on = use_signal(|| checked);
    let status = use_signal(|| FormStatus::Idle);
    let toggle = move |event: FormEvent| {
        let next = event.checked();
        on.set(next);
        let save = call.call(next);
        let call = async move {
            let saved = save.await.map_err(|err| format!("Couldn't change that: {}", error_text(&err)));
            if saved.is_err() {
                on.set(!next);
            }
            saved
        };
        FormStatus::run(status, call, move |()| if next { on_msg } else { off_msg });
    };
    rsx! {
        label { class: "settings-check",
            input {
                r#type: "checkbox",
                checked: on(),
                // One change at a time, so a failure puts back the right one.
                disabled: status() == FormStatus::Saving,
                onchange: toggle,
            }
            span { {children} }
        }
        StatusLine { status }
    }
}
