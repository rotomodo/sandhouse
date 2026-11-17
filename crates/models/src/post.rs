use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::{Invalid, filled, trim_in_place};
use crate::web::WebUrl;
use uuid::Uuid;

use super::{board::BoardSummary, slug::slug_enum, user::PublicUser};

slug_enum! {
    #![own_from_slug]
    /// What a post is about. The slug is the lowercase name the database and
    /// the wire use, which also goes in URLs (`/?kind=travel`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "post_kind", rename_all = "lowercase")
    )]
    pub enum PostKind {
        Passion = "passion" { label: "Passion project" },
        School = "school" { label: "School project" },
        Education = "education" { label: "Educational" },
        Research = "research" { label: "Research" },
        Art = "art" { label: "Art" },
        Music = "music" { label: "Music" },
        Game = "game" { label: "Game" },
        App = "app" { label: "App" },
        Travel = "travel" { label: "Travel" },
        Startup = "startup" { label: "Startup" },
        Fandom = "fandom" { label: "Fandom" },
        /// Paid work. Not offered for now (see `OFFERED`), while the site sticks
        /// to non-monetary projects; kept so existing posts still load.
        Contract = "contract" { label: "Contract position" },
        Other = "other" { label: "Other" },
    }
}

impl PostKind {
    /// The kinds people can post and filter by, in display order: the one
    /// list Discover's filter, the post form and the welcome page all offer.
    /// A kind left out still exists in the database (sqlx needs a variant for
    /// every value a row can hold), so turning one off is just dropping it
    /// from here. For now the site sticks to a smaller set: projects people
    /// build.
    pub const OFFERED: [PostKind; 8] = [
        PostKind::Passion,
        PostKind::Education,
        PostKind::Research,
        PostKind::Startup,
        PostKind::Game,
        PostKind::Fandom,
        PostKind::App,
        PostKind::Other,
    ];

    /// Only offered kinds, so a URL or form can't pick one that's off.
    /// (`Slugged::from_slug` reads any kind.)
    pub fn from_slug(slug: &str) -> Option<PostKind> {
        PostKind::OFFERED.into_iter().find(|kind| kind.slug() == slug)
    }

    pub fn is_offered(self) -> bool {
        PostKind::OFFERED.contains(&self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "post_status", rename_all = "lowercase"))]
pub enum PostStatus {
    /// Looking for collaborators; listed and taking responses.
    Open,
    /// No longer looking. Still readable, but unlisted.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: Uuid,
    pub author: PublicUser,
    pub kind: PostKind,
    pub status: PostStatus,
    pub title: String,
    pub body: String,
    /// Always an empty list on the wire (`NoTags`), for the apps that
    /// still read one.
    #[serde(rename = "looking_for", default)]
    pub legacy_tags: NoTags,
    pub image_url: Option<String>,
    pub like_count: i64,
    pub comment_count: i64,
    /// Whether the user asking has liked it; false when signed out.
    pub liked: bool,
    /// Whether the user asking wrote it; false when signed out.
    pub mine: bool,
    /// The board it's about, if any: people ask to join it from the post.
    pub board: Option<BoardSummary>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Posts had "Looking for" tags until the apps after 0.5.0, which older
/// apps can't read a post without, so the server still sends them an empty
/// list; what any app sends is ignored. Remove it once `MIN_APP_VERSION`
/// is past 0.5.0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoTags;

impl Serialize for NoTags {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        serializer.serialize_seq(Some(0))?.end()
    }
}

impl<'de> Deserialize<'de> for NoTags {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(NoTags)
    }
}

/// What an author writes when creating or editing a post.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostInput {
    pub kind: PostKind,
    pub title: String,
    pub body: String,
    pub image_url: Option<String>,
}

impl PostInput {
    pub const MAX_TITLE: usize = 120;
    pub const MAX_BODY: usize = 10_000;
    /// Trims everything. `clean` does it before `validate`.
    fn normalize(&mut self) {
        trim_in_place(&mut self.title);
        trim_in_place(&mut self.body);
        self.image_url = self.image_url.as_deref().map(str::trim).filter(|url| !url.is_empty()).map(str::to_owned);
    }

