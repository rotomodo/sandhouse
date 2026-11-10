//! `SlidesEditor`: the presentation page's editor. The slides down the
//! left, the one picked big in the middle, and its parts to fill in on the
//! right: its layout, title, Markdown and speaker notes.
//!
//! Changes save by themselves a moment after they're made, over the version
//! they started from, as diagrams do (`diagram/editor/save.rs`). If someone
//! else saved first, theirs comes back and is merged in slide by slide
//! (`SlideDoc::merge`); while nothing's waiting to save, the editor checks
//! for others' changes every few seconds and takes them in the same way.

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{present::enter_fullscreen, view::SlideView};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache},
    components::{
        Dropdown, DropdownAction, DropdownLabel, DropdownSeparator,
        icon::{self, Icon},
        take_picked_files,
    },
    error_text,
    gateway::use_topic,
    sleep,
};
use models::{
    gateway::Topic,
    post::POST_IMAGE_MAX_BYTES,
    slides::{MAX_SLIDE_TITLE, MAX_TEXT, Presentation, Saved, Slide, SlideDoc, SlideLayout, SlideTheme},
};

/// How long after a change it's saved, and how often the editor looks
/// for one to save, in milliseconds.
const TICK_MS: u32 = 600;
/// How often to look for others' changes when the gateway isn't telling
/// us about them, in milliseconds.
const POLL_MS: u32 = 3600;

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Saved,
    Saving,
    /// Someone else's changes came in.
    Merged,
    Failed(String),
}

/// The editor's state, shared by its parts.
#[derive(Clone, Copy, PartialEq)]
struct Ed {
    doc: Signal<SlideDoc>,
    /// The slide picked; the first if it's gone.
    selected: Signal<Option<Uuid>>,
    can_edit: bool,
}

impl Ed {
    fn current(self) -> Option<Slide> {
        let doc = self.doc.read();
        let picked = *self.selected.read();
        picked.and_then(|id| doc.slide(id)).or_else(|| doc.slides.first()).cloned()
    }

    fn change(self, id: Uuid, edit: impl FnOnce(&mut Slide)) {
        let mut doc = self.doc;
        doc.with_mut(|doc| {
            if let Some(slide) = doc.slide_mut(id) {
                edit(slide);
            }
        });
    }

    /// A new slide just after the one picked, and picks it.
    fn add(self, layout: SlideLayout) {
        let (mut doc, mut selected) = (self.doc, self.selected);
        let slide = Slide::new(layout);
        let id = slide.id;
        let at = self
            .current()
            .and_then(|current| doc.peek().index_of(current.id))
            .map_or(doc.peek().slides.len(), |i| i + 1);
        doc.with_mut(|doc| doc.slides.insert(at, slide));
        selected.set(Some(id));
    }

    fn duplicate(self, id: Uuid) {
        let (mut doc, mut selected) = (self.doc, self.selected);
        let Some(at) = doc.peek().index_of(id) else { return };
        let copy = doc.peek().slides[at].copied();
        let copy_id = copy.id;
        doc.with_mut(|doc| doc.slides.insert(at + 1, copy));
        selected.set(Some(copy_id));
    }

    /// Moves a slide one place up (`-1`) or down (`1`).
    fn shift(self, id: Uuid, by: isize) {
        let mut doc = self.doc;
        let Some(at) = doc.peek().index_of(id) else { return };
        let to = at as isize + by;
        if to < 0 || to as usize >= doc.peek().slides.len() {
            return;
        }
        doc.with_mut(|doc| doc.slides.swap(at, to as usize));
    }

    fn remove(self, id: Uuid) {
        let (mut doc, mut selected) = (self.doc, self.selected);
        let Some(at) = doc.peek().index_of(id) else { return };
        doc.with_mut(|doc| {
            doc.slides.remove(at);
        });
        let next = {
            let doc = doc.peek();
            doc.slides.get(at).or_else(|| doc.slides.last()).map(|slide| slide.id)
        };
        selected.set(next);
    }
}

