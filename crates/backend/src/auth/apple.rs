//! Sign in with Apple, from the apps (`routes::apple`), two ways:
//!
//! - The iOS app shows Apple's own sheet and posts what comes back to
//!   `/api/auth/apple/native`. It signs in as the App ID (APPLE_CLIENT_ID,
//!   `app.sandhouse`).
//! - The Mac app can't show the sheet: Apple doesn't grant Sign in with
//!   Apple to Developer ID apps, which is how it's shipped. It signs in
//!   through the system's browser instead, with Apple's web flow, like
//!   Google on the desktop (`auth::app_sign_in`). That signs in as a
//!   Services ID (APPLE_SERVICES_ID) grouped with the App ID, so Apple gives
//!   the person the same id either way.
//!
//! The website doesn't offer it; Apple only requires it in apps. See
//! docs/guides/native-apps.md.
//!
//! Besides checking identity tokens (`apple_identity`), we trade each
//! sign-in's one-time code for a refresh token and keep it, because deleting
//! an account must revoke it (App Review 5.1.1(v)). Both calls to Apple
//! authenticate with a client secret: a short-lived JWT signed with our key
//! from the developer portal.

use std::{
    env,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, decode_header, encode, get_current_timestamp,
    jwk::{Jwk, JwkSet},
};
use openidconnect::reqwest;
use serde::{Deserialize, Serialize};

use super::apple_identity::{self, AppleIdentity, ISSUER};
use crate::locks::RwLockExt;

/// `user_identities.provider` for Apple sign-ins.
pub const PROVIDER: &str = "apple";

const KEYS_URL: &str = "https://appleid.apple.com/auth/keys";
const AUTHORIZE_URL: &str = "https://appleid.apple.com/auth/authorize";
const TOKEN_URL: &str = "https://appleid.apple.com/auth/token";
const REVOKE_URL: &str = "https://appleid.apple.com/auth/revoke";

/// Apple rotates the keys it signs identity tokens with.
const REFRESH_KEYS_AFTER: Duration = Duration::from_secs(60 * 60);
/// A token signed with a key we don't know fetches the keys again (Apple may
/// have just rotated), but no more often than this.
const REFETCH_UNKNOWN_AFTER: Duration = Duration::from_secs(60);

type Error = Box<dyn std::error::Error + Send + Sync>;

pub struct Apple {
    http: reqwest::Client,
    /// The app's bundle id (`app.sandhouse`): the sheet's tokens' audience.
    client_id: String,
    /// The Services ID the browser sign-in goes through, and where Apple
    /// sends the browser back to; `None` turns that sign-in off.
    web: Option<Web>,
    team_id: String,
    key_id: String,
    key: EncodingKey,
    keys: RwLock<Option<(Instant, JwkSet)>>,
}

struct Web {
    services_id: String,
    redirect_uri: String,
}

impl Apple {
    /// `None` (with a log line) unless APPLE_CLIENT_ID, APPLE_TEAM_ID,
    /// APPLE_KEY_ID and APPLE_PRIVATE_KEY are all set and the key works, so
    /// the server still starts and the Apple routes answer 503. The browser
    /// sign-in also needs APPLE_SERVICES_ID, and Apple sends the browser
    /// back to `public_url`'s `/api/auth/apple/callback`.
    pub fn from_env(public_url: &str) -> Option<Arc<Self>> {
        let vars = ["APPLE_CLIENT_ID", "APPLE_TEAM_ID", "APPLE_KEY_ID", "APPLE_PRIVATE_KEY"]
            .map(|name| env::var(name).ok().filter(|value| !value.trim().is_empty()));
        let [Some(client_id), Some(team_id), Some(key_id), Some(private_key)] = vars else {
            tracing::warn!("APPLE_CLIENT_ID / _TEAM_ID / _KEY_ID / _PRIVATE_KEY not set; Sign in with Apple disabled");
            return None;
        };
        let web = match env::var("APPLE_SERVICES_ID").ok().filter(|id| !id.trim().is_empty()) {
            Some(services_id) => {
                Some(Web { services_id, redirect_uri: format!("{public_url}/api/auth/apple/callback") })
            }
            None => {
                tracing::warn!("APPLE_SERVICES_ID not set; Sign in with Apple in the Mac app disabled");
                None
            }
        };
        match Self::new(client_id, team_id, key_id, &private_key, web) {
            Ok(apple) => Some(Arc::new(apple)),
            Err(err) => {
                tracing::error!("Sign in with Apple disabled, APPLE_PRIVATE_KEY doesn't work: {err}");
                None
            }
        }
    }

