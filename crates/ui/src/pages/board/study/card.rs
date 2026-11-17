//! What a flash card holds, shown and written. Each side is Markdown
//! (`components::Markdown`: lists, code, equations, and pictures), written
//! in the same editor as pages (`components::editor::LiveEditor`, styled
//! as it's typed; Ctrl+Enter is left to the popup, to save), and may have
//! a drawing too, made with the
//! diagram editor (`diagram::DiagramCanvas`).
//!
//! - `CardSide`: one side, as the deck's tiles, studying and quizzes show
//!   it; the card being studied (or asked) through the editor, read only,
//!   so it looks as it did being written.
//! - `CardDialog`: adding or changing a card, in a popup about the size of
//!   the card when studying, one side at a time.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{super::use_board, capitalized};
use crate::{
    components::{
        ErrorLine, Markdown,
        editor::LiveEditor,
        icon::{self, Icon},
        pictures::{PictureTarget, use_pictures},
        take_dropped_files, take_picked_files, use_mutation,
    },
    device_docs::use_device_docs,
    error_text, keyed,
    pages::board::diagram::{DiagramCanvas, DiagramState, DiagramThumb, use_diagram_state},
};
use models::{
    diagram::DiagramDoc,
    post::POST_IMAGE_MAX_BYTES,
    space_doc::new_id,
    study::{Card, CardFile, CardInput, DeckFile, MAX_BACK, MAX_FRONT},
};

/// One side of a card: its Markdown, then its drawing. With an `editor`
/// id, the Markdown is drawn by the editor, read only, as pages are: for
/// the one card open at a time. A deck's many tiles draw it as HTML.
#[component]
pub(super) fn CardSide(
    text: String,
    diagram: Option<DiagramDoc>,
    #[props(default)] class: &'static str,
    #[props(default)] editor: Option<String>,
) -> Element {
    rsx! {
        div { class: "st-side {class}",
            if !text.is_empty() {
                if let Some(id) = editor {
                    LiveEditor { id, source: text, editable: false }
                } else {
                    Markdown { source: text }
                }
            }
            if let Some(doc) = diagram {
                div { class: "st-side-drawing", DiagramThumb { doc } }
            }
        }
    }
}

/// Which side of the card the popup is on.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Face {
    Front,
    Back,
}

/// One side, being written: its text, and its drawing (kept even while
/// hidden, until saved).
#[derive(Clone, Copy)]
struct Draft {
    text: Signal<String>,
    drawing: DiagramState,
    drawn: Signal<bool>,
    /// Bumped when the text changes from outside the editor (a picture
    /// added, the popup emptied for the next card), so it starts over
    /// from the new text.
    version: Signal<u32>,
    /// Bumped to put the cursor in the editor, at the top.
    start: Signal<u64>,
    /// Tells this side's editor and canvas apart from the other's.
    uid: Uuid,
}

impl Draft {
    fn diagram(self) -> Option<DiagramDoc> {
        self.drawn.peek().then(|| self.drawing.doc.peek().clone())
    }

    fn reset(self, text: &str, diagram: Option<DiagramDoc>) {
        let (mut doc, mut drawn) = (self.drawing.doc, self.drawn);
        let (mut undo, mut redo) = (self.drawing.undo, self.drawing.redo);
        self.replace_text(text.to_owned());
        drawn.set(diagram.is_some());
        doc.set(diagram.unwrap_or_default());
        undo.write().clear();
        redo.write().clear();
    }

    fn replace_text(self, text: String) {
        let (mut t, mut version) = (self.text, self.version);
        t.set(text);
        version += 1;
    }

    /// Adds a paragraph at the end: a picture's Markdown.
    fn append(self, piece: &str) {
        let now = self.text.peek().trim_end().to_owned();
        let joined = if now.is_empty() { piece.to_owned() } else { format!("{now}\n\n{piece}") };
        self.replace_text(joined);
    }

    fn focus(self) {
        let mut start = self.start;
        start += 1;
    }

    fn editor_id(self) -> String {
        format!("st-ed-{}", self.uid.simple())
    }
}

fn use_draft(text: &str, diagram: Option<DiagramDoc>) -> Draft {
    let text = text.to_owned();
    let drawn = diagram.is_some();
    Draft {
        text: use_signal(|| text),
        drawing: use_diagram_state(|| diagram.unwrap_or_default()),
        drawn: use_signal(|| drawn),
        version: use_signal(|| 0),
        start: use_signal(|| 0),
        uid: use_hook(Uuid::new_v4),
    }
}

