//! A client for one of our own services on the private network, the PDF
//! service (`pdf`) and the LaTeX service (`latex`): its address from an
//! environment variable, an HTTP client that never leaves our network, its
//! healthcheck, and posting it JSON.

use std::{env, time::Duration};

use axum::body::Bytes;
use openidconnect::reqwest;
use serde::Serialize;

#[derive(Clone)]
pub struct ServiceClient {
    /// The service's address, without a trailing slash; `None` when its
    /// variable isn't set.
    base: Option<String>,
    http: reqwest::Client,
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// The service's variable isn't set.
    #[error("not set up")]
    NotSetUp,
    /// The service is down or timed out.
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    /// It answered, with something other than a success.
    #[error("status {0}")]
    Status(reqwest::StatusCode),
    /// What we sent or what it answered isn't the JSON it should be.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl ServiceClient {
    /// The service at `var`'s address. Without one, says at start that
    /// `unavailable` (what can't be done here). `timeout` is how long one
    /// request may take, waiting in the service's queue included.
    pub fn from_env(var: &str, timeout: Duration, unavailable: &str) -> reqwest::Result<Self> {
        let base =
            env::var(var).ok().map(|url| url.trim().trim_end_matches('/').to_owned()).filter(|url| !url.is_empty());
        if base.is_none() {
            tracing::warn!("{var} isn't set, so {unavailable}");
        }
        let http = reqwest::Client::builder()
            // Only ever the service on our own network.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(timeout)
            .build()?;
        Ok(Self { base, http })
    }

    /// Whether there's a service to call.
    pub fn set_up(&self) -> bool {
        self.base.is_some()
    }

    /// Where the service answers its healthcheck (`/isalive`); `None` when
    /// it isn't set up.
    pub fn health_url(&self) -> Option<String> {
        Some(format!("{}/health", self.base.as_deref()?))
    }

    /// Posts `body` as JSON to `path` (`/pdf`), and answers the body of a
    /// successful response.
    pub async fn post_json(&self, path: &str, body: &impl Serialize) -> Result<Bytes, ServiceError> {
        let base = self.base.as_deref().ok_or(ServiceError::NotSetUp)?;
        let response = self
            .http
            .post(format!("{base}{path}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(body)?)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(ServiceError::Status(response.status()));
        }
        Ok(response.bytes().await?)
    }
}
