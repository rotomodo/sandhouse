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
//!   session cookie, and follows the redirect inside the app, or says
//!   under the form why it couldn't.
//! - **`/api/...` URLs in the page.** Avatars, post and card images and the
//!   like are relative URLs, which the web view would look for in the app
//!   bundle. `use_api_proxy` fetches them from the server instead, and
//!   keeps pictures and LaTeX files in the board's folder on the device
//!   (`device_docs::keep_file`), to show offline.
//!
//! And what only the apps do:
//!
//! - **Checking first** (`gate`): that the server can be reached, and still
//!   works with this version of the app; and telling people about updates.
//! - **Updating itself** (`update`, desktop only): at launch, before the
//!   app shows, a newer version is installed in place of this one and
//!   started, where the install allows it; while it's open, one is
//!   downloaded in the background for "Restart to update".
//! - **The window's place** (`window`, desktop only): its size and position
//!   are kept between launches. On the Mac, closing it hides it.
//! - **Tabs** (`tabs`, desktop only): a strip down the window's right edge
//!   to keep several pages open in the one window, each with its own Back
//!   and Forward.
//! - **What desktop apps do with their page** (`webview`, desktop only): a
//!   right-click menu in text fields, zoom, back and forward from the
//!   keyboard and mouse, files dropped from outside, and the window's
//!   color at launch.
//! - **Google sign-in, and Apple's on the Mac** (`browser_sign_in`,
//!   desktop only): in the system's browser, which hands the app a code to
//!   sign in with.
//! - **Sign in with Apple on iOS** (`apple`): Apple's own sheet, which
//!   Apple doesn't allow in the Mac app (a Developer ID app).
//! - **Downloads** (`download`): files are fetched from Rust and saved to
//!   the Downloads folder (on iOS, offered in the share sheet): the web
//!   views cancel downloads, and Dioxus has no way to take them.
//! - **The title bar** (`chrome`, Linux only): the window has no title bar of
//!   its own; the app's top bar moves it, and its corner has the buttons.
//! - **One copy at a time** (`instance`, Windows and Linux): launching it
//!   again brings the open window forward.
//! - **New pages at the top** (`to_top`): the browser's history scrolls
//!   there on every link; the apps' don't.
//! - **File inputs on iOS** (`page_files`): the system's picker, which
//!   Dioxus doesn't open there.
//! - **The keyboard on iOS** (`keyboard`): the web view shrinks to the
//!   space above it, so the page doesn't slide up under the status bar.
//! - **Its window on iOS** (`scenes`): opened again when iOS has thrown it
//!   away in the background, or killed its page's process (`page_process`).
//! - **Notifications** (`notify`): outside the window, with a count (or a
//!   dot) on the app's icon, and on the desktop a bounce or flash for the
//!   window's attention.

use std::sync::{LazyLock, Mutex};

use dioxus::fullstack::http::StatusCode;
use dioxus::fullstack::{
    HeaderMap, HeaderValue,
    http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE},
    reqwest::{self, multipart, redirect},
};
use dioxus::logger::tracing;
use dioxus::prelude::*;

#[cfg(feature = "desktop")]
use dioxus::desktop as platform;
#[cfg(all(feature = "mobile", not(feature = "desktop")))]
use dioxus::mobile as platform;

use crate::{Route, components::Mutation};

#[cfg(feature = "desktop")]
pub mod agents;
#[cfg(feature = "desktop")]
pub mod app_file;
#[cfg(target_os = "ios")]
pub mod apple;
#[cfg(any(feature = "desktop", target_os = "ios"))]
pub mod browser_sign_in;
#[cfg(all(feature = "desktop", target_os = "linux"))]
pub mod chrome;
#[cfg(target_os = "ios")]
pub mod device;
pub mod download;
mod gate;
#[cfg(target_os = "ios")]
pub mod haptics;
#[cfg(feature = "desktop")]
pub mod instance;
#[cfg(target_os = "ios")]
pub mod keyboard;
pub mod links;
pub mod notify;
pub mod page_files;
#[cfg(target_os = "ios")]
pub mod page_process;
#[cfg(all(feature = "mobile", not(feature = "desktop")))]
pub mod scenes;
#[cfg(any(target_os = "ios", all(feature = "desktop", target_os = "macos")))]
pub mod share;
#[cfg(feature = "desktop")]
pub mod tabs;
pub mod to_top;
#[cfg(feature = "desktop")]
mod update;
#[cfg(target_os = "ios")]
mod web_auth;
#[cfg(feature = "desktop")]
pub mod webview;
#[cfg(feature = "desktop")]
pub mod window;

