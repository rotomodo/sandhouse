//! Which link brought someone: a link to any page with `?src=<tag>`
//! (`sandhouse.app/?src=tiktok`) leaves the tag in a cookie (`remember`),
//! and making an account notes it (`note`, from `finish_sign_in`) in
//! `signup_sources`. The first tagged link wins for 30 days. No script and
//! nothing sent elsewhere: the tag only ever reaches our own database. See
//! docs/guides/signup-sources.md.

use axum::{
    extract::{Request, State},
    http::Method,
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::{CookieJar, cookie::Cookie};
use models::user::User;

use crate::{auth::session, db, state::AppState};

/// Holds the tag between the first visit and making an account.
pub const SOURCE_COOKIE: &str = "ant_src";
/// How long a tag waits for an account.
const SOURCE_DAYS: i64 = 30;
/// The longest tag kept; the migration checks the same.
const SOURCE_MAX_CHARS: usize = 40;

/// The tag as we keep it: lowercased, 1 to 40 letters, digits, `-` or `_`.
/// Anything else isn't a tag of ours, and is dropped rather than stored.
pub fn parse(raw: &str) -> Option<String> {
    let tag = raw.trim().to_ascii_lowercase();
    let fits = (1..=SOURCE_MAX_CHARS).contains(&tag.len())
        && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    fits.then_some(tag)
}

/// The `src` tag in a query string, if there's a good one.
fn tag_in(query: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "src")
        .and_then(|(_, value)| parse(&value))
}

/// Middleware: a page opened with a good `?src=` tag, in a browser that
/// has none yet, gets the tag cookie on the way back. `secure` is
/// `AppState::secure_cookies`.
pub async fn remember(State(secure): State<bool>, jar: CookieJar, request: Request, next: Next) -> Response {
    let tag = (request.method() == Method::GET && jar.get(SOURCE_COOKIE).is_none())
        .then(|| request.uri().query().and_then(tag_in))
        .flatten();
    let response = next.run(request).await;
    let Some(tag) = tag else {
        return response;
    };
    let cookie = session::app_cookie(SOURCE_COOKIE, tag, "/", time::Duration::days(SOURCE_DAYS), secure);
    (jar.add(cookie), response).into_response()
}

/// The browser's tag, if it carries a good one.
pub fn tag(jar: &CookieJar) -> Option<String> {
    jar.get(SOURCE_COOKIE).and_then(|cookie| parse(cookie.value()))
}

/// On signing in: notes the browser's tag for `user` if the account was
/// just made (`db::signup_sources::record`), and clears it either way,
/// since a browser with an account has no more use for it. A failure is
/// logged and sign-in goes on.
pub async fn note(state: &AppState, jar: CookieJar, user: &User) -> CookieJar {
    let Some(tag) = tag(&jar) else {
        return jar;
    };
    if let Err(err) = db::signup_sources::record(&state.db, user.id, &tag).await {
        tracing::error!(user_id = %user.id, "noting the sign-up source: {err}");
    }
    jar.remove(Cookie::build(SOURCE_COOKIE).path("/"))
}

#[cfg(test)]
mod tests {
    use super::{parse, tag_in};

    #[test]
    fn tags_are_kept_lowercase_and_short() {
        assert_eq!(parse("TikTok").as_deref(), Some("tiktok"));
        assert_eq!(parse(" reddit_sideproject ").as_deref(), Some("reddit_sideproject"));
        assert_eq!(parse("guide-2").as_deref(), Some("guide-2"));
        assert_eq!(parse(&"a".repeat(40)).as_deref(), Some("a".repeat(40).as_str()));
    }

    #[test]
    fn anything_else_is_dropped() {
        assert_eq!(parse(""), None);
        assert_eq!(parse(&"a".repeat(41)), None);
        assert_eq!(parse("two words"), None);
        assert_eq!(parse("<script>"), None);
        assert_eq!(parse("café"), None);
    }

    #[test]
    fn the_tag_comes_from_src_alone() {
        assert_eq!(tag_in("src=guide").as_deref(), Some("guide"));
        assert_eq!(tag_in("q=games&src=TikTok").as_deref(), Some("tiktok"));
        assert_eq!(tag_in("source=guide"), None);
        assert_eq!(tag_in("src=bad%20tag"), None);
        assert_eq!(tag_in(""), None);
    }
}
