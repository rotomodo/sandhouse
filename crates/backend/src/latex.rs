//! Compiling LaTeX documents, the app's half: sends a document's files to
//! the LaTeX service (`crates/latex`, `ant-latex`, its own sandboxed
//! container) and hands back what it answers. Who may compile what is
//! `actions::latex::compile`'s to check.
//!
//! The service is at `LATEX_URL` (`http://latex:8091` in the dev stack).
//! Without it, compiling answers that it isn't set up here.

use std::{env, time::Duration};

use models::latex::{CompileRequest, CompileResult};
use openidconnect::reqwest;

#[derive(Clone)]
pub struct LatexClient {
    /// Where `POST /compile` goes; `None` when `LATEX_URL` isn't set.
    endpoint: Option<String>,
    http: reqwest::Client,
}

#[derive(Debug)]
pub enum LatexError {
    /// `LATEX_URL` isn't set.
    NotSetUp,
    /// The service is down, timed out, or answered something else.
    Failed(String),
}

impl LatexClient {
    pub fn from_env() -> reqwest::Result<Self> {
        let endpoint = env::var("LATEX_URL")
            .ok()
            .map(|url| url.trim().trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty())
            .map(|url| format!("{url}/compile"));
        if endpoint.is_none() {
            tracing::warn!("LATEX_URL isn't set, so LaTeX documents can't be compiled");
        }
        let http = reqwest::Client::builder()
            // Only ever the service on our own network.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            // A long document, BibTeX and the reruns it takes, and other
            // compiles queued before it; the service stops its own at a
            // minute or two.
            .timeout(Duration::from_secs(240))
            .build()?;
        Ok(Self { endpoint, http })
    }

    /// Where the service answers its healthcheck (`/isalive`); `None` when
    /// `LATEX_URL` isn't set.
    pub fn health_url(&self) -> Option<String> {
        let base = self.endpoint.as_deref()?.strip_suffix("/compile")?;
        Some(format!("{base}/health"))
    }

    /// Whether there's a service to compile with.
    pub fn set_up(&self) -> bool {
        self.endpoint.is_some()
    }

    pub async fn compile(&self, request: &CompileRequest) -> Result<CompileResult, LatexError> {
        let endpoint = self.endpoint.as_deref().ok_or(LatexError::NotSetUp)?;
        let body = serde_json::to_vec(request).map_err(|err| LatexError::Failed(err.to_string()))?;
        let response = self
            .http
            .post(endpoint)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|err| LatexError::Failed(err.to_string()))?;
        if !response.status().is_success() {
            return Err(LatexError::Failed(format!("status {}", response.status())));
        }
        let bytes = response.bytes().await.map_err(|err| LatexError::Failed(err.to_string()))?;
        serde_json::from_slice(&bytes).map_err(|err| LatexError::Failed(err.to_string()))
    }
}
