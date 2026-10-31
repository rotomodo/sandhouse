//! "Export to PDF" at the top of pages and wiki pages: downloads the page
//! as a PDF, which the server makes (`backend::routes::pdf`, through the
//! PDF service). To print a page, people print the PDF.
//!
//! It fetches the file rather than linking to it, so a failure shows
//! beside the page instead of downloading an error.

use std::{future::Future, pin::Pin};

use dioxus::prelude::*;
use uuid::Uuid;

use super::icon::{self, Icon};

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

/// Fetches the PDF, and hands it to the browser as a download named
/// `name`. The error is the server's, or that it couldn't be reached.
const DOWNLOAD_JS: &str = r#"
const [href, name] = await dioxus.recv();
let res;
try {
  res = await fetch(href, { credentials: "same-origin" });
} catch (_) {
  return "Couldn't reach the server. Check your connection and try again.";
}
if (!res.ok) {
  let message = "";
  try { message = (await res.json()).error || ""; } catch (_) {}
  return message || `Couldn't make the PDF (${res.status}).`;
}
const url = URL.createObjectURL(await res.blob());
const link = document.createElement("a");
link.href = url;
link.download = name;
document.body.appendChild(link);
link.click();
link.remove();
setTimeout(() => URL.revokeObjectURL(url), 60000);
return "";
"#;

/// A download icon, styled by `class` to sit among the other buttons
/// there. `href` is where the PDF comes from (`board_page_pdf`,
/// `public_wiki_page_pdf`), `title` names the file. `before` runs first.
/// The native apps don't have it yet: the web view can't save the file.
#[component]
pub fn PdfButton(
    href: String,
    title: String,
    class: &'static str,
    onerror: EventHandler<String>,
    #[props(default)] before: Option<Before>,
) -> Element {
    let mut busy = use_signal(|| false);
    if cfg!(feature = "native") {
        return rsx! {};
    }
    let label = if busy() { "Exporting…" } else { "Export to PDF" };
    rsx! {
        button {
            class,
            r#type: "button",
            title: label,
            "aria-label": label,
            "aria-busy": busy(),
            disabled: busy(),
            onclick: move |_| {
                let (href, name) = (href.clone(), file_name(&title));
                async move {
                    busy.set(true);
                    if let Some(before) = before {
                        before.call(()).await;
                    }
                    let download = document::eval(DOWNLOAD_JS);
                    let sent = download.send((href, name));
                    let failed = match sent {
                        Ok(()) => download.join::<String>().await.unwrap_or_else(|_| "Couldn't save the PDF.".into()),
                        Err(_) => "Couldn't save the PDF.".into(),
                    };
                    busy.set(false);
                    if !failed.is_empty() {
                        onerror.call(sentence(&failed));
                    }
                }
            },
            Icon { paths: icon::DOWNLOAD, size: 16 }
        }
    }
}

/// `<title>.pdf`, without what file names can't hold.
fn file_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c })
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { "Untitled.pdf".into() } else { format!("{name}.pdf") }
}

/// The server's lower-case error as a sentence.
fn sentence(message: &str) -> String {
    let mut chars = message.trim().chars();
    let mut out: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    out.push_str(chars.as_str());
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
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

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(sentence("PDF export isn't set up on this server"), "PDF export isn't set up on this server.");
        assert_eq!(sentence("couldn't make the PDF; try again in a moment"), "Couldn't make the PDF; try again in a moment.");
    }
}
