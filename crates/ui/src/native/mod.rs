//! The native apps (iOS, macOS, Windows, Linux): the same UI in a native web view, with no
//! server of its own. Built with the `mobile` or `desktop` feature (see
//! Cargo.toml); the web and server builds never see this module.
//!
//! What a browser would do for us, and the app does here instead:
//!
//! - **Where the server is.** Server functions go to `server_url()`.
//! - **The session cookie.** Kept in the OS's credential store (the
//!   Keychain on Apple platforms) and sent on every call as
//!   the `ant_session` cookie, so the server can't tell the app from a
//!   browser.
//! - **Plain forms** (sign in, sign out, password reset, avatar upload; see
//!   `components::PostForm`). The browser posts them and follows the
//!   redirect; here `submit_form` posts them from Rust, keeps any new
//!   session cookie, and follows the redirect inside the app.
//! - **`/api/...` URLs in the page.** Avatars, post and card images and the
//!   like are relative URLs, which the web view would look for in the app
//!   bundle. `use_api_proxy` fetches them from the server instead.
//!
//! And what only the apps do:
//!
//! - **Checking first** (`gate`): that the server can be reached, and still
//!   works with this version of the app; and telling people about updates.
//! - **Updating itself** (`update`, desktop only): the gate's "Update"
//!   installs the new version in place of this one, where the install
//!   allows it.
//! - **The window's place** (`window`, desktop only): its size and position
//!   are kept between launches.
//! - **Google sign-in, and Apple's on the Mac** (`browser_sign_in`,
//!   desktop only): in the system's browser, which hands the app a code to
//!   sign in with.
//! - **Sign in with Apple on iOS** (`apple`): Apple's own sheet, which
//!   Apple doesn't allow in the Mac app (a Developer ID app).
//! - **The home screen icon** (`app_icon`, iOS only): people can switch to
//!   another of the brand's colors in Preferences.
//! - **The title bar** (`chrome`, Linux only): the window has no title bar of
//!   its own; the app's top bar moves it, and its corner has the buttons.

use std::sync::{LazyLock, Mutex};

use dioxus::fullstack::{
    HeaderMap, HeaderValue,
    http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE},
    reqwest::{self, multipart, redirect},
};
use dioxus::prelude::*;

#[cfg(feature = "desktop")]
use dioxus::desktop as platform;
#[cfg(all(feature = "mobile", not(feature = "desktop")))]
use dioxus::mobile as platform;

use crate::Route;

#[cfg(target_os = "ios")]
pub mod apple;
pub mod app_icon;
#[cfg(all(feature = "desktop", target_os = "linux"))]
pub mod chrome;
#[cfg(any(feature = "desktop", target_os = "ios"))]
pub mod browser_sign_in;
#[cfg(target_os = "ios")]
pub mod haptics;
#[cfg(target_os = "ios")]
mod web_auth;
mod gate;
pub mod notify;
#[cfg(any(target_os = "ios", all(feature = "desktop", target_os = "macos")))]
pub mod share;
#[cfg(feature = "desktop")]
mod update;
#[cfg(feature = "desktop")]
pub mod window;

pub use gate::Gate;

/// The session cookie's name (`backend::auth::session::SESSION_COOKIE`,
/// which only the server build has).
const SESSION_COOKIE: &str = "ant_session";

/// Where the app's server lives: `SANDHOUSE_SERVER_URL` at build time, or
/// else the dev stack in debug builds and sandhouse.app in release ones.
/// The iOS simulator shares the Mac's network, so `localhost` reaches the
/// dev stack from it too.
pub fn server_url() -> &'static str {
    match option_env!("SANDHOUSE_SERVER_URL") {
        Some(url) => url.trim_end_matches('/'),
        None if cfg!(debug_assertions) => "http://localhost:8035",
        None => "https://sandhouse.app",
    }
}

/// Before launch: point server functions at the server, and sign back in
/// with the session from last time, if any.
pub fn init() {
    dioxus::fullstack::set_server_url(server_url());
    use_session(credentials::load());
}

/// The session token, sent on every call.
static TOKEN: Mutex<Option<String>> = Mutex::new(None);

fn use_session(token: Option<String>) {
    let mut headers = HeaderMap::new();
    if let Some(cookie) = token.as_deref().and_then(|token| cookie_header(token).ok()) {
        headers.insert(COOKIE, cookie);
    }
    dioxus::fullstack::set_request_headers(headers);
    *TOKEN.lock().unwrap() = token;
}

fn cookie_header(token: &str) -> Result<HeaderValue, impl std::error::Error> {
    HeaderValue::from_str(&format!("{SESSION_COOKIE}={token}"))
}

