//! "Export to PDF" at the top of pages and wiki pages: downloads the page
//! as a PDF, which the server makes (`backend::routes::pdf`, through the
//! PDF service). To print a page, people print the PDF.
//!
//! It fetches the file rather than linking to it (`components::download`),
//! so a failure shows beside the page instead of downloading an error, and
//! the apps save it themselves.

use std::{future::Future, pin::Pin};

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    DropdownAction,
    download::download,
    icon::{self, Icon},
};

/// A board's page, or a wiki page on its board.
pub fn board_page_pdf(board: Uuid, page: Uuid) -> String {
    format!("/api/boards/{board}/pages/{page}/pdf")
}

/// A public wiki's page.
pub fn public_wiki_page_pdf(space: Uuid, page: Uuid) -> String {
    format!("/api/wikis/{space}/pages/{page}/pdf")
}

/// Something to finish before exporting, like saving what's being typed.
pub type Before = Callback<(), Pin<Box<dyn Future<Output = ()>>>>;

/// A download icon, styled by `class` to sit among the other buttons
/// there. `href` is where the PDF comes from (`board_page_pdf`,
/// `public_wiki_page_pdf`), `title` names the file. `before` runs first.
#[component]
pub fn PdfButton(
    href: String,
    title: String,
    class: &'static str,
    onerror: EventHandler<String>,
    #[props(default)] before: Option<Before>,
) -> Element {
    let busy = use_signal(|| false);
    let label = if busy() { "Exporting…" } else { "Export to PDF" };
    rsx! {
        button {
            class,
            r#type: "button",
            title: label,
            "aria-label": label,
            "aria-busy": busy(),
            disabled: busy(),
            onclick: move |_| export(href.clone(), title.clone(), before, onerror, busy),
            Icon { paths: icon::DOWNLOAD, size: 16 }
        }
    }
}

/// `PdfButton` as a `Dropdown`'s item, for where the buttons fold into a
/// menu (phones).
#[component]
pub fn PdfMenuItem(
    href: String,
    title: String,
    onerror: EventHandler<String>,
    #[props(default)] before: Option<Before>,
) -> Element {
    let busy = use_signal(|| false);
    rsx! {
        DropdownAction {
            icon: icon::DOWNLOAD,
            label: if busy() { "Exporting…" } else { "Export to PDF" },
            onclick: move |()| export(href.clone(), title.clone(), before, onerror, busy),
        }
    }
}

/// Downloads the PDF at `href` as `<title>.pdf`, once `before` is done;
/// `busy` meanwhile, and not again while it is.
fn export(href: String, title: String, before: Option<Before>, onerror: EventHandler<String>, mut busy: Signal<bool>) {
    if busy() {
        return;
    }
    busy.set(true);
    spawn(async move {
        if let Some(before) = before {
            before.call(()).await;
        }
        let done = download(&href, &file_name(&title)).await;
        busy.set(false);
        if let Err(err) = done {
            onerror.call(err);
        }
    });
}

/// `<title>.pdf`, without what file names can't hold.
fn file_name(title: &str) -> String {
    let name: String =
        title
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { "Untitled.pdf".into() } else { format!("{name}.pdf") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_after_the_page() {
        assert_eq!(file_name("Notes"), "Notes.pdf");
        assert_eq!(file_name("a/b: \"c\""), "a b c.pdf");
        assert_eq!(file_name("  "), "Untitled.pdf");
    }
}
