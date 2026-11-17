//! Fetching the pictures a page shows (`![alt](https://…)`), to put them in
//! its PDF.
//!
//! Anyone on a board picks these addresses, and this service sits on the
//! servers' private network, so it only fetches `https://` addresses on
//! the public internet: names are resolved here and any that lead to a
//! private, loopback or otherwise internal address are refused (redirects
//! too), and no proxy is used. What comes back must be a PNG, JPEG, GIF or
//! WebP of a sensible size, checked before Typst decodes it. A picture
//! that fails any of this shows as its alt text instead.
//!
//! Pictures uploaded to the board (`/api/card-images/…`) aren't fetched:
//! the app sends them with the page (`uploaded`).

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, stream};
use models::pdf::{MAX_UPLOADS, MAX_UPLOADS_BYTES, PdfUpload};
use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect,
};
use typst::foundations::Bytes;

/// At most this many pictures per page; the rest show as alt text.
const MAX_PICTURES: usize = 40;
/// Per picture, and for all of a page's together.
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 50 * 1024 * 1024;
/// Width times height, so a small file can't decode into gigabytes.
const MAX_PIXELS: u64 = 40_000_000;
/// Fetched this many at a time.
const AT_ONCE: usize = 6;

pub struct Fetcher(Client);

impl Fetcher {
    pub fn new() -> reqwest::Result<Self> {
        let redirects = redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 || !public_url(attempt.url()) { attempt.stop() } else { attempt.follow() }
        });
        let client = Client::builder()
            .dns_resolver(Arc::new(PublicOnly))
            .no_proxy()
            .redirect(redirects)
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(10))
            .user_agent("SandHouse PDF export (+https://sandhouse.app)")
            .build()?;
        Ok(Self(client))
    }

    /// The pictures at `urls` that could be fetched and are usable, with
    /// their addresses. Together they're at most `MAX_TOTAL_BYTES`, counted
    /// as they arrive, so downloads stop once a page has had its fill.
    pub async fn fetch(&self, urls: Vec<String>) -> Vec<(String, Bytes)> {
        let total = AtomicUsize::new(0);
        let total = &total;
        stream::iter(urls.into_iter().take(MAX_PICTURES))
            .map(|url| async move {
                match self.fetch_one(&url, total).await {
                    Ok(data) => Some((url, Bytes::new(data))),
                    Err(err) => {
                        tracing::info!(%url, %err, "picture left out of a PDF");
                        None
                    }
                }
            })
            .buffered(AT_ONCE)
            .filter_map(std::future::ready)
            .collect()
            .await
    }

    /// One picture, its bytes counted in `total` (the page's so far) as
    /// they arrive, and given back if it isn't used.
    async fn fetch_one(&self, url: &str, total: &AtomicUsize) -> Result<Vec<u8>, String> {
        if total.load(Ordering::Relaxed) >= MAX_TOTAL_BYTES {
            return Err(format!("the page's pictures are over {MAX_TOTAL_BYTES} bytes"));
        }
        let parsed = reqwest::Url::parse(url).map_err(|err| err.to_string())?;
        if !public_url(&parsed) {
            return Err("not a public https address".into());
        }
        let mut response = self.0.get(parsed).send().await.map_err(|err| err.to_string())?;
        if !response.status().is_success() {
            return Err(format!("status {}", response.status()));
        }
        let mut body = Vec::new();
        let read = read_body(&mut response, &mut body, total).await.and_then(|()| usable(&body));
        if let Err(err) = read {
            total.fetch_sub(body.len(), Ordering::Relaxed);
            return Err(err);
        }
        Ok(body)
    }
}

