//! Where uploaded files' bytes are kept: avatars, post and board pictures,
//! pictures on cards and pages, files sent in channels, and LaTeX
//! documents' files and PDFs. Their tables keep an `object_key`; the bytes
//! are an object under that key (`FileStore`).
//!
//! The objects go to Cloudflare R2 (any S3-compatible store will do) when
//! `R2_BUCKET`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` and either
//! `R2_ACCOUNT_ID` or `R2_ENDPOINT` are set. Without them (a dev machine,
//! CI) they go in Postgres instead (`stored_objects`), so uploads still
//! work there; the app says so when it starts. Bytes kept in Postgres
//! before R2 was set up move there in the background
//! (`jobs::stored_files`), and are served from Postgres until they have.
//!
//! Keys (`keys`) are made from ids, never from anything a person typed, and
//! never written twice: a new avatar or PDF is a new key, and the old
//! object is deleted. Everything of a board is under `boards/<id>/`, and a
//! person's own under `users/<id>/`, so a CDN in front of the bucket can
//! cache any object for good and let a reader in by prefix.
//!
//! Serving goes through us either way: the routes check who's asking, then
//! `FileStore::serve` redirects to a signed link to the object, so the
//! bytes come from R2, not through the app. The link is signed at a time
//! rounded down (`Access`), so it's the same link for a while and the
//! browser's cache keeps what it read. What JavaScript fetches (pdf.js)
//! would need CORS on the bucket; that goes through the app instead
//! (`FileStore::get`).
//!
//! Anything that isn't a picture is served as a download
//! (`Content-Disposition: attachment`), never shown, so an uploaded HTML or
//! SVG page can't run.
//!
//! Pictures are redrawn like every other upload (`images`), which drops
//! what a photo says about where it was taken. GIFs are kept as sent, to
//! keep moving: they carry no location.

use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use dioxus::prelude::HttpError;
use image::ImageFormat;
use openidconnect::reqwest;
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sqlx::PgPool;

use crate::{
    actions::ActionError,
    db,
    error::ApiError,
    images::{self, Fit, ImageError},
};

/// How long a signed upload, read or delete the app makes itself lasts:
/// just this request.
const REQUEST_TTL: Duration = Duration::from_secs(5 * 60);
/// Pictures sent in channels are shrunk to fit this many pixels a side.
const IMAGE_SIDE: u32 = 4096;
/// Objects are never written twice, so whatever reads one may keep it.
const FOREVER: &str = "max-age=31536000, immutable";

/// Where uploaded files' bytes are kept: R2, or Postgres without it.
pub struct FileStore {
    db: PgPool,
    r2: Option<R2>,
    /// With R2: whether some objects may still be in Postgres, waiting to
    /// move there. Serving looks there first while they may be.
    waiting: AtomicBool,
}

pub struct R2 {
    bucket: Bucket,
    credentials: Credentials,
    http: reqwest::Client,
}

/// An object couldn't be stored, read or deleted. Logged where it's
/// turned into an answer, as an internal error.
#[derive(Debug)]
pub struct StoreError(anyhow::Error);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(err: sqlx::Error) -> Self {
        Self(err.into())
    }
}

impl From<anyhow::Error> for StoreError {
    fn from(err: anyhow::Error) -> Self {
        Self(err)
    }
}

impl From<StoreError> for HttpError {
    fn from(err: StoreError) -> Self {
        tracing::error!("file store: {err}");
        HttpError::new(StatusCode::BAD_GATEWAY, "couldn't store the file; try again")
    }
}

impl From<StoreError> for ApiError {
    fn from(err: StoreError) -> Self {
        tracing::error!("file store: {err}");
        ApiError::new(StatusCode::BAD_GATEWAY, "couldn't get the file; try again")
    }
}

impl From<StoreError> for ActionError {
    fn from(err: StoreError) -> Self {
        ActionError::Internal(sqlx::Error::Io(std::io::Error::other(err.to_string())))
    }
}

/// Who may have an object, which decides how long a link to it lasts and
/// who may cache it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Anyone (avatars, post and board pictures): a link lasts a week,
    /// signed at the start of the day, and shared caches may keep it.
    Public,
    /// Whoever the route lets in, checked on every request: a link lasts
    /// two hours, signed at the start of the hour, so someone who loses
    /// access keeps a link they already had for two hours at most.
    Private,
}

