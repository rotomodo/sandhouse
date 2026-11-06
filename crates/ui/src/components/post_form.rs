//! A plain form that posts to one of the server's `/api/...` routes (sign
//! in, sign out, password reset, avatar upload) and lets its redirect
//! decide what's next. On the web that's the browser's doing, so it works
//! before the wasm loads. The native apps have no browser to post it, so
//! they send it from Rust (`ui::native::use_form_submit`), and say under
//! the form when it didn't go through (offline, say), which the browser
//! would show a page of its own for.

use dioxus::prelude::*;

#[component]
pub fn PostForm(
    /// The route on the server, like `/api/auth/login`.
    action: &'static str,
    #[props(into, default)] class: String,
    #[props(into, default)] id: String,
    /// For forms with a file in them.
    #[props(default)]
    multipart: bool,
    children: Element,
) -> Element {
    let id = (!id.is_empty()).then_some(id);
    #[cfg(feature = "native")]
    {
        let _ = multipart;
        let sending = super::use_mutation();
        let submit = crate::native::use_form_submit(action, sending);
        rsx! {
            // `aria-busy` dims its submit button meanwhile (native.css).
            form { class, id, "aria-busy": sending.busy(), onsubmit: submit,
                {children}
                super::ErrorLine { error: sending.error() }
            }
        }
    }
    #[cfg(not(feature = "native"))]
    {
        let enctype = multipart.then_some("multipart/form-data");
        rsx! {
            form { class, id, method: "post", action, enctype, {children} }
        }
    }
}
