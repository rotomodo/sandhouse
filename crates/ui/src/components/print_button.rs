//! A button that prints what's on screen, through the browser's print
//! dialog (which also saves it as a PDF). How the page looks on paper is
//! `print.css`: just the page, without the app around it.

use dioxus::prelude::*;

use super::icon::{self, Icon};

/// Ends any typing first: a block being edited shows its Markdown, and
/// leaving it renders it again (and saves). Then prints once that's drawn.
const PRINT_JS: &str = r#"
document.activeElement?.blur?.();
setTimeout(() => window.print(), 150);
"#;

/// A printer icon, styled by `class` to sit among the other buttons there.
#[component]
pub fn PrintButton(class: &'static str) -> Element {
    rsx! {
        button {
            class,
            r#type: "button",
            title: "Print, or save as PDF",
            "aria-label": "Print",
            onclick: move |_| {
                document::eval(PRINT_JS);
            },
            Icon { paths: icon::PRINTER, size: 16 }
        }
    }
}
