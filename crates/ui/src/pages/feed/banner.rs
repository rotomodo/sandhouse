//! Over Discover's posts, for someone who said they're here to find people
//! to build with but hasn't finished their profile: they're not in Find
//! people yet, and the way to finish. Nobody else gets it.

use dioxus::prelude::*;

use crate::Route;

/// localStorage key: until when (ms since the epoch) the banner stays
/// hidden after "Not now".
const BANNER_KEY: &str = "sh-match-banner-until";
const BANNER_SNOOZE_DAYS: u32 = 7;

/// Loaded after the page, so it never holds up the feed.
#[component]
pub(super) fn ProfileBanner() -> Element {
    let mut snoozed = use_signal(|| true);
    let mine = use_resource(|| async { api::matching::my_match_card().await.ok().flatten() });
    use_future(move || async move {
        let script = format!(
            "try {{ return Number(localStorage.getItem('{BANNER_KEY}') || 0) > Date.now(); }} catch {{ return false; }}"
        );
        snoozed.set(document::eval(&script).join::<bool>().await.unwrap_or(false));
    });
    let Some(Some(mine)) = mine.read().clone() else {
        return rsx! {};
    };
    if snoozed() || !mine.unfinished() {
        return rsx! {};
    }
    let snooze = move |_| {
        snoozed.set(true);
        let days = BANNER_SNOOZE_DAYS;
        document::eval(&format!(
            "try {{ localStorage.setItem('{BANNER_KEY}', String(Date.now() + {days} * 864e5)); }} catch {{}}"
        ));
    };
    rsx! {
        aside { class: "match-banner", "aria-label": "Your profile",
            div { class: "match-banner-text",
                strong { "You're not in Find people yet" }
                span { "Say what you want to work on and what you're good at, so the right people find you." }
            }
            Link { class: "button button-primary", to: Route::Welcome { notice: String::new() }, "Finish your profile" }
            button { class: "button button-ghost", r#type: "button", onclick: snooze, "Not now" }
        }
    }
}
