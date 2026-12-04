//! The plumbing every button and form that calls the server needs: being
//! busy while it's out, and saying why when it fails.
//!
//! - `use_mutation` and `Mutation::run`: busy meanwhile, then what to do
//!   with the answer, or the error, ready for an `ErrorLine`.
//! - `ErrorLine`: that error under the form, if there is one.
//! - `SaveButton`: a form's Save, saying "Saved" (faint, off) while
//!   there's nothing to save.
//! - `FormStatus`, `StatusLine` and `SubmitButton`: for forms that also
//!   say what happened ("Email changed."); `FormStatus::run` sends their
//!   call.
//! - `PasswordField`: a password's label, box and hint.
//!
//! Not Dioxus's `use_action`: it turns errors into `CapturedError`, losing
//! `HttpError::status`, which some buttons need (signed out → sign in).

use std::future::Future;

use dioxus::prelude::*;

use crate::error_text;
use models::auth::{PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS};

/// A call to the server from a button or form: whether it's out, and why
/// the last one failed. `Copy`, so handlers can share it.
#[derive(Clone, Copy, PartialEq)]
pub struct Mutation {
    pub busy: Signal<bool>,
    pub error: Signal<Option<String>>,
}

/// A `Mutation`, idle, with no error.
pub fn use_mutation() -> Mutation {
    Mutation { busy: use_signal(|| false), error: use_signal(|| None) }
}

impl Mutation {
    /// Whether a call is out (for `disabled`, and "Saving…" labels).
    pub fn busy(&self) -> bool {
        (self.busy)()
    }

    /// Why the last call failed, if it did.
    pub fn error(&self) -> Option<String> {
        (self.error)()
    }

    /// Shows `message` as the error, for checks made before calling.
    pub fn fail(mut self, message: impl Into<String>) {
        self.error.set(Some(message.into()));
    }

    pub fn clear(mut self) {
        self.error.set(None);
    }

    /// Sends `call`, busy until it answers; then `on_ok` with its answer
    /// (the error cleared), or the error says why. Ignored while one is
    /// already out. `busy` is cleared before `on_ok`, which may set it again
    /// to stay disabled (while leaving the page, say). `call` may fail with
    /// a server function's `HttpError` or a sentence (`String`): see
    /// `MutationError`.
    pub fn run<T: 'static, E: MutationError>(
        self,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) + 'static,
    ) {
        self.run_with(call, on_ok, |err| Some(err.sentence()));
    }

    /// `run`, with the error as "Couldn't {what}: {why}".
    pub fn run_as<T: 'static, E: MutationError>(
        self,
        what: impl std::fmt::Display + 'static,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) + 'static,
    ) {
        self.run_with(call, on_ok, move |err| Some(format!("Couldn't {what}: {}", err.sentence())));
    }

    /// `run`, with `on_err` turning the error into what to show (`None`
    /// for nothing: it was dealt with, say by going to sign in).
    pub fn run_with<T: 'static, E: MutationError>(
        mut self,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) + 'static,
        on_err: impl FnOnce(E) -> Option<String> + 'static,
    ) {
        self.start(
            call,
            move |value| {
                self.busy.set(false);
                on_ok(value);
                std::future::ready(())
            },
            on_err,
        );
    }

    /// `run`, with an `on_ok` that waits on something too (fetching the
    /// side panel again, `ctx.fetch_nav().await`): busy until it's done.
    pub fn run_then<T: 'static, E: MutationError, F: Future<Output = ()> + 'static>(
        mut self,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) -> F + 'static,
    ) {
        self.start(
            call,
            move |value| async move {
                on_ok(value).await;
                self.busy.set(false);
            },
            |err| Some(err.sentence()),
        );
    }

    /// Busy, `call`, then `on_ok` (which clears `busy` itself) or the error.
    fn start<T: 'static, E: MutationError, F: Future<Output = ()> + 'static>(
        mut self,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) -> F + 'static,
        on_err: impl FnOnce(E) -> Option<String> + 'static,
    ) {
        if *self.busy.peek() {
            return;
        }
        self.busy.set(true);
        spawn(async move {
            match call.await {
                Ok(value) => {
                    self.error.set(None);
                    on_ok(value).await;
                }
                Err(err) => {
                    self.busy.set(false);
                    crate::haptics::play(crate::haptics::Haptic::Error);
                    self.error.set(on_err(err));
                }
            }
        });
    }
}

/// What a `Mutation`'s call can fail with, and the sentence it shows: a
/// server function's `HttpError` (its message), or a `String` that already
/// is one (a context method's, a check's).
pub trait MutationError: 'static {
    fn sentence(&self) -> String;
}

impl MutationError for HttpError {
    fn sentence(&self) -> String {
        error_text(self)
    }
}

impl MutationError for String {
    fn sentence(&self) -> String {
        self.clone()
    }
}

/// Fits the textarea whose id is sent to its text, for browsers without
/// CSS's `field-sizing: content` (give the textarea that too). Its CSS
/// `max-height`, if any, still caps it.
const FIT_TO_TEXT: &str = "const el = document.getElementById(await dioxus.recv());
if (el && !CSS.supports('field-sizing', 'content')) {
    el.style.height = 'auto';
    el.style.height = (el.scrollHeight + el.offsetHeight - el.clientHeight) + 'px';
}";

/// Grows or shrinks the textarea `id` to its text. Call it once it's drawn
/// and whenever its text changes.
pub fn fit_to_text(id: &str) {
    let eval = document::eval(FIT_TO_TEXT);
    let _ = eval.send(id);
}

