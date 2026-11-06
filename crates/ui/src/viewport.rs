//! The part of the screen you can see, for full-screen popups on phones.
//!
//! iOS doesn't shrink fixed, full-height things for the keyboard: it slides
//! the page up under it instead, taking a popup's header off the top. So
//! this keeps two CSS variables on the root, from the visual viewport:
//! `--vv-h`, how tall the visible part is (less the keyboard), and
//! `--vv-top`, how far iOS has moved it down the page. A popup that sets
//! its `top` and `height` from them (with `100dvh` and `0px` as fallbacks)
//! stays in view, header and all. See study.css's card popup.

use dioxus::prelude::*;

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
