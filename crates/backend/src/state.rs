use std::sync::Arc;

use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use sqlx::PgPool;
use uuid::Uuid;

use models::voice::IceServer;
use crate::{
    auth::{admin_domain::AdminDomain, google::Google},
    embed::Embedder,
    hourly_limit::HourlyLimit,
    link_icons::IconClient,
    mail::Mailer,
    presenting::PresentHub,
    voice::VoiceHub,
};

/// What the server needs from the UI's router, which this crate can't see
/// (the UI depends on the API, which depends on this crate). The app fills
/// it in when it starts (src/main.rs).
#[derive(Clone, Copy)]
pub struct Site {
    /// `path`'s canonical address if it's a place inside `board` (a
    /// channel, a space, a page; `ui::board_place`), else `None`.
    pub board_place: fn(Uuid, &str) -> Option<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// What only the UI's router knows; see `Site`.
    pub site: Site,
    /// Where browsers reach us (PUBLIC_URL), without a trailing `/`; see
    /// `url` for links to a page.
    pub public_url: String,
    /// `None` when Google sign-in isn't configured.
    pub google: Option<Arc<Google>>,
    /// `None` unless ADMIN_EMAIL_DOMAIN is set; see `auth::admin_domain`.
    pub admin_domain: Option<AdminDomain>,
    /// `None` when SMTP isn't configured; emails are logged instead.
    pub mailer: Option<Arc<Mailer>>,
    /// Encrypts the short-lived cookie that carries sign-in state across the
    /// round trip to Google. Generated per process: a restart only interrupts
    /// sign-ins in flight. Multiple instances would need a shared key.
    pub cookie_key: Key,
    /// Mark cookies `Secure`; set when PUBLIC_URL is https.
    pub secure_cookies: bool,
    /// Looks up the icons of sites linked from profiles.
    pub link_icons: IconClient,
    /// The embedding model; `None` when its files aren't there, and then
    /// search is keywords only and nothing new gets a vector.
    pub embedder: Option<Arc<Embedder>>,
    /// Contact form messages in the last hour, per signed-in sender, with
    /// everyone signed out under `None` (see `api::contact`).
    pub contact_limit: Arc<HourlyLimit<Option<Uuid>>>,
    /// OAuth clients registered in the last hour, all together (see
    /// `server::oauth::register`).
    pub oauth_register_limit: Arc<HourlyLimit<()>>,
    /// Voice calls in progress, for passing WebRTC setup between browsers.
    pub voice: Arc<VoiceHub>,
    /// Presentations being presented live, and who's following along.
    pub presenting: Arc<PresentHub>,
    /// The STUN and TURN servers voice calls use (VOICE_STUN_URLS and
    /// VOICE_TURN_*; see `server::voice::ice_servers_from_env`).
    pub ice_servers: Arc<Vec<IceServer>>,
}

impl AppState {
    /// The absolute address of `path` (which starts with `/`) on this site,
    /// for links that leave the browser: emails, OAuth metadata, sitemaps.
    pub fn url(&self, path: &str) -> String {
        debug_assert!(path.is_empty() || path.starts_with('/'), "path {path:?} must start with /");
        format!("{}{path}", self.public_url)
    }
}

// Lets PrivateCookieJar find the key in the state.
impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Self {
        state.cookie_key.clone()
    }
}