/// Bumped when the session changes. `ui::Session` keys everything on it, so
/// the shell and every page load again as the new user, as they would after
/// the browser's redirect.
#[derive(Clone, Copy)]
pub struct SessionEpoch(Signal<u64>);

pub fn use_session_epoch_provider() -> Signal<u64> {
    use_context_provider(|| SessionEpoch(Signal::new(0))).0
}

/// `onsubmit` for a `PostForm`: posts its fields to `action` on the server
/// as the browser would (multipart if it has a file), then follows the
/// server's redirect in the app.
pub fn use_form_submit(action: &'static str) -> impl FnMut(FormEvent) {
    let epoch = use_context::<SessionEpoch>().0;
    move |evt: FormEvent| {
        evt.prevent_default();
        let fields = evt.values();
        spawn(post_and_follow(action, fields, epoch));
    }
}

/// What a `PostForm` does on submit, for forms of the app's own making too
/// (`google`, `apple`): post `fields`, then go where the server says.
async fn post_and_follow(action: &str, fields: Vec<(String, FormValue)>, mut epoch: Signal<u64>) {
    let outcome = submit_form(action, fields).await;
    if outcome.session_changed {
        // Nothing kept for whoever was signed in stays on the device.
        crate::cache::wipe();
        *epoch.write() += 1;
    }
    match outcome.redirect.as_deref().map(str::parse::<Route>) {
        Some(Ok(route)) => {
            navigator().replace(route);
        }
        // Somewhere the app doesn't have: stay put rather than show a
        // broken page.
        Some(Err(_)) => eprintln!("sandhouse: {action} redirected outside the app"),
        None => eprintln!("sandhouse: {action} failed"),
    }
}

struct Outcome {
    /// The app path the server redirected to, if it did.
    redirect: Option<String>,
    /// Signed in, out, or as someone else.
    session_changed: bool,
}

/// Matches reqwest's own, but never follows redirects: those are app pages.
static FORM_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder().redirect(redirect::Policy::none()).build().expect("reqwest client")
});

async fn submit_form(action: &str, fields: Vec<(String, FormValue)>) -> Outcome {
    let mut request = FORM_CLIENT.post(format!("{}{action}", server_url()));
    if let Some(token) = TOKEN.lock().unwrap().clone() {
        request = request.header(COOKIE, format!("{SESSION_COOKIE}={token}"));
    }

    let has_file = fields.iter().any(|(_, value)| matches!(value, FormValue::File(Some(_))));
    request = if has_file {
        let mut form = multipart::Form::new();
        for (name, value) in fields {
            form = match value {
                FormValue::Text(text) => form.text(name, text),
                FormValue::File(Some(file)) => {
                    let Ok(bytes) = file.read_bytes().await else {
                        return Outcome { redirect: None, session_changed: false };
                    };
                    let part = || multipart::Part::bytes(bytes.to_vec()).file_name(file.name());
                    // The server sniffs the image anyway; a type it can't
                    // parse is just left off.
                    let typed = file.content_type().and_then(|mime| part().mime_str(&mime).ok());
                    form.part(name, typed.unwrap_or_else(part))
                }
                FormValue::File(None) => form,
            };
        }
        request.multipart(form)
    } else {
        let fields: Vec<(String, String)> = fields
            .into_iter()
            .filter_map(|(name, value)| match value {
                FormValue::Text(text) => Some((name, text)),
                FormValue::File(_) => None,
            })
            .collect();
        request.form(&fields)
    };

    let Ok(response) = request.send().await else {
        return Outcome { redirect: None, session_changed: false };
    };

    // A new session (signed in) or an emptied one (signed out).
    let session = response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(session_from_set_cookie);
    let session_changed = session.is_some();
    if let Some(token) = session {
        let token = (!token.is_empty()).then_some(token);
        let saved = match &token {
            Some(token) => credentials::save(token),
            None => credentials::delete(),
        };
        if let Err(err) = saved {
            // Still signed in (or out) until the app quits.
            eprintln!("sandhouse: saving the session: {err}");
        }
        use_session(token);
    }

    let redirect = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(|location| location.strip_prefix(server_url()).unwrap_or(location).to_owned());
    Outcome { redirect, session_changed }
}

/// The session token a `Set-Cookie` header sets: `Some("")` when it clears
/// it, `None` when it's about another cookie.
fn session_from_set_cookie(header: &str) -> Option<String> {
    let pair = header.split(';').next()?.trim();
    let value = pair.strip_prefix(SESSION_COOKIE)?.strip_prefix('=')?;
    Some(value.trim_matches('"').to_owned())
}