/// Reads `response` into `body`, adding each chunk to `total` first; stops
/// at `MAX_BYTES` for the picture or `MAX_TOTAL_BYTES` for the page. What's
/// in `body` stays counted: the caller gives it back if it fails.
async fn read_body(response: &mut reqwest::Response, body: &mut Vec<u8>, total: &AtomicUsize) -> Result<(), String> {
    while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(format!("over {MAX_BYTES} bytes"));
        }
        if total.fetch_add(chunk.len(), Ordering::Relaxed) + chunk.len() > MAX_TOTAL_BYTES {
            total.fetch_sub(chunk.len(), Ordering::Relaxed);
            return Err(format!("the page's pictures are over {MAX_TOTAL_BYTES} bytes"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(())
}

/// The pictures uploaded to the board that the app sent
/// (`PdfRequest::uploads`), by address, checked as fetched ones are: the
/// app redrew them on upload, but the service takes nothing on trust.
pub fn uploaded(uploads: &[PdfUpload]) -> Vec<(String, Bytes)> {
    let mut total = 0;
    let mut out: Vec<(String, Bytes)> = Vec::new();
    for upload in uploads.iter().take(MAX_UPLOADS) {
        if models::study::card_image_id(&upload.url).is_none() || out.iter().any(|(url, _)| *url == upload.url) {
            continue;
        }
        let Ok(data) = STANDARD.decode(&upload.data) else { continue };
        if let Err(err) = usable(&data) {
            tracing::debug!(url = %upload.url, %err, "uploaded picture left out");
            continue;
        }
        total += data.len();
        if total > MAX_UPLOADS_BYTES {
            break;
        }
        out.push((upload.url.clone(), Bytes::new(data)));
    }
    out
}

/// A PNG, JPEG, GIF or WebP Typst can lay out, not too many pixels.
fn usable(data: &[u8]) -> Result<(), String> {
    use imagesize::ImageType;
    match imagesize::image_type(data).map_err(|err| err.to_string())? {
        ImageType::Png | ImageType::Jpeg | ImageType::Gif | ImageType::Webp => {}
        other => return Err(format!("{other:?} isn't a kind of picture we put in PDFs")),
    }
    let size = imagesize::blob_size(data).map_err(|err| err.to_string())?;
    let pixels = size.width as u64 * size.height as u64;
    if pixels == 0 || pixels > MAX_PIXELS {
        return Err(format!("{}×{} pixels", size.width, size.height));
    }
    Ok(())
}

/// `https://`, and not an IP address of our own network written out.
/// Names are checked when they're resolved (`PublicOnly`).
fn public_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(_)) => true,
        Some(url::Host::Ipv4(ip)) => public_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => public_ip(IpAddr::V6(ip)),
        None => false,
    }
}

/// Resolves names as usual, keeping only public addresses.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|addr| public_ip(addr.ip())).collect();
            if public.is_empty() {
                return Err(format!("{} has no public address", name.as_str()).into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

/// Whether `ip` is on the public internet: not loopback, private, link
/// local, shared (CGNAT), multicast, documentation or reserved, nor an
/// IPv6 address wrapping one of those.
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let segments = ip.segments();
            // NAT64 (64:ff9b::/96) wraps an IPv4 address in the last 32 bits.
            if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = segments[6].to_be_bytes();
                let [c, d] = segments[7].to_be_bytes();
                return public_v4(Ipv4Addr::new(a, b, c, d));
            }
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip == Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0, 0)
                // Unique local fc00::/7, link local fe80::/10, old site
                // local fec0::/10, documentation 2001:db8::/32, the
                // deprecated IPv4-compatible ::/96.
                || segments[0] & 0xfe00 == 0xfc00
                || segments[0] & 0xffc0 == 0xfe80
                || segments[0] & 0xffc0 == 0xfec0
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
                || segments[..6] == [0, 0, 0, 0, 0, 0])
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        // Shared address space (CGNAT), 100.64.0.0/10.
        || (a == 100 && (64..128).contains(&b))
        // Benchmarking, 198.18.0.0/15.
        || (a == 198 && (b == 18 || b == 19))
        // IETF protocol assignments, 192.0.0.0/24.
        || (a == 192 && b == 0 && ip.octets()[2] == 0)
        // Reserved, 240.0.0.0/4.
        || a >= 240)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses() {
        for ip in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.17.0.2",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.1.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "::",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "::127.0.0.1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn uploaded_pictures_are_checked_too() {
        // A 2 × 2 PNG.
        let png =
            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEUlEQVR4nGP4z8AARAxg8j8AG/ID/fPnS7EAAAAASUVORK5CYII=";
        let id = "/api/card-images/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        let upload = |url: &str, data: &str| PdfUpload { url: url.into(), data: data.into() };
        let kept = uploaded(&[
            upload(id, png),
            // Again, not a picture, not base64, and not an uploaded one's address.
            upload(id, png),
            upload("/api/card-images/1b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f", &STANDARD.encode(b"<svg/>")),
            upload("/api/card-images/2b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f", "%%%"),
            upload("https://example.com/cat.png", png),
        ]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, id);
    }

    #[test]
    fn only_https_urls_to_public_hosts() {
        let url = |url: &str| reqwest::Url::parse(url).unwrap();
        assert!(public_url(&url("https://example.com/cat.png")));
        assert!(!public_url(&url("http://example.com/cat.png")));
        assert!(!public_url(&url("https://127.0.0.1/cat.png")));
        assert!(!public_url(&url("https://[::1]/cat.png")));
        assert!(!public_url(&url("https://10.0.0.5/cat.png")));
    }

    #[test]
    fn only_pictures_typst_reads() {
        // A 1×1 PNG.
        let png = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0,
            1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89,
        ];
        assert!(usable(&png).is_ok());
        assert!(usable(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_err());
        assert!(usable(b"not a picture").is_err());
    }
}