impl Access {
    /// How long a link lasts, and how often a new one is signed.
    fn link_life(self) -> (i64, i64) {
        match self {
            // R2 takes links good for up to 7 days.
            Access::Public => (7 * 24 * 3600, 24 * 3600),
            Access::Private => (2 * 3600, 3600),
        }
    }

    fn cache(self) -> &'static str {
        match self {
            Access::Public => "public",
            Access::Private => "private",
        }
    }
}

/// How an object is answered.
pub struct Serve<'a> {
    /// The type it's served as (see `served_type`).
    pub content_type: &'a str,
    /// `Content-Disposition`, if any (see `disposition`).
    pub disposition: Option<&'a str>,
    pub access: Access,
    /// The address always answers this same object, so the answer can be
    /// kept as long as the link lasts. Otherwise (a LaTeX document's PDF,
    /// whatever the last compile made) it's checked again each time.
    pub same_object: bool,
}

impl FileStore {
    /// R2 if it's set up, else the database. A half-done setup (some of the
    /// variables but not all) is an error, so it isn't quietly ignored.
    pub fn from_env(db: PgPool) -> anyhow::Result<Self> {
        let var =
            |name: &str| env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        let (bucket, key, secret) = (var("R2_BUCKET"), var("R2_ACCESS_KEY_ID"), var("R2_SECRET_ACCESS_KEY"));
        let endpoint = var("R2_ENDPOINT")
            .or_else(|| var("R2_ACCOUNT_ID").map(|id| format!("https://{id}.r2.cloudflarestorage.com")));
        let r2 = match (bucket, key, secret, endpoint) {
            (None, None, None, None) => None,
            (Some(bucket), Some(key), Some(secret), Some(endpoint)) => {
                let endpoint = endpoint.parse().map_err(|err| anyhow::anyhow!("R2_ENDPOINT isn't a URL: {err}"))?;
                Some(R2::new(endpoint, &bucket, Credentials::new(key, secret))?)
            }
            _ => anyhow::bail!(
                "R2 is only partly set up: set all of R2_BUCKET, R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY and \
                 R2_ACCOUNT_ID (or R2_ENDPOINT), or none"
            ),
        };
        // Until `check_waiting` says otherwise.
        let waiting = AtomicBool::new(r2.is_some());
        Ok(Self { db, r2, waiting })
    }

    /// Everything in Postgres: for tests.
    pub fn database(db: PgPool) -> Self {
        Self { db, r2: None, waiting: AtomicBool::new(false) }
    }

    pub fn is_r2(&self) -> bool {
        self.r2.is_some()
    }

    pub fn r2(&self) -> Option<&R2> {
        self.r2.as_ref()
    }

    /// With R2, keeps checking whether objects still wait in Postgres to
    /// move there, every minute until none do; serving stops looking there
    /// then. A no-op without R2.
    pub fn watch_waiting(self: &Arc<Self>) {
        if self.r2.is_none() {
            return;
        }
        let store = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                match db::stored_objects::any(&store.db).await {
                    Ok(true) => {}
                    Ok(false) => {
                        store.waiting.store(false, Ordering::Relaxed);
                        return;
                    }
                    Err(err) => tracing::warn!("checking for files still to move to R2: {err}"),
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }

    /// Whether an object may be in Postgres: always without R2, and with it
    /// until none are left waiting to move.
    fn may_be_here(&self) -> bool {
        self.r2.is_none() || self.waiting.load(Ordering::Relaxed)
    }

    /// Keeps `data` as the object `key` (from `keys`).
    pub async fn put(&self, key: &str, content_type: &str, data: Vec<u8>) -> Result<(), StoreError> {
        match &self.r2 {
            Some(r2) => Ok(r2.put(key, content_type, data).await?),
            None => Ok(db::stored_objects::put(&self.db, key, content_type, &data).await?),
        }
    }

    /// The bytes of `key`, for the app's own use (a compile, an assistant
    /// reading a file, pdf.js); `None` if there's no such object.
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        if self.may_be_here()
            && let Some(data) = db::stored_objects::get(&self.db, key).await?
        {
            return Ok(Some(data));
        }
        match &self.r2 {
            Some(r2) => Ok(r2.get(key).await?),
            None => Ok(None),
        }
    }

