//! Signing in to an app with Google, through the system's browser (Google
//! refuses sign-in inside an app's web view). RFC 8252's flow, with the app
//! as the client and this server between it and Google. The desktop apps
//! listen on a loopback port; the iOS app opens the sign-in in
//! `ASWebAuthenticationSession`, which catches the redirect to its own
//! scheme (`APP_CALLBACK`), and passes no port.
//! Apple in the Mac app goes the same way (`routes::apple`), starting at
//! `/api/auth/apple/app` and finishing at `/api/auth/apple/app/finish`:
//!
//! 1. The app listens on a free port on 127.0.0.1, makes a PKCE verifier,
//!    and opens `/api/auth/google/app?port=…&state=…&challenge=…` in the
//!    browser. The usual Google flow runs; its flow cookie also carries
//!    this `AppFlow`.
//! 2. Back from Google, the callback doesn't sign the browser in. It
//!    redirects to `http://127.0.0.1:<port>/?state=…&code=…`, where the app
//!    is listening. The code is sealed with the cookie key: who signed in,
//!    the app's challenge, and two minutes to use it.
//! 3. The app posts the code and its verifier to
//!    `/api/auth/google/app/finish`, which signs it in like any other
//!    sign-in form (a new session cookie and a redirect).
//!
//! A code seen on the way (browser history, another program on the
//! machine) is useless without the verifier, which never leaves the app.
//! Codes aren't stored, so one can be traded more than once in its two
//! minutes, but only with that verifier.

use axum_extra::extract::cookie::{Cookie, Key};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

/// Where the iOS app's sign-in comes back to: its scheme, which only the
/// `ASWebAuthenticationSession` that app started catches.
pub const APP_CALLBACK: &str = "app.sandhouse://signed-in";

/// Binds the sealed value to this use: a code can't pass for a cookie.
const SEAL_NAME: &str = "ant_app_code";
/// How long the app has to trade the code.
const CODE_SECONDS: i64 = 120;

/// What the app sent to start: where it listens and what to echo back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppFlow {
    /// The desktop apps' loopback port; `None` for the iOS app, which comes
    /// back through `APP_CALLBACK`.
    #[serde(default)]
    pub port: Option<u16>,
    /// The app's own CSRF check, returned as it was.
    pub state: String,
    /// base64url(SHA-256(verifier)), as in PKCE's S256.
    pub challenge: String,
}

impl AppFlow {
    /// `None` unless it's what an app makes: a real port or none, a state of
    /// 16 to 64 URL-safe characters, and a 43-character S256 challenge.
    pub fn new(port: Option<u16>, state: String, challenge: String) -> Option<Self> {
        let ok = port != Some(0) && url_safe(&state, 16..=64) && url_safe(&challenge, 43..=43);
        ok.then_some(Self { port, state, challenge })
    }

    /// Where the browser goes to hand `pairs` back to the app.
    pub fn back(&self, pairs: &[(&str, &str)]) -> String {
        let base = match self.port {
            Some(port) => format!("http://127.0.0.1:{port}/"),
            None => APP_CALLBACK.to_owned(),
        };
        let pairs = std::iter::once(("state", self.state.as_str())).chain(pairs.iter().copied());
        Url::parse_with_params(&base, pairs).expect("loopback URL parses").into()
    }
}

fn url_safe(text: &str, len: std::ops::RangeInclusive<usize>) -> bool {
    len.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    user: Uuid,
    challenge: String,
    /// Unix seconds.
    expires: i64,
}

/// The code for the app: `user`, for whoever holds `challenge`'s verifier,
/// until two minutes after `now` (Unix seconds).
pub fn seal(key: &Key, user: Uuid, challenge: &str, now: i64) -> String {
    let sealed = Sealed { user, challenge: challenge.to_owned(), expires: now + CODE_SECONDS };
    seal_value(key, SEAL_NAME, &sealed)
}

/// Who `code` signs in, if it's ours, still good at `now`, and `verifier`
/// is the one its challenge was made from.
pub fn open(key: &Key, code: &str, verifier: &str, now: i64) -> Option<Uuid> {
    let sealed: Sealed = open_value(key, SEAL_NAME, code)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (now <= sealed.expires && challenge == sealed.challenge).then_some(sealed.user)
}

/// `value` as JSON, encrypted and signed with the cookie key, for the
/// browser to carry: only this server can read it or make one. `name`
/// binds it to one use, so one kind can't pass for another.
pub fn seal_value<T: Serialize>(key: &Key, name: &'static str, value: &T) -> String {
    let json = serde_json::to_string(value).expect("sealed values serialize");
    let mut jar = cookie::CookieJar::new();
    jar.private_mut(key).add(Cookie::new(name, json));
    jar.get(name).expect("just added").value().to_owned()
}

/// What `seal_value` sealed as `name`, if `text` is that.
pub fn open_value<T: DeserializeOwned>(key: &Key, name: &'static str, text: &str) -> Option<T> {
    let jar = cookie::CookieJar::new();
    let opened = jar.private(key).decrypt(Cookie::new(name, text.to_owned()))?;
    serde_json::from_str(opened.value()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFIER: &str = "a-verifier-the-app-made-and-kept-to-itself";

    fn challenge() -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()))
    }

    #[test]
    fn opens_with_the_verifier_in_time() {
        let key = Key::generate();
        let user = Uuid::new_v4();
        let code = seal(&key, user, &challenge(), 1_000);
        assert_eq!(open(&key, &code, VERIFIER, 1_000 + CODE_SECONDS), Some(user));
    }

    #[test]
    fn refuses_late_wrong_verifier_or_other_key() {
        let key = Key::generate();
        let code = seal(&key, Uuid::new_v4(), &challenge(), 1_000);
        assert_eq!(open(&key, &code, VERIFIER, 1_001 + CODE_SECONDS), None);
        assert_eq!(open(&key, &code, "someone-else's-guess", 1_000), None);
        assert_eq!(open(&Key::generate(), &code, VERIFIER, 1_000), None);
        assert_eq!(open(&key, "not a code", VERIFIER, 1_000), None);
    }

    #[test]
    fn checks_what_the_app_sends() {
        let state = "abcdefghijklmnop".to_owned();
        assert!(AppFlow::new(Some(4242), state.clone(), challenge()).is_some());
        assert!(AppFlow::new(None, state.clone(), challenge()).is_some());
        assert!(AppFlow::new(Some(0), state.clone(), challenge()).is_none());
        assert!(AppFlow::new(Some(4242), "short".into(), challenge()).is_none());
        assert!(AppFlow::new(Some(4242), state.clone(), "too-short".into()).is_none());
        assert!(AppFlow::new(Some(4242), "abcdefghijklmnop&x=1".into(), challenge()).is_none());
    }

    #[test]
    fn hands_back_to_the_loopback_port() {
        let flow = AppFlow::new(Some(4242), "abcdefghijklmnop".into(), challenge()).unwrap();
        assert_eq!(
            flow.back(&[("code", "a+b/c=")]),
            "http://127.0.0.1:4242/?state=abcdefghijklmnop&code=a%2Bb%2Fc%3D"
        );
        let ios = AppFlow::new(None, "abcdefghijklmnop".into(), challenge()).unwrap();
        assert_eq!(ios.back(&[("code", "x")]), "app.sandhouse://signed-in?state=abcdefghijklmnop&code=x");
    }
}
