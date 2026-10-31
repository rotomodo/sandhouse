//! Checking the identity token Sign in with Apple gives the app: a JWT
//! Apple signs, saying who signed in. Apart from the network side
//! (`auth::apple`), so it's tested without Apple.

use std::fmt;

use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::{Deserialize, Deserializer};
use sha2::{Digest, Sha256};

/// Who issues identity tokens, and the audience of our client secrets.
pub const ISSUER: &str = "https://appleid.apple.com";

/// Who Apple says signed in.
#[derive(Debug, PartialEq, Eq)]
pub struct AppleIdentity {
    /// Apple's stable id for this person.
    pub subject: String,
    /// `None` when the token has none or Apple doesn't vouch for it. Private
    /// relay addresses count: Apple forwards them to the person.
    pub email: Option<String>,
}

#[derive(Debug)]
pub enum IdentityError {
    Token(jsonwebtoken::errors::Error),
    /// Not the nonce the app asked for: a token meant for another sign-in.
    Nonce,
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(err) => write!(f, "{err}"),
            Self::Nonce => write!(f, "nonce doesn't match"),
        }
    }
}

impl std::error::Error for IdentityError {}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    email: Option<String>,
    #[serde(default, deserialize_with = "bool_or_string")]
    email_verified: bool,
    nonce: Option<String>,
}

/// Apple has sent `email_verified` both as `true` and as `"true"`.
fn bool_or_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        Bool(bool),
        Text(String),
    }
    Ok(match Option::<Flag>::deserialize(deserializer)? {
        Some(Flag::Bool(flag)) => flag,
        Some(Flag::Text(text)) => text == "true",
        None => false,
    })
}

/// Checks `token`'s signature with `key`, that Apple issued it to
/// `client_id` (our bundle id) and it hasn't expired, and that it carries the
/// app's nonce. The app sends Apple the SHA-256 of `raw_nonce` and us the
/// nonce itself, so a token caught on its way can't be replayed.
pub fn verify(
    token: &str,
    key: &DecodingKey,
    algorithm: Algorithm,
    client_id: &str,
    raw_nonce: &str,
) -> Result<AppleIdentity, IdentityError> {
    let mut validation = Validation::new(algorithm);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    let claims = decode::<Claims>(token, key, &validation).map_err(IdentityError::Token)?.claims;

    if raw_nonce.is_empty() || claims.nonce.as_deref() != Some(nonce_hash(raw_nonce).as_str()) {
        return Err(IdentityError::Nonce);
    }
    let email = claims.email.filter(|_| claims.email_verified);
    Ok(AppleIdentity { subject: claims.sub, email })
}

/// What the app puts in its request to Apple: `raw`'s SHA-256, in hex.
pub fn nonce_hash(raw: &str) -> String {
    Sha256::digest(raw.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use jsonwebtoken::{EncodingKey, Header, encode, get_current_timestamp};
    use serde_json::{Value, json};

    use super::*;

    // A throwaway P-256 key, only ever used here. Apple signs with RS256;
    // the checks are the same.
    const PRIVATE: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgfeznd6c5Pdt+mO1d
uG7RILboccIfNmYaZpLAVlW4uMahRANCAASfoJ5oclqWtr+kQGA5YCfJk8dso2gq
ke/+xoJ9818CKdP43EMPsmZk6qTnzV1NPPU17BeiDROnqds39RObPS0p
-----END PRIVATE KEY-----";
    const PUBLIC: &str = "-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEn6CeaHJalra/pEBgOWAnyZPHbKNo
KpHv/saCffNfAinT+NxDD7JmZOqk581dTTz1NewXog0Tp6nbN/UTmz0tKQ==
-----END PUBLIC KEY-----";
    const CLIENT: &str = "app.sandhouse";

    fn claims() -> Value {
        json!({
            "iss": ISSUER,
            "aud": CLIENT,
            "sub": "001234.abcd",
            "exp": get_current_timestamp() + 600,
            "email": "x7@privaterelay.appleid.com",
            "email_verified": true,
            "nonce": nonce_hash("raw-nonce"),
        })
    }

    fn check(claims: &Value, raw_nonce: &str) -> Result<AppleIdentity, IdentityError> {
        let key = EncodingKey::from_ec_pem(PRIVATE.as_bytes()).unwrap();
        let token = encode(&Header::new(Algorithm::ES256), claims, &key).unwrap();
        let public = DecodingKey::from_ec_pem(PUBLIC.as_bytes()).unwrap();
        verify(&token, &public, Algorithm::ES256, CLIENT, raw_nonce)
    }

    #[test]
    fn a_good_token_gives_the_subject_and_email() {
        let identity = check(&claims(), "raw-nonce").unwrap();
        assert_eq!(identity.subject, "001234.abcd");
        assert_eq!(identity.email.as_deref(), Some("x7@privaterelay.appleid.com"));
    }

    #[test]
    fn email_verified_may_be_a_string() {
        let mut claims = claims();
        claims["email_verified"] = json!("true");
        assert!(check(&claims, "raw-nonce").unwrap().email.is_some());
        claims["email_verified"] = json!("false");
        assert!(check(&claims, "raw-nonce").unwrap().email.is_none());
    }

    #[test]
    fn unverified_or_missing_emails_are_dropped() {
        let mut claims = claims();
        claims.as_object_mut().unwrap().remove("email_verified");
        assert_eq!(check(&claims, "raw-nonce").unwrap().email, None);
    }

    #[test]
    fn the_nonce_must_match() {
        assert!(matches!(check(&claims(), "other"), Err(IdentityError::Nonce)));
        assert!(matches!(check(&claims(), ""), Err(IdentityError::Nonce)));
        let mut claims = claims();
        claims.as_object_mut().unwrap().remove("nonce");
        assert!(matches!(check(&claims, "raw-nonce"), Err(IdentityError::Nonce)));
    }

    #[test]
    fn other_apps_issuers_and_old_tokens_are_refused() {
        for (field, value) in [
            ("aud", json!("com.someone.else")),
            ("iss", json!("https://accounts.google.com")),
            ("exp", json!(get_current_timestamp() - 3600)),
        ] {
            let mut claims = claims();
            claims[field] = value;
            assert!(matches!(check(&claims, "raw-nonce"), Err(IdentityError::Token(_))), "{field}");
        }
    }
}
