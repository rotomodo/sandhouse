//! Over Discover's posts, for someone who said they're here to find people
//! to build with but has nothing on their profile: they're not in Find
//! people yet, and the way in. Nobody else gets it.

use chrono::{TimeDelta, Utc};
use dioxus::prelude::*;

use crate::{Route, stored};

/// `stored` key: until when (ms since the epoch) the banner stays hidden
/// after "Not now".
const BANNER_KEY: &str = "sh-match-banner-until";
const BANNER_SNOOZE_DAYS: i64 = 7;

/// Loaded after the page, so it never holds up the feed.
#[component]
pub(super) fn ProfileBanner() -> Element {
    let mut snoozed = use_signal(|| true);
    let mine = use_resource(|| async { api::matching::my_match_card().await.ok().flatten() });
    use_future(move || async move {
        // A number; written by an older version from JS, maybe not a whole one.
        let until = stored::load(BANNER_KEY).await.and_then(|until| until.trim().parse::<f64>().ok());
        snoozed.set(until.is_some_and(|until| until > Utc::now().timestamp_millis() as f64));
    });
    let Some(Some(mine)) = mine.read().clone() else {
        return rsx! {};
    };
    if snoozed() || !mine.unlisted() {
        return rsx! {};
    }
    let snooze = move |_| {
        snoozed.set(true);
        let until = Utc::now() + TimeDelta::days(BANNER_SNOOZE_DAYS);
        stored::save(BANNER_KEY, Some(&until.timestamp_millis().to_string()));
    };
    rsx! {
        aside { class: "match-banner", "aria-label": "Your profile",
            div { class: "match-banner-text",
                strong { "You're not in Find people yet" }
                span { "Say what you want to work on, so the right people find you." }
            }
            Link { class: "button button-primary", to: Route::Welcome { notice: String::new() }, "Finish your profile" }
            button { class: "button button-ghost", r#type: "button", onclick: snooze, "Not now" }
        }
    }
}
