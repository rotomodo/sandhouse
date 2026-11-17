//! "Continue with Google" in the desktop and iOS apps, and "Continue with
//! Apple" in the Mac app. Google refuses sign-in inside an app's web view,
//! and Apple won't show its own sheet to a Developer ID app
//! (`native::apple` is the iOS app's), so the app opens the sign-in outside
//! it, and waits for a code, which it trades for a session with a secret
//! only it knows:
//!
//! - The desktop apps open the system's browser and listen on 127.0.0.1
//!   for it to come back.
//! - The iOS app opens it in `ASWebAuthenticationSession`, the system's
//!   sheet (Safari's cookies, which Google allows), which catches the
//!   redirect to the app's own scheme (`native::web_auth`).
//!
//! The whole flow, server side included, is in `backend::auth::app_sign_in`.

use std::io;
#[cfg(feature = "desktop")]
use std::{net::Ipv4Addr, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use dioxus::logger::tracing;
use dioxus::{core::Task, prelude::*};
use models::auth::AuthError;
use sha2::{Digest, Sha256};
#[cfg(feature = "desktop")]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use super::{SessionEpoch, post_and_follow, server_url};
use crate::Route;

#[cfg(feature = "desktop")]
/// How long the browser has to come back: time enough for a password and a
/// second factor.
const WAIT: Duration = Duration::from_secs(10 * 60);
#[cfg(feature = "desktop")]
/// How long one connection gets to send its request, so a stray one can't
/// hold up the browser's.
const READ: Duration = Duration::from_secs(5);
#[cfg(feature = "desktop")]
/// The most of a request worth reading: the code is a few hundred bytes.
const MAX_REQUEST: usize = 8 * 1024;

/// Who signs the person in, in the browser.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
    /// Only the Mac app offers it.
    Apple,
}

impl Provider {
    /// Its routes: `{path}` to start, `{path}/finish` to trade the code.
    fn path(self) -> &'static str {
        match self {
            Self::Google => "/api/auth/google/app",
            Self::Apple => "/api/auth/apple/app",
        }
    }

    /// What the sign-in page says when it didn't work.
    fn failed(self) -> AuthError {
        match self {
            Self::Google => AuthError::GoogleFailed,
            Self::Apple => AuthError::Apple,
        }
    }
}

/// A sign-in page's button: `start` opens the browser, and `waiting` is
/// true until it comes back (or gives up).
#[derive(Clone, Copy)]
pub struct BrowserSignIn {
    pub waiting: Signal<bool>,
    provider: Provider,
    task: Signal<Option<Task>>,
    epoch: Signal<u64>,
}

pub fn use_browser_sign_in(provider: Provider) -> BrowserSignIn {
    let epoch = use_context::<SessionEpoch>().0;
    BrowserSignIn { waiting: use_signal(|| false), provider, task: use_signal(|| None), epoch }
}

impl BrowserSignIn {
    /// Starts over if it was already waiting: a second click is someone
    /// whose browser tab got lost. Leaving the page stops it.
    pub fn start(mut self) {
        if let Some(task) = self.task.take() {
            task.cancel();
        }
        self.waiting.set(true);
        let task = spawn(async move {
            let provider = self.provider;
            match wait_for_browser(provider).await {
                Ok(Answer::Code { code, verifier }) => {
                    // Back from the browser. Wayland may not let the app take
                    // the focus; then the compositor flags it instead.
                    #[cfg(feature = "desktop")]
                    dioxus::desktop::window().window.set_focus();
                    let fields = vec![
                        ("code".to_owned(), FormValue::Text(code)),
                        ("verifier".to_owned(), FormValue::Text(verifier)),
                    ];
                    if let Err(err) = post_and_follow(&format!("{}/finish", provider.path()), fields, self.epoch).await
                    {
                        tracing::warn!("browser sign-in: {err:?}");
                        show(provider.failed());
                    }
                }
                Ok(Answer::Refused(error)) => show(error),
                Ok(Answer::Cancelled) => {}
                Err(err) => {
                    tracing::warn!("browser sign-in: {err}");
                    show(provider.failed());
                }
            }
            self.waiting.set(false);
            self.task.set(None);
        });
        self.task.set(Some(task));
    }
}

fn show(error: AuthError) {
    navigator().replace(Route::SignIn { error: error.slug().to_owned() });
}

/// What the browser came back with.
enum Answer {
    /// Signed in: trade `code` with `verifier`.
    Code { code: String, verifier: String },
    /// Signed in to an account that can't (suspended).
    Refused(AuthError),
    /// Turned down on Google's or Apple's page.
    Cancelled,
}

/// A sign-in's secrets: the PKCE verifier (S256; the server only ever sees
/// the challenge until the trade), its challenge, and the state, so a page
/// can't send the browser back with a code of its own making.
fn secrets() -> (String, String, String) {
    let verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>());
    (verifier, challenge, state)
}

