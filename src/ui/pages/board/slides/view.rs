//! `SlideView`: one slide, drawn at 16:9 in its presentation's theme. It
//! fills the width it's given and everything in it is sized from that
//! width (`cqw` in slides.css), so the same slide reads the same as a
//! thumbnail in the rail, in the editor and full screen.

use dioxus::prelude::*;

use crate::{
    models::slides::{Slide, SlideLayout, SlideTheme},
    ui::components::Markdown,
};

/// A slide. `hints` writes what goes where in its empty parts, faintly, for
/// the editor; presenting leaves them blank.
#[component]
pub(crate) fn SlideView(slide: Slide, theme: SlideTheme, #[props(default)] hints: bool) -> Element {
    let layout = slide.layout;
    let hint = |text: &'static str| if hints { text } else { "" };
    let title = |placeholder: &'static str| -> Element {
        if slide.title.trim().is_empty() {
            rsx! { div { class: "sl-title sl-hint", "{hint(placeholder)}" } }
        } else {
            rsx! { div { class: "sl-title", "{slide.title}" } }
        }
    };
    let text = |source: &str, placeholder: &'static str, class: &'static str| -> Element {
        rsx! {
            div { class: "{class}",
                Markdown { source: source.to_owned(), empty: hint(placeholder).to_owned() }
            }
        }
    };

    rsx! {
        div { class: "sl-slide sl-theme-{theme.slug()} sl-layout-{layout.slug()}",
            div { class: "sl-slide-inner",
                match layout {
                    SlideLayout::Title | SlideLayout::Section => rsx! {
                        div { class: "sl-cover",
                            {title(if layout == SlideLayout::Title { "Presentation title" } else { "Section title" })}
                            {text(&slide.body, "Subtitle", "sl-subtitle")}
                        }
                    },
                    SlideLayout::Content => rsx! {
                        {title("Slide title")}
                        {text(&slide.body, "Write in Markdown: a list, a picture, a table…", "sl-body")}
                    },
                    SlideLayout::Columns => rsx! {
                        {title("Slide title")}
                        div { class: "sl-columns",
                            {text(&slide.body, "Left column", "sl-body")}
                            {text(&slide.aside, "Right column", "sl-body")}
                        }
                    },
                    SlideLayout::Picture => rsx! {
                        {text(&slide.body, "Add a picture", "sl-picture")}
                        if !slide.title.trim().is_empty() || hints {
                            {title("Caption")}
                        }
                    },
                }
            }
        }
    }
}