/// An error under a form or beside a button, read out when it shows;
/// nothing when `error` is `None`. A `span` with `inline`.
#[component]
pub fn ErrorLine(
    error: Option<String>,
    #[props(default = "form-error")] class: &'static str,
    #[props(default)] inline: bool,
) -> Element {
    let Some(error) = error else {
        return rsx! {};
    };
    if inline {
        rsx! { span { class, role: "alert", "{error}" } }
    } else {
        rsx! { p { class, role: "alert", "{error}" } }
    }
}

/// Where a form that says when it's saved is at.
#[derive(Clone, Debug, PartialEq)]
pub enum FormStatus {
    Idle,
    Saving,
    Saved(&'static str),
    Failed(String),
}

impl FormStatus {
    /// Sends `call`, `Saving` until it answers; then `Saved` with what
    /// `on_ok` makes of the answer ("Email changed."), or `Failed` with why
    /// not. Ignored while one is already out.
    pub fn run<T: 'static, E: MutationError>(
        mut status: Signal<FormStatus>,
        call: impl Future<Output = Result<T, E>> + 'static,
        on_ok: impl FnOnce(T) -> &'static str + 'static,
    ) {
        if *status.peek() == FormStatus::Saving {
            return;
        }
        status.set(FormStatus::Saving);
        spawn(async move {
            match call.await {
                Ok(value) => status.set(FormStatus::Saved(on_ok(value))),
                Err(err) => {
                    crate::haptics::play(crate::haptics::Haptic::Error);
                    status.set(FormStatus::Failed(err.sentence()));
                }
            }
        });
    }

    /// Why it failed, if it did: for an `ErrorLine` under a form whose
    /// `SaveButton` says when it's saved.
    pub fn error(&self) -> Option<String> {
        match self {
            FormStatus::Failed(message) => Some(message.clone()),
            _ => None,
        }
    }
}

/// "Saved" or why not, under a form with a `FormStatus`.
#[component]
pub fn StatusLine(status: Signal<FormStatus>) -> Element {
    match status() {
        FormStatus::Saved(message) => rsx! { p { class: "form-saved", role: "status", "{message}" } },
        FormStatus::Failed(message) => rsx! { p { class: "form-error", role: "alert", "{message}" } },
        FormStatus::Idle | FormStatus::Saving => rsx! {},
    }
}

/// A form's primary button, "Saving…" while its `FormStatus` is.
#[component]
pub fn SubmitButton(status: Signal<FormStatus>, disabled: bool, label: &'static str) -> Element {
    let saving = status() == FormStatus::Saving;
    rsx! {
        button {
            class: "button button-primary",
            r#type: "submit",
            disabled: saving || disabled,
            if saving { "Saving…" } else { "{label}" }
        }
    }
}

/// The button that saves a form: "Saving…" while `busy`, and faint and off,
/// saying "Saved", while there's nothing to save (`dirty` false). In place
/// of a "Saved" line beside it: failures still go in an `ErrorLine`.
/// A submit button, unless it has an `onclick`.
#[component]
pub fn SaveButton(
    #[props(default)] busy: bool,
    /// Something's changed since it was last saved. Forms that make
    /// something new leave it on.
    #[props(default = true)]
    dirty: bool,
    /// Off for another reason too.
    #[props(default)]
    disabled: bool,
    #[props(into, default = "Save".to_owned())] label: String,
    #[props(into, default = "Saving…".to_owned())] busy_label: String,
    #[props(default)] small: bool,
    onclick: Option<EventHandler<MouseEvent>>,
) -> Element {
    let saved = !dirty && !busy;
    let class = match (small, saved) {
        (false, false) => "button button-primary",
        (false, true) => "button button-primary button-saved",
        (true, false) => "button button-primary button-small",
        (true, true) => "button button-primary button-small button-saved",
    };
    rsx! {
        button {
            class,
            r#type: if onclick.is_some() { "button" } else { "submit" },
            disabled: busy || saved || disabled,
            onclick: move |event| {
                if let Some(onclick) = onclick {
                    onclick.call(event);
                }
            },
            if busy {
                "{busy_label}"
            } else if saved {
                "Saved"
            } else {
                "{label}"
            }
        }
    }
}

/// A password's label and box, and `hint` under it (tied to it for screen
/// readers). `new` for one being chosen (at least `PASSWORD_MIN_CHARS`,
/// and the browser offers to make one up); the current one otherwise.
/// `name` for a form that posts it; `value` for one that sends it from
/// here, kept in step with what's typed (`oninput` hears it too).
#[component]
pub fn PasswordField(
    id: &'static str,
    #[props(into)] label: String,
    #[props(default)] new: bool,
    /// Can be left empty (there's another way to confirm).
    #[props(default)]
    optional: bool,
    name: Option<&'static str>,
    hint: Option<String>,
    value: Option<Signal<String>>,
    oninput: Option<EventHandler<String>>,
) -> Element {
    let described = hint.is_some().then(|| format!("{id}-hint"));
    rsx! {
        label { r#for: id, "{label}" }
        input {
            id,
            r#type: "password",
            name,
            autocomplete: if new { "new-password" } else { "current-password" },
            minlength: new.then(|| PASSWORD_MIN_CHARS.to_string()),
            maxlength: "{PASSWORD_MAX_CHARS}",
            "aria-describedby": described,
            required: !optional,
            value: value.map(|value| value()),
            oninput: move |event| {
                if let Some(mut value) = value {
                    value.set(event.value());
                }
                if let Some(oninput) = oninput {
                    oninput.call(event.value());
                }
            },
        }
        if let Some(hint) = hint {
            p { id: "{id}-hint", class: "form-hint", "{hint}" }
        }
    }
}
