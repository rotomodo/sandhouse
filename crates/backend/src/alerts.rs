//! Where the team's alerts go: `SANDHOUSE_ALERT_WEBHOOK`, one webhook
//! address in Discord's shape (`{"content": ...}`), a SandHouse channel's
//! (docs/guides/webhooks.md) or Discord's own. Anything in the server that
//! tells the team something (`auth::signup_alerts`) posts through it. CI's
//! `notify` job posts to the same address, kept as a repository secret of
//! that name.
//!
//! Posts go in the background: one that fails is logged, never retried, and
//! never holds up what it's about.

use std::{env, fmt, time::Duration};

use serde_json::json;
use url::Url;

/// How long the webhook gets to answer.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The alert webhook. Its address is a secret (it's all posting takes), so
/// it's never logged.
#[derive(Clone)]
pub struct AlertWebhook {
    url: Url,
    http: reqwest::Client,
}

impl fmt::Debug for AlertWebhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlertWebhook").field("host", &self.url.host_str()).finish_non_exhaustive()
    }
}

impl AlertWebhook {
    /// `None` when SANDHOUSE_ALERT_WEBHOOK is unset or isn't an http(s)
    /// address (logged).
    pub fn from_env() -> Option<Self> {
        let webhook = Self::parse(&env::var("SANDHOUSE_ALERT_WEBHOOK").ok()?)?;
        tracing::info!(host = webhook.url.host_str(), "posting alerts to a webhook");
        Some(webhook)
    }

    fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let url = match Url::parse(raw) {
            Ok(url) if matches!(url.scheme(), "https" | "http") => url,
            _ => {
                tracing::error!("SANDHOUSE_ALERT_WEBHOOK: not an http(s) address, so alerts aren't posted");
                return None;
            }
        };
        match reqwest::Client::builder().timeout(TIMEOUT).build() {
            Ok(http) => Some(Self { url, http }),
            Err(err) => {
                tracing::error!("SANDHOUSE_ALERT_WEBHOOK: no HTTP client, so alerts aren't posted: {err}");
                None
            }
        }
    }

    /// Posts `content` (Markdown) in the background; `what` names the
    /// alert in the logs.
    pub fn post(&self, what: &'static str, content: String) {
        let request = self.http.post(self.url.clone()).json(&json!({ "content": content }));
        tokio::spawn(async move {
            match request.send().await.and_then(reqwest::Response::error_for_status) {
                Ok(_) => tracing::info!(what, "posted the alert"),
                // Without the address, which `reqwest::Error` shows.
                Err(err) => tracing::error!(
                    what,
                    status = err.status().map(|status| status.as_u16()),
                    timeout = err.is_timeout(),
                    "posting the alert failed"
                ),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::AlertWebhook;

    #[test]
    fn takes_only_http_addresses() {
        assert!(AlertWebhook::parse(" https://sandhouse.app/api/webhooks/a/b ").is_some());
        assert!(AlertWebhook::parse("").is_none());
        assert!(AlertWebhook::parse("ftp://example.com/hook").is_none());
        assert!(AlertWebhook::parse("not a url").is_none());
    }
}