pub use gate::Gate;

/// Whether this is a window the app opened for one of its pages
/// (`window::open_window`) rather than its own. Never on iOS.
pub fn in_second_window() -> bool {
    #[cfg(feature = "desktop")]
    return window::in_second_window();
    #[cfg(not(feature = "desktop"))]
    false
}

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
    use_session(credentials::load(CREDENTIAL_ACCOUNT));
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

/// `request` with the session's cookie, if signed in, as the server
/// functions' requests have it (`use_session`).
fn signed_in(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let token = TOKEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    match token {
        Some(token) => request.header(COOKIE, format!("{SESSION_COOKIE}={token}")),
        None => request,
    }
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
/// server's redirect in the app. `sending` is busy meanwhile (a second
/// submit is ignored) and says why, if it didn't go through: the browser
/// would show its own page for that, the app has none.
pub fn use_form_submit(action: &'static str, sending: Mutation) -> impl FnMut(FormEvent) {
    let epoch = use_context::<SessionEpoch>().0;
    move |evt: FormEvent| {
        evt.prevent_default();
        let fields = evt.values();
        let post = async move {
            // Dioxus knows only the files' names there.
            #[cfg(target_os = "ios")]
            let fields = page_files::with_picked(fields).await;
            post_and_follow(action, fields, epoch).await
        };
        sending.run(post, |()| {});
    }
}

/// Signs out as the "Sign out" button does, for when it's done for you (a
/// deleted account): the token, what's kept and the shell go, and the app
/// lands where the server says.
pub fn use_sign_out() -> impl Fn() + Copy {
    let epoch = use_context::<SessionEpoch>().0;
    move || {
        spawn(async move {
            if let Err(err) = post_and_follow("/api/auth/logout", Vec::new(), epoch).await {
                tracing::warn!("signing out: {err}");
            }
        });
    }
}

/// What a `PostForm` does on submit, for forms of the app's own making too
/// (`google`, `apple`): post `fields`, then go where the server says. An
/// error when there was nowhere to go: the server couldn't be reached, or
/// answered with an error of its own.
async fn post_and_follow(
    action: &str,
    fields: Vec<(String, FormValue)>,
    mut epoch: Signal<u64>,
) -> Result<(), HttpError> {
    let outcome = submit_form(action, fields).await?;
    if outcome.session_changed {
        // Nothing kept for whoever was signed in stays on the device.
        crate::cache::wipe();
        *epoch.write() += 1;
    }
    match outcome.redirect.as_deref().map(str::parse::<Route>) {
        Some(Ok(route)) => {
            navigator().replace(route);
            Ok(())
        }
        // Somewhere the app doesn't have: stay put rather than show a
        // broken page.
        Some(Err(_)) => {
            tracing::warn!("{action} redirected outside the app");
            Err(HttpError::new(StatusCode::BAD_GATEWAY, "SandHouse answered with a page the app doesn't have."))
        }
        None if outcome.status.is_success() => Ok(()),
        None => {
            tracing::warn!("{action} failed: {}", outcome.status);
            Err(HttpError::new(outcome.status, outcome.message.unwrap_or_else(|| failed(outcome.status))))
        }
    }
}

/// What to say for a server error with nothing in it.
fn failed(status: StatusCode) -> String {
    format!("Something went wrong on SandHouse's side ({status}). Try again in a moment.")
}

struct Outcome {
    /// The app path the server redirected to, if it did.
    redirect: Option<String>,
    /// Signed in, out, or as someone else.
    session_changed: bool,
    status: StatusCode,
    /// The server's own words, when it answered an error without a
    /// redirect (`{"error": "…"}`, or a line of text).
    message: Option<String>,
}

/// The server can't be reached.
fn unreachable() -> HttpError {
    HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "Couldn't reach SandHouse. Check that you're online and try again.")
}

/// Matches reqwest's own, but never follows redirects: those are app pages.
static FORM_CLIENT: LazyLock<reqwest::Client> =
    LazyLock::new(|| reqwest::Client::builder().redirect(redirect::Policy::none()).build().expect("reqwest client"));