/// The editor, for a presentation that's been loaded, saving it as it goes.
/// `can_edit` is false for viewers and presentations in the trash: they
/// can look through it and present it, not change it. `stale`: shown from
/// the cache, so it looks for newer slides straight away, not a few ticks
/// in.
#[component]
pub(super) fn SlidesEditor(
    board: Uuid,
    presentation: Presentation,
    can_edit: bool,
    stale: bool,
    status_out: Signal<String>,
) -> Element {
    let id = presentation.id;
    let doc = use_signal(|| presentation.doc.clone());
    let selected = use_signal(|| presentation.doc.slides.first().map(|slide| slide.id));
    // The version last saved, or loaded, and the slides as they were then:
    // what merges start from.
    let saved = use_signal(|| (presentation.version, presentation.doc.clone()));
    let status = use_signal(|| Status::Saved);
    let ed = Ed { doc, selected, can_edit };

    // What the server has, kept for coming back: the version and the
    // slides together, as merges need them.
    let cache = use_cache();
    use_effect(move || {
        let (version, saved) = saved();
        cache.update::<Presentation>(&CacheKey::Presentation(id), |kept| {
            kept.version = version;
            kept.doc = saved;
        });
    });

    // Someone saved (`Topic::SpaceDoc`): look for their changes on the
    // next tick.
    let mut check = use_signal(move || stale);
    let saves = use_topic(Topic::SpaceDoc(id));
    use_future(move || async move {
        loop {
            saves.changed(POLL_MS).await;
            check.set(true);
        }
    });

    use_future(move || async move {
        loop {
            sleep(TICK_MS).await;
            let (version, base) = saved.peek().clone();
            let mine = doc.peek().clone();
            if can_edit && mine != base {
                if let Err(err) = mine.validate() {
                    set_status(status, Status::Failed(err));
                    continue;
                }
                set_status(status, Status::Saving);
                match api::slides::save_presentation(board, id, version, mine.clone()).await {
                    Ok(Saved::Saved { version }) => {
                        let mut saved = saved;
                        saved.set((version, mine));
                        set_status(status, Status::Saved);
                    }
                    Ok(Saved::Merged { version, doc: merged }) => take_in(doc, saved, status, version, merged),
                    Err(err) => {
                        set_status(status, Status::Failed(error_text(&err)));
                        // Not straight away again.
                        sleep(TICK_MS * 4).await;
                    }
                }
                continue;
            }
            if !*check.peek() {
                continue;
            }
            check.set(false);
            let Ok(latest) = api::slides::presentation_version(board, id).await else {
                continue;
            };
            if latest != saved.peek().0
                && let Ok(fresh) = api::slides::get_presentation(board, id).await
            {
                take_in(doc, saved, status, fresh.version, fresh.doc);
            }
        }
    });

    // Save what's left when leaving.
    use_drop(move || {
        let (version, base) = saved.peek().clone();
        let mine = doc.peek().clone();
        if can_edit && mine != base && mine.validate().is_ok() {
            spawn_forever(async move {
                if let Ok(Saved::Saved { version }) =
                    api::slides::save_presentation(board, id, version, mine.clone()).await
                {
                    cache.update::<Presentation>(&CacheKey::Presentation(id), |kept| {
                        kept.version = version;
                        kept.doc = mine;
                    });
                }
            });
        }
    });

    // The header shows how saving's going.
    use_effect(move || {
        let text = match &*status.read() {
            Status::Saved => if can_edit { "Saved" } else { "" }.to_owned(),
            Status::Saving => "Saving…".to_owned(),
            Status::Merged => "Updated with others' changes".to_owned(),
            Status::Failed(err) => format!("Couldn't save: {err}"),
        };
        if *status_out.peek() != text {
            status_out.set(text);
        }
    });

    let theme = doc.read().theme;
    let current = ed.current();
    let start = current.as_ref().map(|slide| slide.id.to_string()).unwrap_or_default();
    let audience = Route::PresentPage { id: board, presentation: id, view: String::new(), slide: start.clone() };
    let presenter = Route::PresentPage { id: board, presentation: id, view: "presenter".into(), slide: start };
    let present_to = audience.clone();
    let empty = doc.read().slides.is_empty();

    rsx! {
        div { class: "sl-editor",
            div { class: "sl-toolbar",
                if can_edit {
                    NewSlideMenu { ed }
                    ThemeMenu { ed, theme }
                }
                span { class: "sl-toolbar-gap" }
                button { class: "button button-ghost button-small", r#type: "button", disabled: empty,
                    title: "Open your notes, the next slide and a timer in a window of their own, and present here",
                    "aria-label": "Presenter view",
                    onclick: move |_| {
                        let (audience, presenter) = (audience.clone(), presenter.clone());
                        spawn(async move {
                            let script = open_window_script(&presenter.to_string(), id);
                            let opened = document::eval(&script).join::<bool>().await.unwrap_or(false);
                            // Blocked: the notes are here instead.
                            navigator().push(if opened { audience } else { presenter });
                        });
                    },
                    Icon { paths: icon::NOTES, size: 14 }
                    // Just the icon on phones (slides.css).
                    span { class: "sl-toolbar-label", "Presenter view" }
                }
                button { class: "button button-primary button-small", r#type: "button", disabled: empty,
                    onclick: {
                        let audience = present_to.clone();
                        move |_| {
                            // Asked for in the click, while the browser still
                            // counts it as yours.
                            enter_fullscreen();
                            navigator().push(audience.clone());
                        }
                    },
                    Icon { paths: icon::PLAY, size: 14 }
                    "Present"
                }
            }
            div { class: "sl-work",
                Rail { ed, theme }
                div { class: "sl-preview",
                    match &current {
                        Some(slide) => rsx! {
                            div { class: "sl-preview-frame",
                                SlideView { slide: slide.clone(), theme, hints: can_edit }
                            }
                        },
                        None => rsx! {
                            div { class: "sl-preview-empty",
                                p { "No slides yet." }
                                if can_edit {
                                    button { class: "button button-primary button-small", r#type: "button",
                                        onclick: move |_| ed.add(SlideLayout::Title),
                                        Icon { paths: icon::PLUS, size: 14 }
                                        "Add a slide"
                                    }
                                }
                            }
                        },
                    }
                }
                if let Some(slide) = current {
                    // Keyed, so each slide's fields start from its own text.
                    SlidePanel { key: "{slide.id}", ed, board, presentation: id, slide }
                }
            }
        }
    }
}