    fn new(
        client_id: String,
        team_id: String,
        key_id: String,
        private_key: &str,
        web: Option<Web>,
    ) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()?;
        let key = EncodingKey::from_ec_pem(key_pem(private_key).as_bytes())?;
        let apple = Self { http, client_id, team_id, key_id, key, web, keys: RwLock::new(None) };
        // A key that parses but can't sign (not P-256) fails here, not at the
        // first sign-in.
        apple.client_secret(&apple.client_id)?;
        Ok(apple)
    }

    /// The App ID, which the sheet signs in as.
    pub fn app_client(&self) -> &str {
        &self.client_id
    }

    /// The Services ID, which the browser sign-in goes through, if it's on.
    pub fn web_client(&self) -> Option<&str> {
        self.web.as_ref().map(|web| web.services_id.as_str())
    }

    /// Apple's sign-in page for the browser, which posts the result to our
    /// callback: the email scope (which is why it posts, not redirects),
    /// `state` returned as it was, and the nonce's hash in the identity
    /// token. `None` when the browser sign-in is off.
    pub fn authorize_url(&self, state: &str, raw_nonce: &str) -> Option<String> {
        let web = self.web.as_ref()?;
        let params = [
            ("client_id", web.services_id.as_str()),
            ("redirect_uri", &web.redirect_uri),
            ("response_type", "code id_token"),
            ("response_mode", "form_post"),
            ("scope", "email"),
            ("state", state),
            ("nonce", &apple_identity::nonce_hash(raw_nonce)),
        ];
        Some(url::Url::parse_with_params(AUTHORIZE_URL, params).expect("Apple's URL parses").into())
    }

    /// Checks an identity token issued to `client` (`app_client` or
    /// `web_client`); see `apple_identity::verify`.
    pub async fn verify(&self, token: &str, raw_nonce: &str, client: &str) -> Result<AppleIdentity, Error> {
        let kid = decode_header(token)?.kid.ok_or("identity token has no key id")?;
        let key = DecodingKey::from_jwk(&self.signing_key(&kid).await?)?;
        Ok(apple_identity::verify(token, &key, Algorithm::RS256, client, raw_nonce)?)
    }

    /// Apple's public key `kid`, from the cached set when it's there and fresh.
    async fn signing_key(&self, kid: &str) -> Result<Jwk, Error> {
        let cached = self.keys.read_locked().clone();
        if let Some((fetched_at, set)) = cached {
            let age = fetched_at.elapsed();
            match set.find(kid) {
                Some(jwk) if age < REFRESH_KEYS_AFTER => return Ok(jwk.clone()),
                None if age < REFETCH_UNKNOWN_AFTER => return Err(format!("unknown key id {kid}").into()),
                _ => {}
            }
        }
        let set: JwkSet = self.http.get(KEYS_URL).send().await?.error_for_status()?.json().await?;
        let jwk = set.find(kid).cloned();
        *self.keys.write_locked() = Some((Instant::now(), set));
        jwk.ok_or_else(|| format!("unknown key id {kid}").into())
    }

    /// Trades a sign-in's one-time `code`, issued to `client`, for a
    /// refresh token.
    pub async fn refresh_token(&self, code: &str, client: &str) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Tokens {
            refresh_token: String,
        }
        let secret = self.client_secret(client)?;
        let mut form = vec![
            ("client_id", client),
            ("client_secret", &secret),
            ("code", code),
            ("grant_type", "authorization_code"),
        ];
        // The browser's code has to name where it was sent, as the
        // authorization did.
        if let Some(web) = self.web.as_ref().filter(|web| web.services_id == client) {
            form.push(("redirect_uri", &web.redirect_uri));
        }
        let response = check(self.http.post(TOKEN_URL).form(&form).send().await?).await?;
        Ok(response.json::<Tokens>().await?.refresh_token)
    }

    /// Revokes a refresh token issued to `client` (the App ID when `None`:
    /// tokens kept before the client was), which also unlinks SandHouse in
    /// the person's Apple account settings.
    pub async fn revoke(&self, refresh_token: &str, client: Option<&str>) -> Result<(), Error> {
        let client = client.unwrap_or(&self.client_id);
        let secret = self.client_secret(client)?;
        let form = [
            ("client_id", client),
            ("client_secret", &secret),
            ("token", refresh_token),
            ("token_type_hint", "refresh_token"),
        ];
        check(self.http.post(REVOKE_URL).form(&form).send().await?).await?;
        Ok(())
    }

    /// What authenticates us to Apple as `client`: a JWT signed with our
    /// key, good for five minutes (Apple allows up to six months), made fresh
    /// for each call. The one key works for the App ID and the Services ID
    /// grouped with it.
    fn client_secret(&self, client: &str) -> Result<String, Error> {
        #[derive(Serialize)]
        struct Claims<'a> {
            iss: &'a str,
            sub: &'a str,
            aud: &'a str,
            iat: u64,
            exp: u64,
        }
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.key_id.clone());
        let now = get_current_timestamp();
        let claims = Claims { iss: &self.team_id, sub: client, aud: ISSUER, iat: now, exp: now + 5 * 60 };
        Ok(encode(&header, &claims, &self.key)?)
    }
}

