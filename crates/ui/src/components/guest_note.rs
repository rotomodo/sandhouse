//! What someone who isn't signed in is told about boards: they can start
//! one, but it's kept on this device only until they sign in, which moves
//! it to their account (see `User::is_guest`). On the boards list, the new
//! board page and a guest's board overview.

use dioxus::prelude::*;

use crate::{
    Route,
    components::icon::{self, Icon},
};

#[component]
pub fn GuestNote() -> Element {
    rsx! {
        section { class: "card guest-note", role: "note",
            span { class: "guest-note-icon", Icon { paths: icon::LOCK, size: 20 } }
            div { class: "guest-note-text",
                h2 { "Saved on this device only" }
                p {
                    "You're not signed in, so your boards are kept in this browser. Sign in or create an account "
                    "to keep them: they move to your account, and then you can open them on other devices, "
                    "invite people and post them on Discover."
                }
                div { class: "guest-note-actions",
                    Link { class: "button button-primary button-small", to: Route::SignUp { error: String::new() }, "Create an account" }
                    Link { class: "button button-ghost button-small", to: Route::sign_in(), "Sign in" }
                }
            }
        }
    }
}