    /// Deletes `key` now: an object whose row couldn't be written. Once a
    /// row has a key, deleting the row queues the object to go
    /// (`clear_gone`).
    pub async fn discard(&self, key: &str) {
        let done = match &self.r2 {
            Some(r2) => r2.delete(key).await,
            None => db::stored_objects::delete(&self.db, key).await.map_err(Into::into),
        };
        if let Err(err) = done {
            tracing::warn!("deleting {key}, which nothing uses: {err:#}");
        }
    }

    /// Deletes the objects whose rows went at least `grace` ago and that
    /// nothing can bring back (`db::stored_objects::gone_due`), from
    /// Postgres and from R2; those still in use just leave the queue. One
    /// that won't delete stays for next time. Returns how many it deleted.
    pub async fn clear_gone(&self, grace: Duration) -> Result<u64, StoreError> {
        const BATCH: i64 = 200;
        let mut deleted = 0;
        for gone in db::stored_objects::gone_due(&self.db, BATCH, grace.as_secs_f64()).await? {
            if !gone.in_use {
                db::stored_objects::delete(&self.db, &gone.key).await?;
                if let Some(r2) = &self.r2
                    && let Err(err) = r2.delete(&gone.key).await
                {
                    tracing::warn!("deleting {} from R2: {err:#}", gone.key);
                    continue;
                }
                deleted += 1;
            }
            db::stored_objects::gone_done(&self.db, &gone.key).await?;
        }
        Ok(deleted)
    }

    /// The answer to a request for `key`, once the route has checked the
    /// asker may have it: a redirect to a signed link to it in R2, or its
    /// bytes from Postgres.
    pub async fn serve(&self, key: &str, how: &Serve<'_>) -> Result<Response, ApiError> {
        if self.may_be_here()
            && let Some(data) = db::stored_objects::get(&self.db, key).await?
        {
            return bytes(data, how);
        }
        let Some(r2) = &self.r2 else {
            // Kept in R2 by a server that's since lost its R2 settings.
            tracing::error!(key, "a file is missing from Postgres, and R2 isn't set up");
            return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "files aren't available right now"));
        };
        let now = jiff::Timestamp::now().as_second();
        let (link, expires_at) = r2.link(key, how, now);
        // A minute short of the link's end, so it's never followed once
        // it's stopped working.
        let cache = if how.same_object {
            format!("{}, max-age={}", how.access.cache(), (expires_at - now - 60).max(0))
        } else {
            format!("{}, no-cache", how.access.cache())
        };
        let headers = [(header::LOCATION, header_value(&link)?), (header::CACHE_CONTROL, header_value(&cache)?)];
        Ok((StatusCode::FOUND, headers).into_response())
    }
}

fn header_value(value: &str) -> Result<HeaderValue, ApiError> {
    HeaderValue::from_str(value).map_err(|_| ApiError::internal())
}

/// An object's bytes, from Postgres.
fn bytes(data: Vec<u8>, how: &Serve<'_>) -> Result<Response, ApiError> {
    let cache = if how.same_object {
        format!("{}, {FOREVER}", how.access.cache())
    } else {
        format!("{}, no-cache", how.access.cache())
    };
    let mut response = (
        [
            (header::CONTENT_TYPE, header_value(how.content_type)?),
            (header::CACHE_CONTROL, header_value(&cache)?),
            (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
            // Opened on its own, it can't run anything as the site.
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'"),
            ),
        ],
        data,
    )
        .into_response();
    if let Some(disposition) = how.disposition {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, header_value(disposition)?);
    }
    Ok(response)
}

