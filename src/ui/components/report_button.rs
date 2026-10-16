use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::safety::{REPORT_NOTE_MAX, ReportReason, ReportTarget},
    ui::error_text,
};

/// A quiet "Report" link that opens a small form: a reason, an optional
/// note, send. Reports go to the admins (see `api::admin`); the person
/// reported isn't told who reported them.
#[component]
pub fn ReportButton(kind: ReportTarget, target: Uuid) -> Element {
    let mut open = use_signal(|| false);
    let mut reason = use_signal(|| ReportReason::Spam);
    let mut note = use_signal(String::new);
    let mut sending = use_signal(|| false);
    let mut sent = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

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
        sending.set(true);
        spawn(async move {
            match api::safety::report(kind, target, reason(), note()).await {
                Ok(()) => sent.set(true),
                Err(err) => error.set(Some(error_text(&err))),
            }
            sending.set(false);
        });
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
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            div { class: "report-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: sending(),
                    if sending() { "Sending…" } else { "Send report" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| open.set(false), "Cancel" }
            }
        }
    }
}
