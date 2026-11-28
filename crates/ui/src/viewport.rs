//! The part of the screen you can see, for full-screen popups on phones;
//! and whether the phone layout is showing (`use_phone_layout`).
//!
//! iOS doesn't shrink fixed, full-height things for the keyboard: it slides
//! the page up under it instead, taking a popup's header off the top. So
//! this keeps two CSS variables on the root, from the visual viewport:
//! `--vv-h`, how tall the visible part is (less the keyboard), and
//! `--vv-top`, how far iOS has moved it down the page. A popup that sets
//! its `top` and `height` from them (with `100dvh` and `0px` as fallbacks)
//! stays in view, header and all. See study.css's card popup.

use dioxus::prelude::*;

/// The phone layout's media query: narrow, or a phone turned sideways. The
/// same as the CSS's "Phones" blocks (and `swipes.js`'s).
pub(crate) const PHONE_MEDIA: &str = "(max-width: 720px), (max-height: 500px) and (pointer: coarse)";

/// Whether the window is in the phone layout (`PHONE_MEDIA`), kept as it
/// changes, for what Rust leaves out there rather than the CSS hiding it.
/// Before the page says, the iOS app is taken to be a phone and the rest
/// not.
pub(crate) fn use_phone_layout() -> ReadSignal<bool> {
    let mut phone = use_signal(|| cfg!(target_os = "ios"));
    use_future(move || async move {
        let mut watch = document::eval(
            "const query = matchMedia(await dioxus.recv());
             dioxus.send(query.matches);
             query.addEventListener('change', (event) => dioxus.send(event.matches));
             await new Promise(() => {});",
        );
        let _ = watch.send(PHONE_MEDIA);
        while let Ok(now) = watch.recv::<bool>().await {
            if *phone.peek() != now {
                phone.set(now);
            }
        }
    });
    phone.into()
}

/// Starts keeping the variables, once per page load. Called by the shell.
pub(crate) fn use_viewport_vars() {
    use_effect(|| {
        document::eval(
            "if (!window.__shViewport && window.visualViewport) {
                window.__shViewport = true;
                const vv = window.visualViewport;
                const root = document.documentElement.style;
                const update = () => {
                    root.setProperty('--vv-h', `${vv.height}px`);
                    root.setProperty('--vv-top', `${vv.offsetTop}px`);
                };
                vv.addEventListener('resize', update);
                vv.addEventListener('scroll', update);
                update();
            }",
        );
    });
}
