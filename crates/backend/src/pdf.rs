//! Export to PDF, the app's half: asks the PDF service (`crates/pdf`,
//! `ant-pdf`, its own container) to lay out a page the reader may see.
//! The routes that check that and answer the file are `routes::pdf`.
//!
//! The service is at `PDF_URL` (`http://pdf:8090` in the dev stack).
//! Without it, exporting answers that it isn't set up here.

use std::{env, time::Duration};

use models::pdf::PdfRequest;
use openidconnect::reqwest;

#[derive(Clone)]
pub struct PdfClient {
    /// Where `POST /pdf` goes; `None` when `PDF_URL` isn't set.
    endpoint: Option<String>,
    http: reqwest::Client,
}

#[derive(Debug)]
pub enum PdfError {
    /// `PDF_URL` isn't set.
    NotSetUp,
    /// The service is down, timed out, or couldn't make it.
    Failed(String),
}

impl PdfClient {
    pub fn from_env() -> reqwest::Result<Self> {
        let endpoint = env::var("PDF_URL")
            .ok()
            .map(|url| url.trim().trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty())
            .map(|url| format!("{url}/pdf"));
        if endpoint.is_none() {
            tracing::warn!("PDF_URL isn't set, so pages can't be exported to PDF");
        }
        let http = reqwest::Client::builder()
            // Only ever the service on our own network.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            // Fetching a page's pictures and laying out a long one; and it
            // may wait for other exports first.
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self { endpoint, http })
    }

    /// Where the service answers its healthcheck (`/isalive`); `None` when
    /// `PDF_URL` isn't set.
    pub fn health_url(&self) -> Option<String> {
        let base = self.endpoint.as_deref()?.strip_suffix("/pdf")?;
        Some(format!("{base}/health"))
    }

    /// The page as a PDF.
    pub async fn render(&self, request: &PdfRequest) -> Result<Vec<u8>, PdfError> {
        let endpoint = self.endpoint.as_deref().ok_or(PdfError::NotSetUp)?;
        let body = serde_json::to_vec(request).map_err(|err| PdfError::Failed(err.to_string()))?;
        let response = self
            .http
            .post(endpoint)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|err| PdfError::Failed(err.to_string()))?;
        if !response.status().is_success() {
            return Err(PdfError::Failed(format!("status {}", response.status())));
        }
        let pdf = response.bytes().await.map_err(|err| PdfError::Failed(err.to_string()))?;
        Ok(pdf.to_vec())
    }
}
