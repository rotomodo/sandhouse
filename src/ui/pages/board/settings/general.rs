//! The General tab: what the board's overview shows.

use dioxus::prelude::*;

use super::{Notice, use_settings};
use crate::{api, ui::{error_text, pages::board::use_board}};

#[component]
pub(super) fn General() -> Element {
    let ctx = use_board();
    let settings = use_settings();
    let board = ctx.id();
    let mut show_meetings = use_signal(|| settings.settings.peek().show_meetings);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let toggle_meetings = move |event: FormEvent| {
        let show = event.checked();
        show_meetings.set(show);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_show_meetings(board, show).await {
                Ok(()) => {
                    let mut shared = ctx.board;
                    shared.write().show_meetings = show;
                    saved.set(Some(if show { "The overview shows upcoming meetings." } else { "Upcoming meetings are off the overview." }.into()));
                }
                Err(err) => {
                    show_meetings.set(!show);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "Overview" }
            p { class: "settings-hint", "What members see first when they open the board." }
            label { class: "settings-check",
                input { r#type: "checkbox", checked: show_meetings(), onchange: toggle_meetings }
                span {
                    strong { "Show upcoming meetings" }
                    " A \"Coming up\" card with the next few meetings. Meetings are always in the side panel."
                }
            }
            Notice { saved, error }
        }
    }
}