    /// The same limits the database enforces, plus only offered kinds,
    /// checked here so the browser can show them before a round trip.
    pub fn validate(&self) -> Result<(), Invalid> {
        if !self.kind.is_offered() {
            return Err(Invalid(format!("{} posts are turned off for now", self.kind.label().to_lowercase())));
        }
        filled(&self.title, Self::MAX_TITLE, "title")?;
        filled(&self.body, Self::MAX_BODY, "description")?;
        if let Some(url) = &self.image_url
            && !is_post_image_url(url)
        {
            check_url(url)?;
        }
        check_text(&self.title, "title")?;
        check_text(&self.body, "description")
    }

    /// `normalize`, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        self.normalize();
        self.validate()?;
        Ok(self)
    }
}

/// Post pictures: the limit on what the browser sends, not what's stored
/// (the server shrinks it to fit `POST_IMAGE_SIDE`).
pub const POST_IMAGE_MAX_BYTES: usize = 8 * 1024 * 1024;
pub const POST_IMAGE_SIDE: u32 = 1600;
/// Uploads per person per hour; each picked picture is one, posted or not.
pub const POST_IMAGE_HOURLY_LIMIT: i64 = 30;

/// Where an uploaded post picture is served.
pub fn post_image_url(id: Uuid) -> String {
    format!("/api/post-images/{id}")
}

/// Whether `url` is one `post_image_url` made.
pub fn is_post_image_url(url: &str) -> bool {
    url.strip_prefix("/api/post-images/").is_some_and(|id| Uuid::parse_str(id).is_ok())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: Uuid,
    pub post_id: Uuid,
    pub author: PublicUser,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Comment {
    pub const MAX_BODY: usize = 2000;

    pub fn validate_body(body: &str) -> Result<(), Invalid> {
        filled(body, Self::MAX_BODY, "comment")?;
        check_text(body, "comment")
    }

    /// A comment as typed, trimmed, if `validate_body` takes it.
    pub fn clean_body(body: &str) -> Result<&str, Invalid> {
        let body = body.trim();
        Self::validate_body(body)?;
        Ok(body)
    }
}

/// Image and attachment links must at least be whole https addresses.
// TODO: once uploads go through R2, accept only URLs on our CDN.
pub(crate) fn check_url(url: &str) -> Result<(), Invalid> {
    if url.len() <= 2048 && WebUrl::parse(url).is_some_and(|url| url.is_https()) {
        Ok(())
    } else {
        Err("links must start with https://".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    fn input(image_url: &str) -> PostInput {
        PostInput {
            kind: PostKind::Game,
            title: "Mural".into(),
            body: "A big wall.".into(),
            image_url: Some(image_url.into()),
        }
    }

    #[test]
    fn accepts_uploaded_pictures_and_https_links() {
        assert!(input(&post_image_url(Uuid::nil())).validate().is_ok());
        assert!(input("https://example.com/a.jpg").validate().is_ok());
    }

    #[test]
    fn kind_slugs_round_trip_and_are_the_wire_names() {
        round_trips::<PostKind>();
        serde_is_slug::<PostKind>();
        serializes_as(PostKind::Passion, "\"passion\"");
        serializes_as(PostKind::Contract, "\"contract\"");
    }

    #[test]
    fn kinds_that_are_off_cant_be_picked_or_posted() {
        assert_eq!(PostKind::from_slug("contract"), None);
        assert_eq!(PostKind::from_slug("travel"), None);
        assert_eq!(PostKind::from_slug("app"), Some(PostKind::App));
        let mut post = input("https://example.com/a.jpg");
        post.kind = PostKind::Contract;
        assert!(post.validate().is_err());
    }

    #[test]
    fn rejects_other_image_urls() {
        for url in [
            "/api/post-images/nope",
            "/api/users/x/avatar",
            "javascript:alert(1)",
            "http://x.test/a.png",
            "https://x.test/a b.png",
            "https://x.test/\"onerror=\"x",
        ] {
            assert!(input(url).validate().is_err(), "{url}");
        }
    }

    #[test]
    fn posts_still_send_older_apps_an_empty_tag_list() {
        assert_eq!(serde_json::to_string(&NoTags).unwrap(), "[]");
        assert_eq!(serde_json::from_str::<NoTags>(r#"["Rust"]"#).unwrap(), NoTags);
    }
}
