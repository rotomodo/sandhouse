//! A LaTeX space's library of references: what its documents can cite.
//! Found by DOI, arXiv id or title (Crossref, arXiv, OpenAlex, through
//! `api::latex::find_latex_refs`), or pasted as BibTeX. Compiling a
//! document gives it the library as `references.bib`, and the editor offers
//! its keys after `\cite{`.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    components::{
        ErrorLine, LoadError, Loading,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
};
use models::latex::{FoundRef, LatexRef};

#[component]
pub(super) fn RefsDialog(board: Uuid, space: Uuid, can_edit: bool, on_close: EventHandler<()>) -> Element {
    let mut library =
        use_resource(move || async move { api::latex::latex_refs(board, space).await.map_err(|err| error_text(&err)) });
    let mut query = use_signal(String::new);
    let mut found = use_signal(|| None::<Vec<FoundRef>>);
    let finding = use_mutation();
    let adding = use_mutation();
    let mut pasting = use_signal(|| false);
    let mut pasted = use_signal(String::new);
    let mut added_keys = use_signal(Vec::<String>::new);

    let find = move |event: FormEvent| {
        event.prevent_default();
        let text = query.peek().trim().to_owned();
        if text.is_empty() {
            return;
        }
        finding.run_as("look that up", api::latex::find_latex_refs(board, space, text), move |results| {
            found.set(Some(results));
        });
    };
    let add = move |bibtex: String, key: Option<String>| {
        adding.run_as("add it", api::latex::add_latex_refs(board, space, bibtex), move |added: Vec<LatexRef>| {
            if let Some(key) = key {
                added_keys.write().push(key);
            }
            if !added.is_empty() {
                pasting.set(false);
                pasted.set(String::new());
            }
            library.restart();
        });
    };

    let list = match &*library.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open the library", err } },
        Some(Ok(refs)) if refs.is_empty() => rsx! {
            p { class: "lx-note", "Nothing in the library yet. Find a paper above, or paste BibTeX." }
        },
        Some(Ok(refs)) => rsx! {
            ul { class: "lx-refs",
                for reference in refs.clone() {
                    RefRow { key: "{reference.id}", board, space, reference, can_edit, on_removed: move |_| library.restart() }
                }
            }
        },
    };

    rsx! {
        div { class: "lx-modal-back", onclick: move |_| on_close.call(()),
            div {
                class: "lx-modal",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "lx-refs-title",
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event| {
                    if event.key() == Key::Named(NamedKey::Escape) {
                        on_close.call(());
                    }
                },
                div { class: "lx-modal-head",
                    h2 { id: "lx-refs-title", "References" }
                    button { class: "lx-icon-button", r#type: "button", title: "Close", "aria-label": "Close",
                        onclick: move |_| on_close.call(()),
                        Icon { paths: icon::CLOSE, size: 18 }
                    }
                }
                p { class: "lx-note",
                    "Shared by every document in this space: cite one with "
                    code { "\\cite{{key}}" }
                    " and it's in the bibliography when you compile (from "
                    code { "references.bib" }
                    ")."
                }
                if can_edit {
                    form { class: "lx-find", onsubmit: find,
                        input {
                            r#type: "search",
                            value: "{query}",
                            placeholder: "DOI, arXiv id or title",
                            "aria-label": "Find a reference by DOI, arXiv id or title",
                            maxlength: 300,
                            oninput: move |event| query.set(event.value()),
                            onmounted: move |event| async move {
                                let _ = event.set_focus(true).await;
                            },
                        }
                        button { class: "button button-primary button-small", r#type: "submit", disabled: finding.busy(),
                            Icon { paths: icon::SEARCH, size: 14 }
                            if finding.busy() { "Looking…" } else { "Find" }
                        }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| pasting.toggle(), "Paste BibTeX" }
                    }
                    ErrorLine { error: finding.error(), class: "lx-note form-error" }
                    ErrorLine { error: adding.error(), class: "lx-note form-error" }
                    if pasting() {
                        div { class: "lx-paste",
                            textarea {
                                rows: 6,
                                value: "{pasted}",
                                placeholder: "@article{{key, title = {{…}}, author = {{…}}, year = {{…}}}}",
                                "aria-label": "BibTeX to add",
                                oninput: move |event| pasted.set(event.value()),
                            }
                            button {
                                class: "button button-primary button-small",
                                r#type: "button",
                                disabled: adding.busy() || pasted.read().trim().is_empty(),
                                onclick: move |_| add(pasted.peek().clone(), None),
                                "Add to the library"
                            }
                        }
                    }
                    if let Some(results) = found.read().clone() {
                        if results.is_empty() {
                            p { class: "lx-note", "Nothing found. Try the DOI, or other words from the title." }
                        }
                        ul { class: "lx-refs lx-found",
                            for result in results {
                                li { key: "{result.entry}", class: "lx-ref",
                                    div { class: "lx-ref-text",
                                        span { class: "lx-ref-title", "{result.title}" }
                                        span { class: "lx-ref-meta", "{short_authors(&result.authors)} · {result.year} · {result.source}" }
                                    }
                                    if added_keys.read().contains(&result.key) {
                                        span { class: "lx-pill lx-pill-ok", "Added" }
                                    } else {
                                        button {
                                            class: "button button-ghost button-small",
                                            r#type: "button",
                                            disabled: adding.busy(),
                                            onclick: {
                                                let (entry, key) = (result.entry.clone(), result.key.clone());
                                                move |_| add(entry.clone(), Some(key.clone()))
                                            },
                                            Icon { paths: icon::PLUS, size: 14 }
                                            "Add"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                h3 { class: "lx-modal-sub", "In the library" }
                {list}
            }
        }
    }
}

#[component]
fn RefRow(board: Uuid, space: Uuid, reference: LatexRef, can_edit: bool, on_removed: EventHandler<()>) -> Element {
    let removing = use_mutation();
    let mut copied = use_signal(|| false);
    let id = reference.id;
    let cite = format!("\\cite{{{}}}", reference.key);
    rsx! {
        li { class: "lx-ref",
            div { class: "lx-ref-text",
                span { class: "lx-ref-title", "{reference.title}" }
                span { class: "lx-ref-meta",
                    code { "{reference.key}" }
                    " · {short_authors(&reference.authors)}"
                    if !reference.year.is_empty() { " · {reference.year}" }
                }
                ErrorLine { error: removing.error(), class: "form-error" }
            }
            button {
                class: "lx-icon-button",
                r#type: "button",
                title: "Copy {cite}",
                "aria-label": "Copy {cite}",
                onclick: move |_| {
                    let cite = cite.clone();
                    spawn(async move {
                        let ok = document::eval(&format!("await navigator.clipboard.writeText({cite:?}); return true;")).join::<bool>().await.is_ok();
                        copied.set(ok);
                    });
                },
                Icon { paths: if copied() { icon::CHECK } else { icon::COPY }, size: 14 }
            }
            if can_edit {
                button {
                    class: "lx-icon-button",
                    r#type: "button",
                    title: "Remove from the library",
                    "aria-label": "Remove {reference.key} from the library",
                    disabled: removing.busy(),
                    onclick: move |_| removing.run_as("remove it", api::latex::remove_latex_ref(board, space, id), move |()| on_removed.call(())),
                    Icon { paths: icon::TRASH, size: 14 }
                }
            }
        }
    }
}

/// "Lovelace, Ada and Babbage, Charles and …" as "Lovelace, Babbage et al.".
fn short_authors(authors: &str) -> String {
    let families: Vec<&str> = authors
        .split(" and ")
        .map(|author| author.split(',').next().unwrap_or(author).trim())
        .filter(|it| !it.is_empty())
        .collect();
    match families.as_slice() {
        [] => "Unknown authors".to_owned(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, ..] => format!("{one} et al."),
    }
}

#[cfg(test)]
mod tests {
    use super::short_authors;

    #[test]
    fn authors_are_shortened() {
        assert_eq!(short_authors("Lovelace, Ada"), "Lovelace");
        assert_eq!(short_authors("Lovelace, Ada and Babbage, Charles"), "Lovelace and Babbage");
        assert_eq!(short_authors("A, B and C, D and E, F"), "A et al.");
        assert_eq!(short_authors(""), "Unknown authors");
    }
}