fn set_status(mut status: Signal<Status>, next: Status) {
    if *status.peek() != next {
        status.set(next);
    }
}

/// Takes in a newer version (someone else's, or a save merged with
/// theirs), keeping what's not yet saved here on top.
fn take_in(
    mut doc: Signal<SlideDoc>,
    mut saved: Signal<(String, SlideDoc)>,
    status: Signal<Status>,
    version: String,
    theirs: SlideDoc,
) {
    let (_, base) = saved.peek().clone();
    let mine = doc.peek().clone();
    let merged = SlideDoc::merge(&base, &mine, &theirs);
    saved.set((version, theirs));
    if *doc.peek() != merged {
        doc.set(merged);
    }
    set_status(status, if mine == base { Status::Saved } else { Status::Merged });
}

/// Opens `path` (the presenter view) in a window of its own, named after
/// the presentation so a second click reuses it. False if the browser
/// blocked it.
fn open_window_script(path: &str, presentation: Uuid) -> String {
    format!("return !!window.open({path:?}, 'sl-presenter-{presentation}', 'popup,width=1200,height=760');")
}

/// "+ Slide": a new slide of the layout picked, after the current one.
#[component]
fn NewSlideMenu(ed: Ed) -> Element {
    rsx! {
        Dropdown {
            id: "sl-new-slide",
            class: "button button-ghost button-small sl-menu-button",
            label: "Add a slide".to_owned(),
            trigger: rsx! {
                Icon { paths: icon::PLUS, size: 14 }
                span { "Slide" }
            },
            DropdownLabel { "New slide" }
            for layout in SlideLayout::ALL {
                DropdownAction { key: "{layout.slug()}", onclick: move |_| ed.add(layout),
                    span { class: "sl-menu-item",
                        span { class: "sl-menu-item-label", "{layout.label()}" }
                        span { class: "sl-menu-item-hint", "{layout.description()}" }
                    }
                }
            }
        }
    }
}