async fn submit_form(action: &str, fields: Vec<(String, FormValue)>) -> Result<Outcome, HttpError> {
    let mut request = signed_in(FORM_CLIENT.post(format!("{}{action}", server_url())));

    let has_file = fields.iter().any(|(_, value)| matches!(value, FormValue::File(Some(_))));
    request = if has_file {
        let mut form = multipart::Form::new();
        for (name, value) in fields {
            form = match value {
                FormValue::Text(text) => form.text(name, text),
                FormValue::File(Some(file)) => {
                    let Ok(bytes) = file.read_bytes().await else {
                        return Err(HttpError::new(StatusCode::BAD_REQUEST, format!("Couldn't read {}.", file.name())));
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
        return Err(unreachable());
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
            Some(token) => credentials::save(CREDENTIAL_ACCOUNT, token),
            None => {
                // Signed out: assistants connected here stop working too.
                #[cfg(feature = "desktop")]
                agents::forget_all();
                credentials::delete(CREDENTIAL_ACCOUNT)
            }
        };
        if let Err(err) = saved {
            // Still signed in (or out) until the app quits.
            tracing::warn!("saving the session: {err}");
        }
        use_session(token);
    }

    let redirect = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(|location| location.strip_prefix(server_url()).unwrap_or(location).to_owned());
    let status = response.status();
    let message = if redirect.is_none() && !status.is_success() {
        response.text().await.ok().and_then(|body| error_message(&body))
    } else {
        None
    };
    Ok(Outcome { redirect, session_changed, status, message })
}

/// An error body's message: `{"error": "…"}`, or a short line of plain
/// text (not a whole HTML page from a proxy).
fn error_message(body: &str) -> Option<String> {
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(body) {
        let message = json.get("error").and_then(|error| error.as_str()).map(str::trim);
        return message.filter(|message| !message.is_empty()).map(str::to_owned);
    }
    let line = body.trim();
    (!line.is_empty() && line.len() <= 200 && !line.contains('<') && !line.contains('\n')).then(|| line.to_owned())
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
/// GETs: forms that post go through `use_form_submit`. Pictures and LaTeX
/// files are kept on the device as they come (`kept_where`), and served
/// from there when the server can't be reached.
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

/// GETs `path` (`/api/...`) from the server, signed in: for the page's
/// images (`fetch`) and for downloads (`download`).
async fn get(path: &str) -> reqwest::Result<reqwest::Response> {
    signed_in(CLIENT.get(format!("{}{path}", server_url()))).send().await
}

type ProxyResponse = platform::wry::http::Response<Vec<u8>>;

/// The board open in this window (`use_shown_board`), whose folder keeps
/// the pictures fetched meanwhile.
static SHOWN_BOARD: Mutex<Option<uuid::Uuid>> = Mutex::new(None);

/// Notes `board` as the one open while the component is there.
pub fn use_shown_board(board: uuid::Uuid) {
    use_hook(move || {
        if let Ok(mut shown) = SHOWN_BOARD.lock() {
            *shown = Some(board);
        }
    });
    use_drop(move || {
        if let Ok(mut shown) = SHOWN_BOARD.lock()
            && *shown == Some(board)
        {
            *shown = None;
        }
    });
}

/// Whether what `path` serves is kept on the device to show offline, and
/// in which board's folder: a LaTeX document's file (its board is in the
/// path), or an uploaded picture (on cards, pages and slides) seen while a
/// board is open.
fn kept_where(path: &str) -> Option<Option<uuid::Uuid>> {
    if let Some(rest) = path.strip_prefix("/api/boards/") {
        let (board, rest) = rest.split_once('/')?;
        let (_doc, file) = rest.strip_prefix("latex/")?.split_once('/')?;
        return file.starts_with("raw?").then(|| board.parse().ok());
    }
    models::study::card_image_id(path)?;
    Some(SHOWN_BOARD.lock().ok().and_then(|shown| *shown))
}

/// What's kept of `path` on the device, if it's kept (`kept_where`).
fn kept(path: &str) -> Option<ProxyResponse> {
    let (content_type, body) = crate::device_docs::kept_file(kept_where(path)?, path)?;
    platform::wry::http::Response::builder().header("Content-Type", content_type).body(body).ok()
}

async fn fetch(path: &str) -> ProxyResponse {
    let Ok(response) = get(path).await else {
        return kept(path).unwrap_or_else(|| status(502));
    };
    let code = response.status().as_u16();
    if code >= 500
        && let Some(kept) = kept(path)
    {
        return kept;
    }
    let header = |name| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let content_type = header(CONTENT_TYPE);
    // A file sent in a channel downloads under its name.
    let disposition = header(CONTENT_DISPOSITION);
    let Ok(body) = response.bytes().await else {
        return kept(path).unwrap_or_else(|| status(502));
    };
    if code == 200
        && let Some(Some(board)) = kept_where(path)
    {
        let (path, content_type, body) = (
            path.to_owned(),
            content_type.clone().unwrap_or_else(|| "application/octet-stream".to_owned()),
            body.clone(),
        );
        // Off the UI's thread, on tokio's pool rather than a thread each.
        drop(tokio::task::spawn_blocking(move || crate::device_docs::keep_file(board, &path, &content_type, &body)));
    }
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
pub(crate) mod credentials {
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

    use super::CREDENTIAL_SERVICE;

    pub type Error = security_framework::base::Error;

    pub fn load(account: &str) -> Option<String> {
        get_generic_password(CREDENTIAL_SERVICE, account).ok().and_then(|bytes| String::from_utf8(bytes).ok())
    }

    pub fn save(account: &str, token: &str) -> Result<(), Error> {
        set_generic_password(CREDENTIAL_SERVICE, account, token.as_bytes())
    }

    pub fn delete(account: &str) -> Result<(), Error> {
        match delete_generic_password(CREDENTIAL_SERVICE, account) {
            // errSecItemNotFound: nothing there.
            Err(err) if err.code() == -25300 => Ok(()),
            result => result,
        }
    }
}

/// The session token in the OS's credential store: Credential Manager on
/// Windows, the Secret Service (GNOME Keyring, KWallet) on Linux. A Linux
/// desktop without one can't keep the session, so it asks to sign in on
/// every launch.
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) mod credentials {
    use std::sync::LazyLock;

    use keyring_core::Entry;

    use super::CREDENTIAL_SERVICE;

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

    fn entry(account: &str) -> Result<Entry, Error> {
        STORE.as_ref().map_err(|_| Error::NoDefaultStore)?;
        Entry::new(CREDENTIAL_SERVICE, account)
    }

    pub fn load(account: &str) -> Option<String> {
        entry(account).and_then(|entry| entry.get_password()).ok()
    }

    pub fn save(account: &str, token: &str) -> Result<(), Error> {
        entry(account)?.set_password(token)
    }

    pub fn delete(account: &str) -> Result<(), Error> {
        match entry(account)?.delete_credential() {
            Err(Error::NoEntry) => Ok(()),
            result => result,
        }
    }
}

/// Where the session token is kept, in whichever store `credentials` uses.
/// Changing either signs everyone out of the apps. Assistants connected on
/// this computer keep theirs beside it (`agents`).
const CREDENTIAL_SERVICE: &str = "app.sandhouse";
const CREDENTIAL_ACCOUNT: &str = "session";

#[cfg(test)]
mod tests {
    use super::session_from_set_cookie;

    #[test]
    fn reads_an_error_body() {
        use super::error_message;
        assert_eq!(error_message(r#"{"error":"Too many tries."}"#).as_deref(), Some("Too many tries."));
        assert_eq!(error_message("Payload too large").as_deref(), Some("Payload too large"));
        assert_eq!(error_message("<html><body>502 Bad Gateway</body></html>"), None);
        assert_eq!(error_message(r#"{"other":1}"#), None);
        assert_eq!(error_message(r#"{"error":" "}"#), None);
        assert_eq!(error_message(""), None);
    }

    #[test]
    fn reads_the_session_cookie() {
        assert_eq!(session_from_set_cookie("ant_session=abc; Path=/; HttpOnly; SameSite=Lax"), Some("abc".to_owned()));
        assert_eq!(session_from_set_cookie("ant_session=; Path=/; Max-Age=0"), Some(String::new()));
        assert_eq!(session_from_set_cookie("ant_oidc=xyz; Path=/api/auth/google"), None);
        assert_eq!(session_from_set_cookie("ant_session_old=abc"), None);
    }
}
