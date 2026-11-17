//! The `wr-*` reader: something long to read, laid out like a docs site.
//! What's around it down the left (`nav`), the text in the middle,
//! "On this page" from its headings on the right, and the pages before and
//! after it at the bottom; where the pane is too narrow for the sides,
//! they fold up above the text. Wiki pages (`pages::public_wiki`, which the
//! board's own wiki uses too) and the help centre (`pages::docs`) both read
//! in it. Styled by `wiki_reader.css`.

use dioxus::prelude::*;

use crate::{
    Route,
    components::icon::{self, Icon},
};
use models::wiki::{self, Heading};

/// Follows links in the text itself without reloading the app, the way
/// `Link` does: those to this site go through the router (sent back over
/// the channel), and those to a heading just scroll there. Others, and
/// clicks meant for a new tab, are left to the browser. Listens on the
/// reader's own element, so it goes when the reader does.
const FOLLOW_JS: &str = r#"
const [id] = await dioxus.recv();
const root = document.getElementById(id);
if (root) {
    root.addEventListener('click', (event) => {
        if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        const link = event.target.closest && event.target.closest('a[href]');
        if (!link || !root.contains(link) || !(link.closest('.markdown') || link.hasAttribute('data-jump'))) return;
        // The text's own links: the editor follows them.
        if (link.closest('.cm-editor')) return;
        const href = link.getAttribute('href');
        if (href.startsWith('#')) {
            const anchor = decodeURIComponent(href.slice(1));
            const to = document.getElementById(anchor);
            if (to) {
                event.preventDefault();
                to.scrollIntoView({ behavior: 'smooth', block: 'start' });
                return;
            }
            // A heading in the text, which the editor has (and maybe
            // not on the page yet: it only draws what's in view).
            const text = root.querySelector('.le-code-mount');
            if (text && text.shGoto && text.shGoto(anchor)) event.preventDefault();
            return;
        }
        if (link.target || link.origin !== location.origin) return;
        event.preventDefault();
        dioxus.send(link.pathname + link.search + link.hash);
    });
}
// Kept open, so the channel stays up while the reader's there.
await new Promise(() => {});
"#;

/// Follows links inside the element with id `root_id` (see `FOLLOW_JS`).
/// Set up once, when the reader mounts.
pub fn use_follow_links(root_id: String) {
    use_effect(move || {
        let root_id = root_id.clone();
        spawn(async move {
            let mut follow = document::eval(FOLLOW_JS);
            if follow.send((root_id,)).is_err() {
                return;
            }
            while let Ok(href) = follow.recv::<String>().await {
                match href.parse::<Route>() {
                    Ok(route) => {
                        navigator().push(route);
                    }
                    Err(_) => {
                        let _ = document::eval("location.href = await dioxus.recv();").send(href);
                    }
                }
            }
        });
    });
}

/// The headings "On this page" lists for a Markdown `body`: down to `###`.
pub fn toc_headings(body: &str) -> Vec<Heading> {
    wiki::headings(body).into_iter().filter(|h| h.level <= 3).collect()
}

/// The page before or after, for the pager.
#[derive(Clone, PartialEq)]
pub struct PagerLink {
    pub to: Route,
    pub title: String,
}

/// The reader around `children` (the title and the text). `nav` is shown
/// twice, down the side and in the fold, labelled `nav_label` there and
/// called `nav_name` on the fold ("Pages", "Pages and contents").
/// "On this page" shows when there's more than one of `headings` (see
/// `toc_headings`); the pager when there's a `prev` or `next`. Links in
/// the text are followed in the app (`use_follow_links`).
#[component]
pub fn ReaderFrame(
    root_id: String,
    nav_label: &'static str,
    nav_name: &'static str,
    nav: Element,
    headings: Vec<Heading>,
    pager_label: &'static str,
    prev: Option<PagerLink>,
    next: Option<PagerLink>,
    children: Element,
) -> Element {
    use_follow_links(root_id.clone());
    let has_toc = headings.len() > 1;

    rsx! {
        div { class: "wr", id: "{root_id}",
            div { class: if has_toc { "wr-grid wr-has-toc" } else { "wr-grid" },
                nav { class: "wr-side wr-side-nav", "aria-label": nav_label, {nav.clone()} }
                article { class: "wr-article",
                    details { class: if has_toc { "wr-fold" } else { "wr-fold wr-fold-nav-only" },
                        summary { class: "wr-fold-summary",
                            Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                            if has_toc { "{nav_name} and contents" } else { "{nav_name}" }
                        }
                        div { class: "wr-fold-body",
                            div { class: "wr-fold-nav", {nav} }
                            if has_toc {
                                div { class: "wr-fold-toc",
                                    p { class: "wr-side-head", "On this page" }
                                    Toc { headings: headings.clone() }
                                }
                            }
                        }
                    }
                    {children}
                    if prev.is_some() || next.is_some() {
                        nav { class: "wr-pager", "aria-label": pager_label,
                            if let Some(prev) = prev {
                                Link { class: "wr-pager-link wr-pager-prev", to: prev.to, rel: "prev",
                                    span { class: "wr-pager-dir", "Previous" }
                                    span { class: "wr-pager-title", "{prev.title}" }
                                }
                            }
                            if let Some(next) = next {
                                Link { class: "wr-pager-link wr-pager-next", to: next.to, rel: "next",
                                    span { class: "wr-pager-dir", "Next" }
                                    span { class: "wr-pager-title", "{next.title}" }
                                }
                            }
                        }
                    }
                }
                if has_toc {
                    aside { class: "wr-side wr-side-toc", "aria-label": "On this page",
                        p { class: "wr-side-head", "On this page" }
                        Toc { headings }
                    }
                }
            }
        }
    }
}

/// "On this page": the headings, as links that scroll to them (see
/// `FOLLOW_JS`), indented by level.
#[component]
fn Toc(headings: Vec<Heading>) -> Element {
    let top = headings.iter().map(|heading| heading.level).min().unwrap_or(1);
    rsx! {
        ul { class: "wr-toc",
            for heading in headings {
                li { key: "{heading.anchor}", class: "wr-toc-level-{heading.level - top}",
                    a { href: "#{heading.anchor}", "data-jump": "true", "{heading.text}" }
                }
            }
        }
    }
}
