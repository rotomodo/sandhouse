//! Asking before doing something that can't be undone, in place: a button
//! that turns into the question, the button that does it, and Cancel.
//! Also the banner atop something in a board's trash.

use dioxus::prelude::*;

use super::{
    Mutation,
    icon::{self, Icon},
};

/// A button (its children) that asks `prompt` in place, with `label` to go
/// ahead and Cancel. Going ahead calls `on_confirm`, which runs `mutation`;
/// the question goes away once that's done, however it went (the caller
/// shows `mutation`'s error where it fits). While it's out, the button says
/// `busy_label`.
///
/// With `open`, whoever owns that signal opens it, and there's no button of
/// its own (`children` are ignored).
#[component]
pub fn ConfirmAction(
    mutation: Mutation,
    /// The question, in `span.wk-confirm` (or `prompt_class`); none if empty.
    #[props(default, into)]
    prompt: String,
    #[props(default = "wk-confirm")] prompt_class: &'static str,
    /// The button that goes ahead.
    #[props(into)]
    label: String,
    /// What it says while `mutation` is busy; `label` if empty.
    #[props(default, into)]
    busy_label: String,
    /// Red (`button-danger`), or the primary button's color.
    #[props(default = true)]
    danger: bool,
    /// The button that backs out ("Keep", say).
    #[props(default = "Cancel")]
    cancel: &'static str,
    /// The asking button's class, `title` and `aria-label`.
    #[props(default = "button button-ghost button-small")]
    trigger_class: &'static str,
    #[props(default, into)] title: Option<String>,
    #[props(default, into)] aria_label: Option<String>,
    /// Shown before the asking button, but not while asking (Restore,
    /// beside Delete for good).
    #[props(default)]
    before: Option<Element>,
    /// Opened from elsewhere: no asking button here.
    #[props(default)]
    open: Option<Signal<bool>>,
    on_confirm: EventHandler<()>,
    #[props(default)] children: Element,
) -> Element {
    let own = use_signal(|| false);
    let external = open.is_some();
    let mut open = open.unwrap_or(own);
    // Went ahead and waiting for the answer, to close once it comes.
    let mut asked = use_signal(|| false);
    use_effect(move || {
        if asked() && !mutation.busy() {
            asked.set(false);
            open.set(false);
        }
    });

    if !open() {
        if external {
            return rsx! {};
        }
        return rsx! {
            {before}
            button {
                class: trigger_class,
                r#type: "button",
                title,
                "aria-label": aria_label,
                onclick: move |_| open.set(true),
                {children}
            }
        };
    }

    let busy = mutation.busy();
    let button_class = if danger { "button button-danger button-small" } else { "button button-primary button-small" };
    rsx! {
        if !prompt.is_empty() {
            span { class: prompt_class, "{prompt}" }
        }
        button {
            class: button_class,
            r#type: "button",
            disabled: busy,
            onclick: move |_| {
                on_confirm.call(());
                if *mutation.busy.peek() {
                    asked.set(true);
                }
            },
            if busy && !busy_label.is_empty() { "{busy_label}" } else { "{label}" }
        }
        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| open.set(false), "{cancel}" }
    }
}

/// Atop something opened from a board's trash: when it went, and (for
/// those who may delete it) Restore, or Delete for good, which asks
/// `delete_prompt` first. Both run `mutation`; the caller shows its error.
#[component]
pub fn TrashedBanner(
    /// "work item", "deck": "This {noun} was moved to the trash {when}."
    noun: &'static str,
    when: String,
    can_delete: bool,
    #[props(into)] delete_prompt: String,
    mutation: Mutation,
    on_restore: EventHandler<()>,
    on_delete: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "wk-trashed-banner", role: "status",
            Icon { paths: icon::TRASH, size: 16 }
            span { class: "wk-trashed-text", "This {noun} was moved to the trash {when}." }
            if can_delete {
                ConfirmAction {
                    mutation,
                    prompt: delete_prompt,
                    label: "Delete",
                    busy_label: "Deleting…",
                    before: rsx! {
                        button {
                            class: "button button-primary button-small",
                            r#type: "button",
                            disabled: mutation.busy(),
                            onclick: move |_| on_restore.call(()),
                            Icon { paths: icon::RESTORE, size: 14 }
                            "Restore"
                        }
                    },
                    on_confirm: on_delete,
                    "Delete for good"
                }
            }
        }
    }
}
