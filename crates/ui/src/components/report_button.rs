use dioxus::prelude::*;
use uuid::Uuid;

use models::safety::{REPORT_NOTE_MAX, ReportReason, ReportTarget};
use crate::components::{ErrorLine, use_mutation};

/// A quiet "Report" link that opens a small form: a reason, an optional
/// note, send. Reports go to the admins (see `api::admin`); the person
/// reported isn't told who reported them. With `open`, the form shows from
/// the start (opened elsewhere, like a message's bar), and `oncancel`
/// hears it closed.
#[component]
pub fn ReportButton(
    kind: ReportTarget,
    target: Uuid,
    #[props(default)] open: bool,
    oncancel: Option<EventHandler<()>>,
) -> Element {
    let mut open = use_signal(|| open);
    let mut reason = use_signal(|| ReportReason::Spam);
    let mut note = use_signal(String::new);
    let send = use_mutation();
    let mut sent = use_signal(|| false);

    if sent() {
        return rsx! {
            span { class: "report-sent", role: "status", "Thanks for reporting. We'll take a look." }
        };
    }
    if !open() {
        return rsx! {
            button { class: "report-link", r#type: "button", onclick: move |_| open.set(true), "Report" }
        };
    }

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        send.run(api::safety::report(kind, target, reason(), note()), move |()| sent.set(true));
    };
    let what = kind.label().to_lowercase();
    let reason_id = format!("report-reason-{target}");
    let note_id = format!("report-note-{target}");

    rsx! {
        form { class: "report-form form", onsubmit: submit,
            p { class: "report-title", "Report this {what}" }
            label { r#for: "{reason_id}", "What's wrong?" }
            select {
                id: "{reason_id}",
                onchange: move |evt| {
                    if let Some(picked) = ReportReason::from_slug(&evt.value()) {
                        reason.set(picked);
                    }
                },
                for option in ReportReason::ALL {
                    option { value: option.slug(), selected: option == reason(), "{option.label()}" }
                }
            }
            label { r#for: "{note_id}", "Anything else we should know? (optional)" }
            textarea {
                id: "{note_id}",
                rows: "2",
                maxlength: "{REPORT_NOTE_MAX}",
                value: "{note}",
                oninput: move |evt| note.set(evt.value()),
            }
            if kind == ReportTarget::Message {
                p { class: "form-hint", "SandHouse's admins will see this message to review it." }
            }
            ErrorLine { error: send.error() }
            div { class: "report-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: send.busy(),
                    if send.busy() { "Sending…" } else { "Send report" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| {
                        open.set(false);
                        if let Some(oncancel) = oncancel {
                            oncancel.call(());
                        }
                    }, "Cancel" }
            }
        }
    }
}
