//! Files sent in channels (`models::channel::ChannelFile`): getting an
//! upload ready to keep, and keeping its bytes.
//!
//! The bytes go to Cloudflare R2 (any S3-compatible store will do) when
//! `R2_BUCKET`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` and either
//! `R2_ACCOUNT_ID` or `R2_ENDPOINT` are set. Without them (a dev machine)
//! they go in Postgres instead (`channel_file_data`), so sending files
//! still works there; the app says so when it starts (`crate::state`).
//!
//! Serving goes through us either way (`routes::channel_files`), which
//! checks who's asking. From R2, that's a redirect to a link signed for a
//! few minutes, so the bytes come from R2, not through the app. Anything
//! that isn't a picture is served as a download (`Content-Disposition:
//! attachment`), never shown, so an uploaded HTML or SVG page can't run.
//!
//! Pictures are redrawn like every other upload (`images`), which drops
//! what a photo says about where it was taken. GIFs are kept as sent, to
//! keep moving: they carry no location.

use std::{env, time::Duration};

use image::ImageFormat;
use openidconnect::reqwest;
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use uuid::Uuid;

use crate::images::{self, Fit, ImageError};

/// How long a signed link to read a file lasts. The browser follows it at
/// once; it only has to outlast the redirect being cached
/// (`routes::channel_files`).
pub const LINK_TTL: Duration = Duration::from_secs(15 * 60);
/// How long a signed upload or delete lasts: just this request.
const REQUEST_TTL: Duration = Duration::from_secs(5 * 60);
/// Pictures sent are shrunk to fit this many pixels a side.
const IMAGE_SIDE: u32 = 4096;

/// Where files' bytes are kept.
pub enum FileStore {
    R2(Box<R2>),
    /// In `channel_file_data`, for servers without R2.
    Database,
}

pub struct R2 {
    bucket: Bucket,
    credentials: Credentials,
    http: reqwest::Client,
}

impl FileStore {
    /// R2 if it's set up, else the database. A half-done setup (some of the
    /// variables but not all) is an error, so it isn't quietly ignored.
    pub fn from_env() -> anyhow::Result<Self> {
        let var =
            |name: &str| env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        let (bucket, key, secret) = (var("R2_BUCKET"), var("R2_ACCESS_KEY_ID"), var("R2_SECRET_ACCESS_KEY"));
        let endpoint = var("R2_ENDPOINT")
            .or_else(|| var("R2_ACCOUNT_ID").map(|id| format!("https://{id}.r2.cloudflarestorage.com")));
        match (bucket, key, secret, endpoint) {
            (None, None, None, None) => Ok(Self::Database),
            (Some(bucket), Some(key), Some(secret), Some(endpoint)) => {
                let endpoint = endpoint.parse().map_err(|err| anyhow::anyhow!("R2_ENDPOINT isn't a URL: {err}"))?;
                // R2 has one region, "auto"; path style works for every
                // bucket name.
                let bucket = Bucket::new(endpoint, UrlStyle::Path, bucket, "auto")?;
                let http = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_secs(5))
                    .timeout(Duration::from_secs(60))
                    .build()?;
                Ok(Self::R2(Box::new(R2 { bucket, credentials: Credentials::new(key, secret), http })))
            }
            _ => anyhow::bail!(
                "R2 is only partly set up: set all of R2_BUCKET, R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY and \
                 R2_ACCOUNT_ID (or R2_ENDPOINT), or none"
            ),
        }
    }

    pub fn is_r2(&self) -> bool {
        matches!(self, Self::R2(_))
    }
}

impl R2 {
    /// Stores `data` under `key`.
    pub async fn put(&self, key: &str, content_type: &str, data: Vec<u8>) -> anyhow::Result<()> {
        let url = self.bucket.put_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        let response = self.http.put(url).header(reqwest::header::CONTENT_TYPE, content_type).body(data).send().await?;
        if !response.status().is_success() {
            anyhow::bail!("R2 answered {} to storing {key}", response.status());
        }
        Ok(())
    }

    /// Deletes `key`; deleting one that isn't there is fine too.
    pub async fn delete(&self, key: &str) -> anyhow::Result<()> {
        let url = self.bucket.delete_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        let response = self.http.delete(url).send().await?;
        if !response.status().is_success() && response.status() != reqwest::StatusCode::NOT_FOUND {
            anyhow::bail!("R2 answered {} to deleting {key}", response.status());
        }
        Ok(())
    }

    /// A link that reads `key` for `LINK_TTL`, served as `content_type`
    /// with `disposition` (see `disposition`), whatever R2 has on file.
    pub fn link(&self, key: &str, content_type: &str, disposition: &str) -> String {
        let mut action = self.bucket.get_object(Some(&self.credentials), key);
        action.query_mut().insert("response-content-type", content_type.to_owned());
        action.query_mut().insert("response-content-disposition", disposition.to_owned());
        action.query_mut().insert("response-cache-control", "private, max-age=86400".to_owned());
        action.sign(LINK_TTL).into()
    }
}

/// Where a file's bytes go in R2. Only ever made here, from its id, so
/// nothing a person sends ends up in a key.
pub fn object_key(id: Uuid) -> String {
    format!("channel-files/{id}")
}