/// `response`, or its status and body as the error. Apple's error bodies are
/// short JSON like `{"error":"invalid_grant"}`.
async fn check(response: reqwest::Response) -> Result<reqwest::Response, Error> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(format!("Apple answered {status}: {body}").into())
}

/// The `.p8` file's contents. Env files hold one line per value, so this
/// also takes the PEM with its line breaks written as `\n`, or only the
/// base64 between the BEGIN and END lines.
pub(crate) fn key_pem(raw: &str) -> String {
    let raw = raw.trim().replace("\\n", "\n");
    if raw.contains("-----BEGIN") {
        return raw;
    }
    format!("-----BEGIN PRIVATE KEY-----\n{raw}\n-----END PRIVATE KEY-----\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgfeznd6c5Pdt+mO1d\
                        uG7RILboccIfNmYaZpLAVlW4uMahRANCAASfoJ5oclqWtr+kQGA5YCfJk8dso2gq\
                        ke/+xoJ9818CKdP43EMPsmZk6qTnzV1NPPU17BeiDROnqds39RObPS0p";

    fn apple(private_key: &str) -> Result<Apple, Error> {
        let web = Web {
            services_id: "app.sandhouse.web".into(),
            redirect_uri: "https://sandhouse.test/api/auth/apple/callback".into(),
        };
        Apple::new("app.sandhouse".into(), "TEAM123456".into(), "KEY1234567".into(), private_key, Some(web))
    }

    #[test]
    fn the_key_can_be_given_as_a_pem_on_one_line_or_as_its_body() {
        let one_line = format!("-----BEGIN PRIVATE KEY-----\\n{BODY}\\n-----END PRIVATE KEY-----");
        for key in [one_line.as_str(), BODY] {
            assert!(apple(key).is_ok(), "{key}");
        }
        assert!(apple("not a key").is_err());
    }

    #[test]
    fn client_secrets_name_our_team_app_and_key() {
        let secret = apple(BODY).unwrap().client_secret("app.sandhouse").unwrap();
        let header = decode_header(&secret).unwrap();
        assert_eq!(header.alg, Algorithm::ES256);
        assert_eq!(header.kid.as_deref(), Some("KEY1234567"));

        let mut validation = jsonwebtoken::Validation::new(Algorithm::ES256);
        validation.set_audience(&[ISSUER]);
        validation.set_issuer(&["TEAM123456"]);
        validation.sub = Some("app.sandhouse".into());
        let public = DecodingKey::from_ec_pem(
            b"-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEn6CeaHJalra/pEBgOWAnyZPHbKNo
KpHv/saCffNfAinT+NxDD7JmZOqk581dTTz1NewXog0Tp6nbN/UTmz0tKQ==
-----END PUBLIC KEY-----",
        )
        .unwrap();
        jsonwebtoken::decode::<serde_json::Value>(&secret, &public, &validation).unwrap();
    }

    #[test]
    fn the_browser_goes_to_apple_as_the_services_id() {
        let url = url::Url::parse(&apple(BODY).unwrap().authorize_url("sealed-state", "raw-nonce").unwrap()).unwrap();
        let get = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
        assert_eq!(url.host_str(), Some("appleid.apple.com"));
        assert_eq!(get("client_id").as_deref(), Some("app.sandhouse.web"));
        assert_eq!(get("redirect_uri").as_deref(), Some("https://sandhouse.test/api/auth/apple/callback"));
        assert_eq!(get("response_mode").as_deref(), Some("form_post"));
        assert_eq!(get("state").as_deref(), Some("sealed-state"));
        assert_eq!(get("nonce"), Some(apple_identity::nonce_hash("raw-nonce")));
    }
}