impl R2 {
    fn new(endpoint: url::Url, bucket: &str, credentials: Credentials) -> anyhow::Result<Self> {
        // R2 has one region, "auto"; path style works for every bucket name.
        let bucket = Bucket::new(endpoint, UrlStyle::Path, bucket.to_owned(), "auto")?;
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self { bucket, credentials, http })
    }

    /// Stores `data` under `key`.
    pub async fn put(&self, key: &str, content_type: &str, data: Vec<u8>) -> anyhow::Result<()> {
        let url = self.bucket.put_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        let response = self.http.put(url).header(reqwest::header::CONTENT_TYPE, content_type).body(data).send().await?;
        if !response.status().is_success() {
            anyhow::bail!("R2 answered {} to storing {key}", response.status());
        }
        Ok(())
    }

    /// The bytes of `key`; `None` if there's no such object.
    pub async fn get(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let url = self.bucket.get_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        let response = self.http.get(url).send().await?;
        match response.status() {
            status if status.is_success() => Ok(Some(response.bytes().await?.to_vec())),
            reqwest::StatusCode::NOT_FOUND => Ok(None),
            status => anyhow::bail!("R2 answered {status} to reading {key}"),
        }
    }

    /// Whether R2 answers, and these credentials may read the bucket:
    /// reads an object that isn't there (`/isalive`).
    pub async fn reachable(&self) -> anyhow::Result<()> {
        self.get("isalive/probe").await.map(|_| ())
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

    /// A link that reads `key` as `how` says, whatever R2 has on file, and
    /// when it stops working. `now` (seconds) is rounded down to when links
    /// are signed (`Access::link_life`), so every request in that time gets
    /// the same link.
    pub fn link(&self, key: &str, how: &Serve<'_>, now: i64) -> (String, i64) {
        let (life, every) = how.access.link_life();
        let signed_at = now - now.rem_euclid(every);
        let mut action = self.bucket.get_object(Some(&self.credentials), key);
        action.query_mut().insert("response-content-type", how.content_type.to_owned());
        if let Some(disposition) = how.disposition {
            action.query_mut().insert("response-content-disposition", disposition.to_owned());
        }
        action.query_mut().insert("response-cache-control", format!("{}, {FOREVER}", how.access.cache()));
        let time = jiff::Timestamp::from_second(signed_at).expect("a time from the clock");
        let link = action.sign_with_time(Duration::from_secs(life as u64), &time);
        (link.into(), signed_at + life)
    }
}

/// Where each kind of upload goes in the store. Only ever made here, from
/// ids, so nothing a person sends ends up in a key. The layout is in
/// `migrations/20261128000001_object_storage.sql`.
pub mod keys {
    use models::board::BoardImageKind;
    use uuid::Uuid;

    pub fn avatar(user: Uuid) -> String {
        format!("users/{user}/avatar/{}", Uuid::new_v4())
    }

    pub fn post_image(user: Uuid, id: Uuid) -> String {
        format!("users/{user}/posts/{id}")
    }

    pub fn board_image(board: Uuid, kind: BoardImageKind) -> String {
        format!("boards/{board}/{}/{}", kind.slug(), Uuid::new_v4())
    }

    /// A picture on a card, page, work item or slide (`card_images`).
    pub fn picture(board: Uuid, id: Uuid) -> String {
        format!("boards/{board}/pictures/{id}")
    }

    pub fn channel_file(board: Uuid, channel: Uuid, id: Uuid) -> String {
        format!("boards/{board}/channels/{channel}/{id}")
    }

    /// A file sent in a direct chat, which is on no board.
    pub fn chat_file(channel: Uuid, id: Uuid) -> String {
        format!("chats/{channel}/{id}")
    }

    /// A LaTeX document's file that isn't text: a new key each time it's
    /// written.
    pub fn latex_file(board: Uuid, doc: Uuid) -> String {
        format!("boards/{board}/latex/{doc}/files/{}", Uuid::new_v4())
    }

    /// A LaTeX document's compiled PDF: a new key each compile.
    pub fn latex_pdf(board: Uuid, doc: Uuid) -> String {
        format!("boards/{board}/latex/{doc}/builds/{}", Uuid::new_v4())
    }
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

/// A picture we redrew (`images`): only ever one of these two.
pub fn picture_type(content_type: &str) -> &'static str {
    if content_type == "image/png" { "image/png" } else { "image/jpeg" }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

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

    fn r2() -> R2 {
        R2::new("https://acct.r2.cloudflarestorage.com".parse().unwrap(), "files", Credentials::new("key", "secret"))
            .unwrap()
    }

    fn query(link: &str) -> Vec<(String, String)> {
        let link: url::Url = link.parse().unwrap();
        link.query_pairs().into_owned().collect()
    }

