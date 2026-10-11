//! Icons for the sites people link to from their profiles.
//!
//! They come from Google's favicon service, never from the linked sites:
//! the server only ever talks to Google, so a link can't point it at
//! anything on our own network. What comes back is redrawn like an upload
//! (`server::images`) and cached in `link_sites`, so each site is looked up
//! about once a month however many people link to it, and visitors' browsers
//! never talk to Google.
//!
//! Only domains in `link_sites` are looked up, and those get there by being
//! saved in someone's profile, so the icon route can't be used to make us
//! fetch arbitrary sites.

use std::time::Duration;

use chrono::{TimeDelta, Utc};
use openidconnect::reqwest;

use crate::server::{
    db,
    images::{self, Encoded, Fit, ImageError},
    state::AppState,
};

const SERVICE: &str = "https://www.google.com/s2/favicons";
/// Asked for at this size, and stored no bigger.
const ICON_SIZE: u32 = 64;
/// Favicons are a few KB; anything much bigger isn't one.
const MAX_BYTES: usize = 256 * 1024;
/// How long a found icon is trusted before asking again.
const FRESH_FOR: TimeDelta = TimeDelta::days(30);
/// Sites without an icon get asked again sooner, in case they add one.
const MISSING_FRESH_FOR: TimeDelta = TimeDelta::days(1);

/// An HTTP client for Google's favicon service. It answers with a redirect
/// to `*.gstatic.com`; redirects anywhere else aren't followed.
#[derive(Clone)]
pub struct IconClient(reqwest::Client);

impl IconClient {
    pub fn new() -> reqwest::Result<Self> {
        let redirects = reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            let to_google = url.scheme() == "https" && url.host_str().is_some_and(is_google);
            if to_google && attempt.previous().len() < 3 { attempt.follow() } else { attempt.stop() }
        });
        let client = reqwest::Client::builder()
            .redirect(redirects)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(6))
            .build()?;
        Ok(Self(client))
    }

    /// `Ok(None)` when Google has no icon for the site; `Err` when the lookup
    /// itself failed and is worth trying again later. Sites on a host's
    /// subdomain (`maya.itch.io`, `you.github.io`) often have no icon of
    /// their own, so those fall back to the host's.
    async fn fetch(&self, domain: &str) -> Result<Option<Encoded>, String> {
        if let Some(icon) = self.fetch_one(domain).await? {
            return Ok(Some(icon));
        }
        match parent(domain) {
            Some(parent) => self.fetch_one(parent).await,
            None => Ok(None),
        }
    }

    async fn fetch_one(&self, domain: &str) -> Result<Option<Encoded>, String> {
        let size = ICON_SIZE.to_string();
        let mut response = self
            .0
            .get(SERVICE)
            .query(&[("domain", domain), ("sz", &size)])
            .send()
            .await
            .map_err(|err| err.to_string())?;

        // Google answers 404, with a generic globe, for sites it has no icon
        // for. Anything else unexpected (say, a redirect we didn't follow) is
        // treated as a failed lookup rather than "no icon".
        match response.status() {
            reqwest::StatusCode::OK => {}
            reqwest::StatusCode::NOT_FOUND => return Ok(None),
            status => return Err(format!("unexpected status {status}")),
        }

        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(format!("icon over {MAX_BYTES} bytes"));
            }
            body.extend_from_slice(&chunk);
        }

        match images::process(body, Fit::Within(ICON_SIZE)).await {
            Ok(icon) => Ok(Some(icon)),
            Err(ImageError::NotAnImage) => Ok(None),
            Err(ImageError::Internal) => Err("couldn't redraw the icon".into()),
        }
    }
}

/// `itch.io` for `maya.itch.io`; `None` for a domain with only two labels.
fn parent(domain: &str) -> Option<&str> {
    let (_, rest) = domain.split_once('.')?;
    rest.contains('.').then_some(rest)
}

fn is_google(host: &str) -> bool {
    host == "www.google.com" || host.ends_with(".gstatic.com")
}

pub struct Icon {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The icon to show for `domain`, looked up first if it never was or the
/// last lookup is stale. `None` when nobody links to the domain or it has no
/// icon. A failed lookup falls back to the icon from last time, if any.
pub async fn icon(state: &AppState, domain: &str) -> sqlx::Result<Option<Icon>> {
    let Some(site) = db::link_sites::find(&state.db, domain).await? else {
        return Ok(None);
    };
    let cached = match (site.content_type, site.icon) {
        (Some(content_type), Some(data)) => Some(Icon { content_type, data }),
        _ => None,
    };

    let fresh_for = if cached.is_some() { FRESH_FOR } else { MISSING_FRESH_FOR };
    let fresh = site.fetched_at.is_some_and(|at| Utc::now() - at < fresh_for);
    if fresh {
        return Ok(cached);
    }

    match state.link_icons.fetch(domain).await {
        Ok(found) => {
            db::link_sites::set_icon(&state.db, domain, found.as_ref()).await?;
            tracing::info!(domain, found = found.is_some(), "looked up link icon");
            Ok(found.map(|icon| Icon { content_type: icon.content_type.to_owned(), data: icon.data }))
        }
        Err(err) => {
            tracing::warn!(domain, "link icon lookup failed: {err}");
            Ok(cached)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parents() {
        assert_eq!(parent("maya.itch.io"), Some("itch.io"));
        assert_eq!(parent("uk.linkedin.com"), Some("linkedin.com"));
        assert_eq!(parent("github.com"), None);
    }

    #[test]
    fn only_follows_redirects_to_google() {
        assert!(is_google("www.google.com"));
        assert!(is_google("t0.gstatic.com"));
        assert!(!is_google("gstatic.com.evil.test"));
        assert!(!is_google("google.com.evil.test"));
    }
}