/// Opens the sign-in in the system's sheet, and reads what it came back to
/// (`backend::auth::app_sign_in::APP_CALLBACK`).
#[cfg(target_os = "ios")]
async fn wait_for_browser(provider: Provider) -> io::Result<Answer> {
    let (verifier, challenge, state) = secrets();
    let url = format!("{}{}?state={state}&challenge={challenge}", server_url(), provider.path());
    // Closed before the end: cancelled.
    let Some(back) = super::web_auth::sign_in(&url).await? else {
        return Ok(Answer::Cancelled);
    };
    let back = url::Url::parse(&back).map_err(io::Error::other)?;
    match from_url(&back, &state) {
        Some(Reply::Code(code)) => Ok(Answer::Code { code, verifier }),
        Some(Reply::Refused(error)) => Ok(Answer::Refused(error)),
        Some(Reply::Cancelled) => Ok(Answer::Cancelled),
        None => Err(io::Error::other("the sign-in came back with something else")),
    }
}

/// Opens the browser at the server's sign-in for apps, and waits for it to
/// come back to our port.
#[cfg(feature = "desktop")]
async fn wait_for_browser(provider: Provider) -> io::Result<Answer> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let (verifier, challenge, state) = secrets();
    let url = format!("{}{}?port={port}&state={state}&challenge={challenge}", server_url(), provider.path());
    webbrowser::open(&url)?;

    let answer = async {
        loop {
            let (stream, _) = listener.accept().await?;
            // One that's slow, broken or not ours: on to the next.
            if let Ok(Ok(Some(answer))) = tokio::time::timeout(READ, reply(stream, &state)).await {
                return io::Result::Ok(answer);
            }
        }
    };
    let answer = tokio::time::timeout(WAIT, answer)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the browser didn't come back"))??;
    Ok(match answer {
        Reply::Code(code) => Answer::Code { code, verifier },
        Reply::Refused(error) => Answer::Refused(error),
        Reply::Cancelled => Answer::Cancelled,
    })
}

enum Reply {
    Code(String),
    Refused(AuthError),
    Cancelled,
}

#[cfg(feature = "desktop")]
/// Reads one request and answers it with a page for the browser tab: the
/// server's redirect, if it carries our `state`.
async fn reply(mut stream: TcpStream, state: &str) -> io::Result<Option<Reply>> {
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < MAX_REQUEST {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        request.extend_from_slice(&buf[..n]);
    }
    let answer = parse(&String::from_utf8_lossy(&request), state);
    let (status, title, text) = match &answer {
        Some(Reply::Code(_)) => ("200 OK", "Signed in", "You can close this tab and go back to SandHouse."),
        Some(Reply::Refused(_)) => ("200 OK", "Not signed in", "Go back to SandHouse to see why."),
        Some(Reply::Cancelled) => ("200 OK", "Sign-in cancelled", "Go back to SandHouse to try again."),
        None => ("400 Bad Request", "Not this sign-in", "Start again from SandHouse."),
    };
    let body = page(title, text);
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(answer)
}

/// The answer in a request's first line, `GET /?state=…&code=… HTTP/1.1`, if
/// it's for this sign-in.
#[cfg(feature = "desktop")]
fn parse(request: &str, state: &str) -> Option<Reply> {
    let mut first = request.lines().next()?.split(' ');
    let (method, target) = (first.next()?, first.next()?);
    let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if method != "GET" || url.path() != "/" {
        return None;
    }
    from_url(&url, state)
}

/// The answer in where the sign-in came back to (`?state=…&code=…`), if
/// it's for this sign-in.
fn from_url(url: &url::Url, state: &str) -> Option<Reply> {
    let get = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    if get("state").as_deref() != Some(state) {
        return None;
    }
    Some(match (get("code"), get("error")) {
        (Some(code), _) => Reply::Code(code),
        (None, Some(error)) => match AuthError::from_slug(&error) {
            Some(error) => Reply::Refused(error),
            None => Reply::Cancelled,
        },
        (None, None) => return None,
    })
}

#[cfg(feature = "desktop")]
/// The browser tab's page: plain, and in the system's light or dark.
fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\">\
         <title>{title} · SandHouse</title>\
         <body style=\"margin:0;min-height:100vh;display:grid;place-items:center;text-align:center;\
         font:16px/1.5 system-ui,sans-serif\"><main><h1 style=\"font-size:22px;margin:0 0 8px\">{title}</h1>\
         <p style=\"margin:0;opacity:.75\">{text}</p></main></body></html>"
    )
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::*;

    const STATE: &str = "abcdefghijklmnop";

    fn parsed(target: &str) -> Option<&'static str> {
        let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        parse(&request, STATE).map(|reply| match reply {
            Reply::Code(code) if code == "a+b/c=" => "code",
            Reply::Code(_) => "other code",
            Reply::Refused(AuthError::Suspended) => "suspended",
            Reply::Refused(_) => "refused",
            Reply::Cancelled => "cancelled",
        })
    }

    #[test]
    fn reads_the_servers_redirect() {
        assert_eq!(parsed("/?state=abcdefghijklmnop&code=a%2Bb%2Fc%3D"), Some("code"));
        assert_eq!(parsed("/?state=abcdefghijklmnop&error=suspended"), Some("suspended"));
        assert_eq!(parsed("/?state=abcdefghijklmnop&error=cancelled"), Some("cancelled"));
    }

    #[test]
    fn ignores_what_isnt_this_sign_in() {
        assert_eq!(parsed("/?state=someone-elses-state&code=x"), None);
        assert_eq!(parsed("/?code=x"), None);
        assert_eq!(parsed("/favicon.ico"), None);
        assert_eq!(parsed("/?state=abcdefghijklmnop"), None);
    }
}
