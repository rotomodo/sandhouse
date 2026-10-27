//! A plain form that posts to one of the server's `/api/...` routes (sign
//! in, sign out, password reset, avatar upload) and lets its redirect
//! decide what's next. On the web that's the browser's doing, so it works
//! before the wasm loads. The native apps have no browser to post it, so
//! they send it from Rust (`ui::native::use_form_submit`).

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
        let submit = crate::ui::native::use_form_submit(action);
        rsx! {
            form { class, id, onsubmit: submit, {children} }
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
