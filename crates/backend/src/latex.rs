//! Compiling LaTeX documents, the app's half: sends a document's files to
//! the LaTeX service (`crates/latex`, `ant-latex`, its own sandboxed
//! container) and hands back what it answers. Who may compile what is
//! `actions::latex::compile`'s to check.
//!
//! The service is at `LATEX_URL` (`http://latex:8091` in the dev stack).
//! Without it, compiling answers that it isn't set up here.

use std::time::Duration;

use models::latex::{CompileRequest, CompileResult};
use openidconnect::reqwest;

use crate::service::{ServiceClient, ServiceError};

#[derive(Clone)]
pub struct LatexClient(ServiceClient);

/// `NotSetUp` when `LATEX_URL` isn't set; otherwise the service is down,
/// timed out, or answered something else.
pub type LatexError = ServiceError;

impl LatexClient {
    pub fn from_env() -> reqwest::Result<Self> {
        // A long document, BibTeX and the reruns it takes, and other
        // compiles queued before it; the service stops its own at a minute
        // or two.
        let timeout = Duration::from_secs(240);
        ServiceClient::from_env("LATEX_URL", timeout, "LaTeX documents can't be compiled").map(Self)
    }

    /// Where the service answers its healthcheck (`/isalive`); `None` when
    /// `LATEX_URL` isn't set.
    pub fn health_url(&self) -> Option<String> {
        self.0.health_url()
    }

    /// Whether there's a service to compile with.
    pub fn set_up(&self) -> bool {
        self.0.set_up()
    }

    pub async fn compile(&self, request: &CompileRequest) -> Result<CompileResult, LatexError> {
        let body = self.0.post_json("/compile", request).await?;
        Ok(serde_json::from_slice(&body)?)
    }
}
