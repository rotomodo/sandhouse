//! Export to PDF, the app's half: asks the PDF service (`crates/pdf`,
//! `ant-pdf`, its own container) to lay out a page the reader may see.
//! The routes that check that and answer the file are `routes::pdf`.
//!
//! The service is at `PDF_URL` (`http://pdf:8090` in the dev stack).
//! Without it, exporting answers that it isn't set up here.

use std::time::Duration;

use models::pdf::PdfRequest;
use openidconnect::reqwest;

use crate::service::{ServiceClient, ServiceError};

#[derive(Clone)]
pub struct PdfClient(ServiceClient);

/// `NotSetUp` when `PDF_URL` isn't set; otherwise the service is down,
/// timed out, or couldn't make it.
pub type PdfError = ServiceError;

impl PdfClient {
    pub fn from_env() -> reqwest::Result<Self> {
        // Fetching a page's pictures and laying out a long one; and it may
        // wait for other exports first.
        let timeout = Duration::from_secs(60);
        ServiceClient::from_env("PDF_URL", timeout, "pages can't be exported to PDF").map(Self)
    }

    /// Where the service answers its healthcheck (`/isalive`); `None` when
    /// `PDF_URL` isn't set.
    pub fn health_url(&self) -> Option<String> {
        self.0.health_url()
    }

    /// The page as a PDF.
    pub async fn render(&self, request: &PdfRequest) -> Result<Vec<u8>, PdfError> {
        Ok(self.0.post_json("/pdf", request).await?.to_vec())
    }
}
