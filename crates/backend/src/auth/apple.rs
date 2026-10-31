//! Sign in with Apple, from the iOS and macOS apps: the app shows Apple's
//! own sheet and posts what comes back to `/api/auth/apple/native`
//! (`routes::apple`). The website doesn't offer it; Apple only requires it
//! in apps. See docs/guides/native-apps.md.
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

/// `user_identities.provider` for Apple sign-ins.
pub const PROVIDER: &str = "apple";

const KEYS_URL: &str = "https://appleid.apple.com/auth/keys";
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
    /// The app's bundle id (`app.sandhouse`): identity tokens' audience.
    client_id: String,
    team_id: String,
    key_id: String,
    key: EncodingKey,
    keys: RwLock<Option<(Instant, JwkSet)>>,
}

impl Apple {
    /// `None` (with a log line) unless APPLE_CLIENT_ID, APPLE_TEAM_ID,
    /// APPLE_KEY_ID and APPLE_PRIVATE_KEY are all set and the key works, so
    /// the server still starts and the Apple route answers 503.
    pub fn from_env() -> Option<Arc<Self>> {
        let vars = ["APPLE_CLIENT_ID", "APPLE_TEAM_ID", "APPLE_KEY_ID", "APPLE_PRIVATE_KEY"]
            .map(|name| env::var(name).ok().filter(|value| !value.trim().is_empty()));
        let [Some(client_id), Some(team_id), Some(key_id), Some(private_key)] = vars else {
            tracing::warn!("APPLE_CLIENT_ID / _TEAM_ID / _KEY_ID / _PRIVATE_KEY not set; Sign in with Apple disabled");
            return None;
        };
        match Self::new(client_id, team_id, key_id, &private_key) {
            Ok(apple) => Some(Arc::new(apple)),
            Err(err) => {
                tracing::error!("Sign in with Apple disabled, APPLE_PRIVATE_KEY doesn't work: {err}");
                None
            }
        }
    }

    fn new(client_id: String, team_id: String, key_id: String, private_key: &str) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()?;
        let key = EncodingKey::from_ec_pem(key_pem(private_key).as_bytes())?;
        let apple = Self { http, client_id, team_id, key_id, key, keys: RwLock::new(None) };
        // A key that parses but can't sign (not P-256) fails here, not at the
        // first sign-in.
        apple.client_secret()?;
        Ok(apple)
    }

    /// Checks an identity token from the app; see `apple_identity::verify`.
    pub async fn verify(&self, token: &str, raw_nonce: &str) -> Result<AppleIdentity, Error> {
        let kid = decode_header(token)?.kid.ok_or("identity token has no key id")?;
        let key = DecodingKey::from_jwk(&self.signing_key(&kid).await?)?;
        Ok(apple_identity::verify(token, &key, Algorithm::RS256, &self.client_id, raw_nonce)?)
    }

    /// Apple's public key `kid`, from the cached set when it's there and fresh.
    async fn signing_key(&self, kid: &str) -> Result<Jwk, Error> {
        let cached = self.keys.read().unwrap().clone();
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
        *self.keys.write().unwrap() = Some((Instant::now(), set));
        jwk.ok_or_else(|| format!("unknown key id {kid}").into())
    }

    /// Trades a sign-in's one-time `code` for a refresh token.
    pub async fn refresh_token(&self, code: &str) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Tokens {
            refresh_token: String,
        }
        let secret = self.client_secret()?;
        let form = [
            ("client_id", self.client_id.as_str()),
            ("client_secret", &secret),
            ("code", code),
            ("grant_type", "authorization_code"),
        ];
        let response = check(self.http.post(TOKEN_URL).form(&form).send().await?).await?;
        Ok(response.json::<Tokens>().await?.refresh_token)
    }

    /// Revokes a refresh token, which also unlinks SandHouse in the person's
    /// Apple account settings.
    pub async fn revoke(&self, refresh_token: &str) -> Result<(), Error> {
        let secret = self.client_secret()?;
        let form = [
            ("client_id", self.client_id.as_str()),
            ("client_secret", &secret),
            ("token", refresh_token),
            ("token_type_hint", "refresh_token"),
        ];
        check(self.http.post(REVOKE_URL).form(&form).send().await?).await?;
        Ok(())
    }

    /// What authenticates us to Apple: a JWT signed with our key, good for
    /// five minutes (Apple allows up to six months), made fresh for each call.
    fn client_secret(&self) -> Result<String, Error> {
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
        let claims = Claims { iss: &self.team_id, sub: &self.client_id, aud: ISSUER, iat: now, exp: now + 5 * 60 };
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
fn key_pem(raw: &str) -> String {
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
        Apple::new("app.sandhouse".into(), "TEAM123456".into(), "KEY1234567".into(), private_key)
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
        let secret = apple(BODY).unwrap().client_secret().unwrap();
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
}