/// Adding a card to `deck` (`card` is `None`) or changing `card`: a popup
/// as big as the card is when studying, with its front and back a tab
/// each. `on_added` hears a new card's id; the popup then empties for the
/// next, unless it was "Save".
#[component]
pub(super) fn CardDialog(
    deck: Uuid,
    card: Option<Card>,
    on_added: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    // Where `/image` keeps its pictures, like the Picture button.
    use_pictures(PictureTarget::Deck { board, deck });
    let editing = card.clone();
    let front = use_draft(card.as_ref().map_or("", |c| &c.front), card.as_ref().and_then(|c| c.front_diagram.clone()));
    let back = use_draft(card.as_ref().map_or("", |c| &c.back), card.as_ref().and_then(|c| c.back_diagram.clone()));
    let mut face = use_signal(|| Face::Front);
    // Saving, whose error the picture uploads share.
    let saving = use_mutation();
    let mut uploading = use_signal(|| false);
    // Bumped to empty the file box, so picking the same file again counts.
    let mut picks = use_signal(|| 0u32);
    let is_new = editing.is_none();

    let side = if face() == Face::Front { front } else { back };
    let max = if face() == Face::Front { MAX_FRONT } else { MAX_BACK };

    let input = move || {
        CardInput {
            front: front.text.peek().clone(),
            back: back.text.peek().clone(),
            front_diagram: front.diagram(),
            back_diagram: back.diagram(),
        }
        .trimmed()
    };

    // In a signal, so `save` stays `Copy` for the handlers below.
    let editing_for_save = use_signal(|| editing.clone());
    let mut save = move |another: bool| {
        if saving.busy() {
            return;
        }
        // Not mid-drag on a drawing.
        if *front.drawing.busy.peek() || *back.drawing.busy.peek() {
            return;
        }
        let card = input();
        if let Err(err) = card.validate() {
            saving.fail(capitalized(&err.0));
            // To the side that's missing something.
            let front_empty = card.front.is_empty() && card.front_diagram.is_none();
            face.set(if front_empty { Face::Front } else { Face::Back });
            return;
        }
        let editing = editing_for_save.peek().clone();
        let id = editing.as_ref().map_or_else(new_id, |old| old.id.clone());
        let file = CardFile {
            id: id.clone(),
            front: card.front,
            back: card.back,
            front_diagram: card.front_diagram,
            back_diagram: card.back_diagram,
        };
        let written =
            docs.change::<DeckFile, _>(board, deck, |deck| match deck.cards.iter_mut().find(|there| there.id == id) {
                Some(there) => *there = file,
                None => deck.cards.push(file),
            });
        if let Err(err) = written {
            return saving.fail(capitalized(&err));
        }
        saving.clear();
        if editing.is_none() {
            on_added.call(id);
        }
        if another {
            front.reset("", None);
            back.reset("", None);
            face.set(Face::Front);
            front.focus();
        } else {
            on_close.call(());
        }
    };

    // A picture: uploaded, then put in the text where the cursor is.
    let mut add_picture = move |file: dioxus::html::FileData| {
        if file.size() > POST_IMAGE_MAX_BYTES as u64 {
            let mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
            saving.fail(format!("That file is too big; pictures can be up to {mb} MB"));
            return;
        }
        let draft = side;
        uploading.set(true);
        saving.clear();
        spawn(async move {
            match api::study::upload_card_image(board, deck, file.into()).await {
                Ok(url) => draft.append(&format!("![]({url})")),
                Err(err) => saving.fail(capitalized(&error_text(&err))),
            }
            uploading.set(false);
            picks += 1;
        });
    };

    let length = side.text.read().chars().count();
    let title = if is_new { "New card" } else { "Edit card" };

    rsx! {
        div { class: "st-modal-backdrop",
            div {
                class: "st-modal",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "{title}",
                onkeydown: move |event| {
                    let modifiers = event.modifiers();
                    if event.key() == Key::Named(NamedKey::Enter) && (modifiers.ctrl() || modifiers.meta()) {
                        event.prevent_default();
                        // The editor sends what was just typed as this
                        // comes; it lands first.
                        spawn(async move {
                            crate::sleep(30).await;
                            save(false);
                        });
                    }
                },
                header { class: "st-modal-head",
                    h2 { "{title}" }
                    div { class: "segmented", role: "tablist", "aria-label": "Side",
                        for (which, label) in [(Face::Front, "Front"), (Face::Back, "Back")] {
                            button {
                                key: "{label}",
                                class: if face() == which { "st-face segmented-on" } else { "st-face" },
                                r#type: "button",
                                role: "tab",
                                "aria-selected": face() == which,
                                onclick: move |_| {
                                    face.set(which);
                                    let side = if which == Face::Front { front } else { back };
                                    side.focus();
                                },
                                "{label}"
                            }
                        }
                    }
                    button { class: "wk-icon-button st-modal-close", r#type: "button", title: "Close", "aria-label": "Close",
                        onclick: move |_| on_close.call(()),
                        Icon { paths: icon::CLOSE, size: 16 }
                    }
                }

                div { class: if *side.drawn.read() { "st-modal-card st-modal-card-drawn" } else { "st-modal-card" },
                    div { class: "st-side-tools",
                        label { class: if uploading() { "button button-ghost button-small st-tool st-tool-busy" } else { "button button-ghost button-small st-tool" },
                            title: "Add a picture at the end (or drop one on the text)",
                            Icon { paths: icon::IMAGE, size: 14 }
                            if uploading() { "Uploading…" } else { "Picture" }
                            input {
                                key: "{picks}",
                                class: "st-file",
                                r#type: "file",
                                accept: "image/png,image/jpeg,image/webp,image/gif",
                                disabled: uploading(),
                                onchange: move |event| {
                                    take_picked_files(&event, move |files| {
                                        if let Some(file) = files.into_iter().next() {
                                            add_picture(file);
                                        }
                                    });
                                },
                            }
                        }
                        button {
                            class: if *side.drawn.read() { "button button-ghost button-small st-tool st-tool-on" } else { "button button-ghost button-small st-tool" },
                            r#type: "button",
                            title: if *side.drawn.read() { "Take the drawing off this side" } else { "Draw on this side" },
                            onclick: move |_| { let mut d = side.drawn; d.toggle(); },
                            Icon { paths: icon::DIAGRAM, size: 14 }
                            if *side.drawn.read() { "Remove drawing" } else { "Drawing" }
                        }
                        span { class: "st-side-hint",
                            "Type '/' for headings, lists, equations and more"
                        }
                    }
                    div {
                        class: "st-side-text",
                        ondragover: move |event| event.prevent_default(),
                        ondrop: move |event| {
                            take_dropped_files(&event, move |files| {
                                if let Some(file) = files.into_iter().next() {
                                    add_picture(file);
                                }
                            });
                        },
                        // Keyed (and so wrapped), so the other side, or new text
                        // from outside, starts a fresh editor.
                        {keyed(rsx! {
                            LiveEditor {
                                key: "{side.uid}-{side.version}",
                                id: side.editor_id(),
                                source: side.text.read().clone(),
                                editable: true,
                                start: side.start,
                                autofocus: true,
                                on_change: move |text: String| {
                                    let mut t = side.text;
                                    t.set(text);
                                },
                            }
                        })}
                        if length * 10 > max * 9 {
                            span { class: "st-side-count", "{length} / {max}" }
                        }
                    }
                    if *side.drawn.read() {
                        div { class: "st-side-canvas",
                            {keyed(rsx! { DiagramCanvas { key: "{side.uid}", uid: side.uid, state: side.drawing, can_edit: true, compact: true } })}
                        }
                    }
                }

                footer { class: "st-modal-foot",
                    ErrorLine { error: saving.error(), class: "form-error st-modal-error" }
                    span { class: "st-modal-keys", "Ctrl+Enter to save" }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_close.call(()), "Cancel" }
                    if is_new {
                        button { class: "button button-ghost button-small", r#type: "button", disabled: saving.busy(), onclick: move |_| save(true),
                            "Save and add another"
                        }
                    }
                    button { class: "button button-primary button-small", r#type: "button", disabled: saving.busy(), onclick: move |_| save(false),
                        if saving.busy() { "Saving…" } else if is_new { "Add card" } else { "Save" }
                    }
                }
            }
        }
    }
}
