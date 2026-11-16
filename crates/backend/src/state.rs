use std::sync::Arc;

use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    auth::{admin_domain::AdminDomain, apple::Apple, google::Google, signup_alerts::SignupAlerts},
    bus::Bus,
    citations::CitationClient,
    embed::Embedder,
    files::FileStore,
    latex::LatexClient,
    link_icons::IconClient,
    mail::Mailer,
    pdf::PdfClient,
    presenting::PresentHub,
    voice::Livekit,
};
use models::item::LinkTarget;

/// What the server needs from the UI's router, which this crate can't see
/// (the UI depends on the API, which depends on this crate). The app fills
/// it in when it starts (src/main.rs).
#[derive(Clone, Copy)]
pub struct Site {
    /// `path`'s canonical address if it's a place inside `board` (a
    /// channel, a space, a page; `ui::board_place`), else `None`.
    pub board_place: fn(Uuid, &str) -> Option<String>,
    /// The path of a wiki's page on its board (`board`, `page`), and on the
    /// public wiki (`space`, `page`): where a PDF's `[[links]]` go.
    pub wiki_page: fn(Uuid, Uuid) -> String,
    pub public_wiki_page: fn(Uuid, Uuid) -> String,
    /// The path of a link's target (`models::item`), on its board or (with
    /// `true`) for readers outside it: where a PDF's links to other things
    /// go.
    pub item: fn(&LinkTarget, bool) -> String,
}

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// What only the UI's router knows; see `Site`.
    pub site: Site,
    /// Change notices from every server, for the gateway (`bus`).
    pub bus: Bus,
    /// Where browsers reach us (PUBLIC_URL), without a trailing `/`; see
    /// `url` for links to a page.
    pub public_url: String,
    /// `None` when Google sign-in isn't configured.
    pub google: Option<Arc<Google>>,
    /// `None` when Sign in with Apple isn't configured.
    pub apple: Option<Arc<Apple>>,
    /// `None` unless ADMIN_EMAIL_DOMAIN is set; see `auth::admin_domain`.
    pub admin_domain: Option<AdminDomain>,
    /// `None` when SMTP isn't configured; emails are logged instead.
    pub mailer: Option<Arc<Mailer>>,
    /// Who's emailed about each new account; `None` unless SIGNUP_ALERT_TO
    /// is set (`auth::signup_alerts`).
    pub signup_alerts: Option<SignupAlerts>,
    /// Encrypts the short-lived cookie that carries sign-in state across the
    /// round trip to Google. From `COOKIE_KEY`, so every instance shares it;
    /// see `cookie_key` in lib.rs.
    pub cookie_key: Key,
    /// Mark cookies `Secure`; set when PUBLIC_URL is https.
    pub secure_cookies: bool,
    /// Looks up the icons of sites linked from profiles.
    pub link_icons: IconClient,
    /// The PDF service, for exporting pages (PDF_URL; see `pdf`).
    pub pdf: PdfClient,
    /// The LaTeX service, for compiling LaTeX documents (LATEX_URL; see
    /// `latex`).
    pub latex: LatexClient,
    /// Looks up references by DOI or arXiv id, and searches for them, for
    /// LaTeX spaces' libraries (see `citations`).
    pub citations: CitationClient,
    /// The embedding model; `None` when its files aren't there, and then
    /// search is keywords only and nothing new gets a vector.
    pub embedder: Option<Arc<Embedder>>,
    /// The media server voice calls go through: who may join a voice
    /// channel's room, and taking people out of one (`voice`).
    pub voice: Arc<Livekit>,
    /// Presentations being presented live, and who's following along.
    pub presenting: Arc<PresentHub>,
    /// Who has which board open through this server's gateway (`presence`).
    pub presence: Arc<crate::presence::Presence>,
    /// Where uploaded files keep their bytes: R2, or Postgres without it
    /// (`files`).
    pub files: Arc<FileStore>,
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