/// The presentation's theme, the same on every slide.
#[component]
fn ThemeMenu(ed: Ed, theme: SlideTheme) -> Element {
    let mut doc = ed.doc;
    rsx! {
        Dropdown {
            id: "sl-theme",
            class: "button button-ghost button-small sl-menu-button",
            label: format!("Theme: {}", theme.label()),
            trigger: rsx! {
                span { class: "sl-swatch sl-theme-{theme.slug()}" }
                span { "{theme.label()}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 14 }
            },
            DropdownLabel { "Theme" }
            for each in SlideTheme::ALL {
                DropdownAction { key: "{each.slug()}", onclick: move |_| doc.with_mut(|doc| doc.theme = each),
                    span { class: "sl-swatch sl-theme-{each.slug()}" }
                    span { class: "dropdown-item-text", "{each.label()}" }
                    if each == theme {
                        Icon { paths: icon::CHECK, size: 14 }
                    }
                }
            }
        }
    }
}

/// The slides, small, in order: click one to pick it.
#[component]
fn Rail(ed: Ed, theme: SlideTheme) -> Element {
    let slides = ed.doc.read().slides.clone();
    let current = ed.current().map(|slide| slide.id);
    let count = slides.len();
    rsx! {
        nav { class: "sl-rail", "aria-label": "Slides",
            ol { class: "sl-rail-list",
                for (i, slide) in slides.into_iter().enumerate() {
                    li { key: "{slide.id}", class: if Some(slide.id) == current { "sl-rail-item sl-rail-item-on" } else { "sl-rail-item" },
                        span { class: "sl-rail-number", "{i + 1}" }
                        button {
                            class: "sl-rail-thumb",
                            r#type: "button",
                            "aria-label": "Slide {i + 1}: {slide.name()}",
                            "aria-current": if Some(slide.id) == current { "true" },
                            onclick: {
                                let id = slide.id;
                                move |_| {
                                    let mut selected = ed.selected;
                                    selected.set(Some(id));
                                }
                            },
                            SlideView { slide: slide.clone(), theme }
                        }
                        if ed.can_edit {
                            SlideMenu { ed, id: slide.id, first: i == 0, last: i + 1 == count }
                        }
                    }
                }
            }
        }
    }
}

/// A slide's ⋯ in the rail.
#[component]
fn SlideMenu(ed: Ed, id: Uuid, first: bool, last: bool) -> Element {
    rsx! {
        Dropdown {
            id: "sl-slide-{id}",
            class: "sl-rail-menu",
            label: "Duplicate, move or delete this slide".to_owned(),
            trigger: rsx! { Icon { paths: icon::DOTS, size: 14 } },
            DropdownAction { onclick: move |_| ed.duplicate(id),
                Icon { paths: icon::COPY, size: 16 }
                span { class: "dropdown-item-text", "Duplicate" }
            }
            if !first {
                DropdownAction { onclick: move |_| ed.shift(id, -1),
                    span { class: "dropdown-item-text", "Move up" }
                }
            }
            if !last {
                DropdownAction { onclick: move |_| ed.shift(id, 1),
                    span { class: "dropdown-item-text", "Move down" }
                }
            }
            DropdownSeparator {}
            DropdownAction { danger: true, onclick: move |_| ed.remove(id),
                Icon { paths: icon::TRASH, size: 16 }
                span { class: "dropdown-item-text", "Delete slide" }
            }
        }
    }
}

/// The picked slide's parts, to fill in.
#[component]
fn SlidePanel(ed: Ed, board: Uuid, presentation: Uuid, slide: Slide) -> Element {
    let id = slide.id;
    let layout = slide.layout;
    let disabled = !ed.can_edit;
    let mut uploading = use_signal(|| false);
    let mut upload_error = use_signal(|| None::<String>);
    // Bumped after each pick, so picking the same file again still counts.
    let mut picks = use_signal(|| 0u32);

    let mut add_picture = move |file: dioxus::html::FileData| {
        if file.size() > POST_IMAGE_MAX_BYTES as u64 {
            let mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
            upload_error.set(Some(format!("That file is too big; pictures can be up to {mb} MB")));
            return;
        }
        uploading.set(true);
        upload_error.set(None);
        spawn(async move {
            match api::slides::upload_slide_image(board, presentation, file.into()).await {
                Ok(url) => ed.change(id, |slide| {
                    let gap = if slide.body.trim().is_empty() { "" } else { "\n\n" };
                    slide.body = format!("{}{gap}![]({url})", slide.body.trim_end());
                }),
                Err(err) => upload_error.set(Some(format!("Couldn't add the picture: {}", error_text(&err)))),
            }
            uploading.set(false);
            picks += 1;
        });
    };

    rsx! {
        aside { class: "sl-panel", "aria-label": "This slide",
            label { class: "sl-field",
                span { class: "sl-field-label", "Layout" }
                select {
                    class: "sl-input",
                    disabled,
                    onchange: move |event| {
                        if let Some(next) = SlideLayout::from_slug(&event.value()) {
                            ed.change(id, |slide| slide.layout = next);
                        }
                    },
                    for each in SlideLayout::ALL {
                        option { key: "{each.slug()}", value: "{each.slug()}", selected: each == layout, "{each.label()}" }
                    }
                }
            }
            label { class: "sl-field",
                span { class: "sl-field-label", "{layout.title_label()}" }
                input {
                    class: "sl-input",
                    disabled,
                    maxlength: MAX_SLIDE_TITLE as i64,
                    value: "{slide.title}",
                    oninput: move |event| ed.change(id, |slide| slide.title = event.value()),
                }
            }
            label { class: "sl-field",
                span { class: "sl-field-label", "{layout.body_label()}" }
                textarea {
                    class: "sl-input sl-textarea",
                    disabled,
                    rows: if layout == SlideLayout::Content { 10 } else { 5 },
                    maxlength: MAX_TEXT as i64,
                    placeholder: "Markdown: **bold**, - lists, ![](picture), `code`, $math$",
                    value: "{slide.body}",
                    oninput: move |event| ed.change(id, |slide| slide.body = event.value()),
                }
            }
            if ed.can_edit {
                div { class: "sl-field-row",
                    label { class: "button button-ghost button-small sl-file-button", "aria-disabled": uploading(),
                        Icon { paths: icon::IMAGE, size: 14 }
                        if uploading() { "Uploading…" } else { "Picture" }
                        input {
                            key: "{picks}",
                            class: "sl-file",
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
                    if let Some(err) = upload_error() {
                        span { class: "form-error sl-field-error", role: "alert", "{err}" }
                    }
                }
            }
            if layout.has_aside() {
                label { class: "sl-field",
                    span { class: "sl-field-label", "Right column" }
                    textarea {
                        class: "sl-input sl-textarea",
                        disabled,
                        rows: 5,
                        maxlength: MAX_TEXT as i64,
                        value: "{slide.aside}",
                        oninput: move |event| ed.change(id, |slide| slide.aside = event.value()),
                    }
                }
            }
            label { class: "sl-field",
                span { class: "sl-field-label", "Speaker notes" }
                textarea {
                    class: "sl-input sl-textarea sl-notes",
                    disabled,
                    rows: 5,
                    maxlength: MAX_TEXT as i64,
                    placeholder: "Only you see these, in the presenter view",
                    value: "{slide.notes}",
                    oninput: move |event| ed.change(id, |slide| slide.notes = event.value()),
                }
            }
        }
    }
}
