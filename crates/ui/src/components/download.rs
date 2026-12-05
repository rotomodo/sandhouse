//! Downloads, the same from every page: a file from the server
//! (`download`), something made in the page (`save_text`), or a link to a
//! file (`DownloadLink`).
//!
//! Something made in the page that isn't text (a PNG) comes as base64
//! (`save_base64`).
//!
//! The browser fetches the file and hands it over as a download, so a
//! failure shows beside the button instead of downloading an error. The
//! apps' web views can't save files, so there it's `native::download`:
//! fetched from Rust, kept in the Downloads folder and shown in the file
//! manager (on iOS, the share sheet).
//!
//! Errors come back as sentences, ready to show.

use dioxus::prelude::*;

/// What a file name can't hold on one system or another: folders' slashes,
/// what Windows refuses, and control characters.
pub(crate) fn unsafe_in_names(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

/// `<title>.<extension>`, without what file names can't hold: a page's
/// PDF, a sketch's PNG.
pub(crate) fn file_name(title: &str, extension: &str) -> String {
    let name: String = title.chars().map(|c| if unsafe_in_names(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() { "Untitled" } else { &name };
    format!("{name}.{extension}")
}

/// Fetches `href` (`/api/...`) and saves it as `name` (in the apps, the
/// server's name for it comes first).
pub async fn download(href: &str, name: &str) -> Result<(), String> {
    #[cfg(feature = "native")]
    let done = crate::native::download::download(href, name).await;
    #[cfg(not(feature = "native"))]
    let done = web::download(href, name).await;
    done.map_err(|err| sentence(&err))
}

/// Saves `text`, made in the page, as a file named `name` of type `mime`.
pub async fn save_text(name: &str, mime: &str, text: String) -> Result<(), String> {
    #[cfg(feature = "native")]
    let done = {
        let _ = mime;
        crate::native::download::save(name, text.into_bytes()).await
    };
    #[cfg(not(feature = "native"))]
    let done = web::save_text(name, mime, text).await;
    done.map_err(|err| sentence(&err))
}

/// Saves `data`, base64 made in the page (a PNG from a canvas), as a file
/// named `name` of type `mime`.
pub async fn save_base64(name: &str, mime: &str, data: String) -> Result<(), String> {
    #[cfg(feature = "native")]
    let done = {
        use base64::Engine;
        let _ = mime;
        match base64::engine::general_purpose::STANDARD.decode(data.as_bytes()) {
            Ok(bytes) => crate::native::download::save(name, bytes).await,
            Err(_) => Err("couldn't save it".to_owned()),
        }
    };
    #[cfg(not(feature = "native"))]
    let done = web::save_base64(name, mime, data).await;
    done.map_err(|err| sentence(&err))
}

/// A link to a file on the server. In the browser, a plain link: `open`
/// shows it in a new tab, otherwise it downloads as `name`. In the apps,
/// where the web view can't follow it, a click fetches it instead: kept
/// in Downloads, or with `open`, shown in the system's viewer. A failure
/// goes to `onerror`.
#[component]
pub fn DownloadLink(
    href: String,
    name: String,
    class: &'static str,
    #[props(default)] open: bool,
    #[props(into, default)] title: Option<String>,
    onerror: EventHandler<String>,
    children: Element,
) -> Element {
    let (target, rel, save_as) =
        if open { (Some("_blank"), Some("noopener"), None) } else { (None, None, Some(name.clone())) };
    #[cfg(feature = "native")]
    let onclick = {
        let (href, name) = (href.clone(), name.clone());
        move |event: MouseEvent| {
            event.prevent_default();
            let (href, name) = (href.clone(), name.clone());
            spawn(async move {
                let done = if open {
                    crate::native::download::open(&href, &name).await.map_err(|err| sentence(&err))
                } else {
                    download(&href, &name).await
                };
                if let Err(err) = done {
                    onerror.call(err);
                }
            });
        }
    };
    #[cfg(not(feature = "native"))]
    let onclick = {
        let _ = onerror;
        move |_: MouseEvent| {}
    };
    rsx! {
        a { class, href, title, target, rel, download: save_as, onclick, {children} }
    }
}

/// An error (the server's are lower case) as a sentence.
pub(crate) fn sentence(message: &str) -> String {
    let mut chars = message.trim().chars();
    let mut out: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    out.push_str(chars.as_str());
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(not(feature = "native"))]
mod web {
    use dioxus::prelude::*;

    /// Fetches the file, and hands it to the browser as a download named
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
  return message || `Couldn't download it (${res.status}).`;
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

    /// Hands `text` to the browser as a download.
    const SAVE_JS: &str = r#"
const [name, type, text] = await dioxus.recv();
const url = URL.createObjectURL(new Blob([text], { type }));
const link = document.createElement("a");
link.href = url;
link.download = name;
document.body.appendChild(link);
link.click();
link.remove();
setTimeout(() => URL.revokeObjectURL(url), 60000);
return "";
"#;

    /// Hands base64 to the browser as a download.
    const SAVE_BASE64_JS: &str = r#"
const [name, type, data] = await dioxus.recv();
const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
const url = URL.createObjectURL(new Blob([bytes], { type }));
const link = document.createElement("a");
link.href = url;
link.download = name;
document.body.appendChild(link);
link.click();
link.remove();
setTimeout(() => URL.revokeObjectURL(url), 60000);
return "";
"#;

    pub async fn save_base64(name: &str, mime: &str, data: String) -> Result<(), String> {
        run(SAVE_BASE64_JS, (name, mime, data)).await
    }

    pub async fn download(href: &str, name: &str) -> Result<(), String> {
        run(DOWNLOAD_JS, (href, name)).await
    }

    pub async fn save_text(name: &str, mime: &str, text: String) -> Result<(), String> {
        run(SAVE_JS, (name, mime, text)).await
    }

    /// Runs a script that answers "" when it worked, or why not.
    async fn run(script: &str, args: impl serde::Serialize) -> Result<(), String> {
        let eval = document::eval(script);
        eval.send(args).map_err(|_| "Couldn't save it".to_owned())?;
        match eval.join::<String>().await {
            Ok(failed) if failed.is_empty() => Ok(()),
            Ok(failed) => Err(failed),
            Err(_) => Err("Couldn't save it".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{file_name, sentence};

    #[test]
    fn files_are_named_after_what_they_hold() {
        assert_eq!(file_name("Notes", "pdf"), "Notes.pdf");
        assert_eq!(file_name("a/b: \"c\"", "png"), "a b c.png");
        assert_eq!(file_name("  ", "pdf"), "Untitled.pdf");
    }

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(sentence("PDF export isn't set up on this server"), "PDF export isn't set up on this server.");
        assert_eq!(
            sentence("couldn't make the PDF; try again in a moment"),
            "Couldn't make the PDF; try again in a moment."
        );
    }
}