/// Serves the page's relative `/api/...` URLs (images, mostly) from the
/// server, signed in, so they load as they would on the website. Only
/// GETs: forms that post go through `use_form_submit`.
pub fn use_api_proxy() {
    platform::use_asset_handler("api", move |request, responder| {
        let path = request.uri().path_and_query().map(|p| p.as_str().to_owned()).unwrap_or_default();
        let is_get = request.method() == "GET";
        dioxus::core::spawn_forever(async move {
            responder.respond(if is_get { fetch(&path).await } else { status(405) });
        });
    });
}

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);

type ProxyResponse = platform::wry::http::Response<Vec<u8>>;

async fn fetch(path: &str) -> ProxyResponse {
    let mut request = CLIENT.get(format!("{}{path}", server_url()));
    if let Some(token) = TOKEN.lock().unwrap().clone() {
        request = request.header(COOKIE, format!("{SESSION_COOKIE}={token}"));
    }
    let Ok(response) = request.send().await else {
        return status(502);
    };
    let code = response.status().as_u16();
    let header = |name| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let content_type = header(CONTENT_TYPE);
    // A file sent in a channel downloads under its name.
    let disposition = header(CONTENT_DISPOSITION);
    let Ok(body) = response.bytes().await else {
        return status(502);
    };
    let mut builder = platform::wry::http::Response::builder().status(code);
    if let Some(content_type) = content_type {
        builder = builder.header("Content-Type", content_type);
    }
    if let Some(disposition) = disposition {
        builder = builder.header("Content-Disposition", disposition);
    }
    builder.body(body.to_vec()).unwrap_or_else(|_| status(502))
}

fn status(code: u16) -> ProxyResponse {
    let mut response = ProxyResponse::new(Vec::new());
    *response.status_mut() = platform::wry::http::StatusCode::from_u16(code).unwrap_or_default();
    response
}

/// The session token in the Keychain, as a generic password.
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod credentials {
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

    use super::{CREDENTIAL_ACCOUNT, CREDENTIAL_SERVICE};

    pub type Error = security_framework::base::Error;

    pub fn load() -> Option<String> {
        get_generic_password(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    pub fn save(token: &str) -> Result<(), Error> {
        set_generic_password(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT, token.as_bytes())
    }

    pub fn delete() -> Result<(), Error> {
        delete_generic_password(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
    }
}

/// The session token in the OS's credential store: Credential Manager on
/// Windows, the Secret Service (GNOME Keyring, KWallet) on Linux. A Linux
/// desktop without one can't keep the session, so it asks to sign in on
/// every launch.
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod credentials {
    use std::sync::LazyLock;

    use keyring_core::Entry;

    use super::{CREDENTIAL_ACCOUNT, CREDENTIAL_SERVICE};

    pub type Error = keyring_core::Error;

    /// Picks the platform's store the first time it's needed.
    static STORE: LazyLock<Result<(), Error>> = LazyLock::new(|| {
        #[cfg(target_os = "windows")]
        let store = windows_native_keyring_store::Store::new()?;
        #[cfg(not(target_os = "windows"))]
        let store = zbus_secret_service_keyring_store::Store::new()?;
        keyring_core::set_default_store(store);
        Ok(())
    });

    fn entry() -> Result<Entry, Error> {
        STORE.as_ref().map_err(|_| Error::NoDefaultStore)?;
        Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
    }

    pub fn load() -> Option<String> {
        entry().and_then(|entry| entry.get_password()).ok()
    }

    pub fn save(token: &str) -> Result<(), Error> {
        entry()?.set_password(token)
    }

    pub fn delete() -> Result<(), Error> {
        match entry()?.delete_credential() {
            Err(Error::NoEntry) => Ok(()),
            result => result,
        }
    }
}

/// Where the session token is kept, in whichever store `credentials` uses.
/// Changing either signs everyone out of the apps.
const CREDENTIAL_SERVICE: &str = "app.sandhouse";
const CREDENTIAL_ACCOUNT: &str = "session";

#[cfg(test)]
mod tests {
    use super::session_from_set_cookie;

    #[test]
    fn reads_the_session_cookie() {
        assert_eq!(
            session_from_set_cookie("ant_session=abc; Path=/; HttpOnly; SameSite=Lax"),
            Some("abc".to_owned())
        );
        assert_eq!(session_from_set_cookie("ant_session=; Path=/; Max-Age=0"), Some(String::new()));
        assert_eq!(session_from_set_cookie("ant_oidc=xyz; Path=/api/auth/google"), None);
        assert_eq!(session_from_set_cookie("ant_session_old=abc"), None);
    }
}