/// An upload made ready to keep.
pub struct Prepared {
    pub name: String,
    pub content_type: String,
    pub data: Vec<u8>,
    pub is_image: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Turns what was sent into what's kept: a JPEG, PNG or WebP redrawn (and
/// its name's extension made to match); a GIF as it is; anything else as
/// it is, to be downloaded. The type comes from the bytes, never the name.
pub async fn prepare(name: &str, upload: Vec<u8>) -> Result<Prepared, ImageError> {
    let name = models::channel::ChannelFile::clean_name(name);
    let file = |name: String, data: Vec<u8>| Prepared {
        name,
        content_type: "application/octet-stream".to_owned(),
        data,
        is_image: false,
        width: None,
        height: None,
    };
    match image::guess_format(&upload) {
        Ok(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP) => {
            match images::process(upload.clone(), Fit::Within(IMAGE_SIDE)).await {
                Ok(encoded) => {
                    let extension = if encoded.content_type == "image/png" { "png" } else { "jpg" };
                    Ok(Prepared {
                        name: with_extension(&name, extension),
                        content_type: encoded.content_type.to_owned(),
                        data: encoded.data,
                        is_image: true,
                        width: Some(encoded.width as i32),
                        height: Some(encoded.height as i32),
                    })
                }
                // Looks like a picture but doesn't decode: a file, then.
                Err(ImageError::NotAnImage) => Ok(file(name, upload)),
                Err(err) => Err(err),
            }
        }
        Ok(ImageFormat::Gif) => {
            let size =
                image::ImageReader::with_format(std::io::Cursor::new(&upload), ImageFormat::Gif).into_dimensions();
            match size {
                Ok((width, height)) => Ok(Prepared {
                    name,
                    content_type: "image/gif".to_owned(),
                    data: upload,
                    is_image: true,
                    width: Some(width as i32),
                    height: Some(height as i32),
                }),
                Err(_) => Ok(file(name, upload)),
            }
        }
        _ => Ok(file(name, upload)),
    }
}

/// `name` ending in `.extension`: its own swapped if it's a picture's
/// (`photo.webp` redrawn as a JPEG is `photo.jpg`), else added.
fn with_extension(name: &str, extension: &str) -> String {
    const PICTURES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "jfif"];
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && PICTURES.contains(&ext.to_ascii_lowercase().as_str()) => stem,
        _ => name,
    };
    if extension == "jpg" && name.to_ascii_lowercase().ends_with(".jpeg") {
        return name.to_owned();
    }
    format!("{stem}.{extension}")
}

/// The `Content-Disposition` a file is served with: shown in place if it's
/// a picture, else downloaded, under its name either way.
pub fn disposition(name: &str, is_image: bool) -> String {
    let kind = if is_image { "inline" } else { "attachment" };
    // A plain ASCII fallback, and the real name for browsers that read it.
    let ascii: String = name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).collect();
    let ascii = ascii.replace(['"', '\\'], "_");
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// What a file is served as: a picture's own type, anything else as bytes
/// to save.
pub fn served_type(content_type: &str, is_image: bool) -> &str {
    match content_type {
        "image/jpeg" | "image/png" | "image/gif" if is_image => content_type,
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redrawn_pictures_get_a_matching_extension() {
        assert_eq!(with_extension("photo.webp", "jpg"), "photo.jpg");
        assert_eq!(with_extension("photo.JPEG", "jpg"), "photo.JPEG");
        assert_eq!(with_extension("shot.png", "png"), "shot.png");
        assert_eq!(with_extension("logo.png", "jpg"), "logo.jpg");
        assert_eq!(with_extension("notes.v2", "png"), "notes.v2.png");
        assert_eq!(with_extension("file", "jpg"), "file.jpg");
    }

    #[test]
    fn only_pictures_are_shown_in_place() {
        assert!(disposition("a.png", true).starts_with("inline;"));
        assert!(disposition("page.html", false).starts_with("attachment;"));
        assert_eq!(served_type("text/html", false), "application/octet-stream");
        assert_eq!(served_type("image/svg+xml", true), "application/octet-stream");
        assert_eq!(served_type("image/png", true), "image/png");
    }

    #[test]
    fn links_read_one_object_as_we_say() {
        let r2 = R2 {
            bucket: Bucket::new(
                "https://acct.r2.cloudflarestorage.com".parse().unwrap(),
                UrlStyle::Path,
                "files",
                "auto",
            )
            .unwrap(),
            credentials: Credentials::new("key", "secret"),
            http: reqwest::Client::new(),
        };
        let id = Uuid::nil();
        let link: url::Url = r2.link(&object_key(id), "image/png", &disposition("a.png", true)).parse().unwrap();
        assert_eq!(link.host_str(), Some("acct.r2.cloudflarestorage.com"));
        assert_eq!(link.path(), format!("/files/channel-files/{id}"));
        let query: Vec<(String, String)> = link.query_pairs().into_owned().collect();
        let get = |name: &str| query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        assert_eq!(get("response-content-type"), Some("image/png"));
        assert!(get("response-content-disposition").is_some_and(|value| value.starts_with("inline;")));
        assert_eq!(get("X-Amz-Expires"), Some(LINK_TTL.as_secs().to_string().as_str()));
        assert!(get("X-Amz-Signature").is_some());
    }

    #[test]
    fn names_are_quoted_safely() {
        let header = disposition("rapport \"final\" é.pdf", false);
        assert_eq!(
            header,
            "attachment; filename=\"rapport _final_ _.pdf\"; filename*=UTF-8''rapport%20%22final%22%20%C3%A9.pdf"
        );
    }
}