    fn get<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
        query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    #[test]
    fn links_read_one_object_as_we_say() {
        let board = Uuid::nil();
        let key = keys::channel_file(board, board, board);
        let disposition = disposition("a.png", true);
        let how = Serve {
            content_type: "image/png",
            disposition: Some(&disposition),
            access: Access::Private,
            same_object: true,
        };
        let (link, _) = r2().link(&key, &how, 1_700_000_000);
        let parsed: url::Url = link.parse().unwrap();
        assert_eq!(parsed.host_str(), Some("acct.r2.cloudflarestorage.com"));
        assert_eq!(parsed.path(), format!("/files/boards/{board}/channels/{board}/{board}"));
        let query = query(&link);
        assert_eq!(get(&query, "response-content-type"), Some("image/png"));
        assert!(get(&query, "response-content-disposition").is_some_and(|value| value.starts_with("inline;")));
        assert_eq!(get(&query, "response-cache-control"), Some("private, max-age=31536000, immutable"));
        assert_eq!(get(&query, "X-Amz-Expires"), Some("7200"));
        assert!(get(&query, "X-Amz-Signature").is_some());
    }

    #[test]
    fn links_stay_the_same_for_a_while() {
        let r2 = r2();
        let private =
            Serve { content_type: "image/png", disposition: None, access: Access::Private, same_object: true };
        let hour = 1_700_000_000 - 1_700_000_000 % 3600;
        let (first, expires) = r2.link("k", &private, hour + 10);
        let (later, _) = r2.link("k", &private, hour + 3599);
        let (next, _) = r2.link("k", &private, hour + 3600);
        assert_eq!(first, later, "the same link all hour");
        assert_ne!(first, next, "a new one the next");
        assert_eq!(expires, hour + 2 * 3600);
        assert_eq!(get(&query(&first), "response-content-disposition"), None);

        let public = Serve { access: Access::Public, ..private };
        let day = 1_700_000_000 - 1_700_000_000 % 86400;
        let (link, expires) = r2.link("k", &public, day + 86399);
        assert_eq!(expires, day + 7 * 86400);
        assert_eq!(get(&query(&link), "X-Amz-Expires"), Some("604800"));
        assert!(get(&query(&link), "response-cache-control").is_some_and(|value| value.starts_with("public,")));
    }

    #[test]
    fn keys_keep_each_board_under_its_own_prefix() {
        let (board, doc, user) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let prefix = format!("boards/{board}/");
        for key in [
            keys::board_image(board, models::board::BoardImageKind::Icon),
            keys::picture(board, Uuid::new_v4()),
            keys::channel_file(board, Uuid::new_v4(), Uuid::new_v4()),
            keys::latex_file(board, doc),
            keys::latex_pdf(board, doc),
        ] {
            assert!(key.starts_with(&prefix), "{key}");
        }
        assert!(keys::avatar(user).starts_with(&format!("users/{user}/")));
        assert_ne!(keys::latex_pdf(board, doc), keys::latex_pdf(board, doc), "a new key each time");
    }

    /// Against a real bucket, with the `R2_*` variables set:
    /// `cargo test -p ant-backend r2_round_trip -- --ignored`.
    #[tokio::test]
    #[ignore = "needs R2 credentials"]
    async fn r2_round_trip() {
        let db = PgPool::connect_lazy("postgres://localhost/unused").unwrap();
        let store = FileStore::from_env(db).unwrap();
        let r2 = store.r2().expect("the R2_* variables are set");
        let key = format!("_test/{}", Uuid::new_v4());
        r2.put(&key, "image/png", b"hello".to_vec()).await.unwrap();
        assert_eq!(r2.get(&key).await.unwrap().as_deref(), Some(&b"hello"[..]));

        // The signed link reads it, answered as we said.
        let disposition = disposition("a.png", true);
        let how = Serve {
            content_type: "image/png",
            disposition: Some(&disposition),
            access: Access::Private,
            same_object: true,
        };
        let (link, _) = r2.link(&key, &how, jiff::Timestamp::now().as_second());
        let response = r2.http.get(&link).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let header = |name: &str| response.headers()[name].to_str().unwrap().to_owned();
        assert_eq!(header("content-type"), "image/png");
        assert_eq!(header("content-disposition"), disposition);
        assert_eq!(header("cache-control"), "private, max-age=31536000, immutable");
        assert_eq!(response.bytes().await.unwrap().as_ref(), b"hello");

        r2.delete(&key).await.unwrap();
        assert_eq!(r2.get(&key).await.unwrap(), None);
        r2.delete(&key).await.unwrap();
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
