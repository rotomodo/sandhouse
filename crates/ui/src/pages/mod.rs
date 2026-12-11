//! One module per route in `ui::Route`.
#[cfg(not(feature = "native"))]
mod about;
mod account;
// The admin page: the web app's only, never built into the apps, which
// stand in for it like the website's pages (`website`).
#[cfg(not(feature = "native"))]
mod admin;
#[cfg(not(feature = "native"))]
mod blog;
mod board;
mod boards;
#[cfg(not(feature = "native"))]
mod docs;
// The website's pages for newcomers and search engines (these, About, the
// blog, the feature pages, the help centre): on the web only. The apps link
// to them on the website instead, and stand in for them at their addresses
// (`website`).
// Support and the policies are in the apps too.
#[cfg(not(feature = "native"))]
mod download;
#[cfg(not(feature = "native"))]
mod features;
mod feed;
mod inbox;
mod invite;
mod messages;
mod new_board;
mod new_post;
mod not_found;
mod oauth;
mod password_reset;
mod post;
mod privacy;
mod profile;
mod public_items;
mod public_wiki;
mod signin;
mod support;
mod terms;
mod unsubscribe;
mod welcome;
#[cfg(feature = "native")]
mod website;

#[cfg(not(feature = "native"))]
pub use about::About;
pub use account::{AccessTokens, Account, AccountInfo, AccountLayout, MatchSettings, Preferences};
#[cfg(not(feature = "native"))]
pub use admin::{Admin, AdminLayout, AdminReports, AdminSources, AdminSuspended, AdminUserPage, AdminUsers};
#[cfg(not(feature = "native"))]
pub use blog::{Blog, BlogArticle};
pub use board::{
    BoardLayout, BoardMembers, BoardPage, BoardSettingsPage, ChannelThread, DeckPage, DeckProgress, DeckQuiz, DeckQuizzes, DeckStudy, DiagramPage, EditQuiz, SketchPage, NewQuiz, History, LatexDocPage, LegacyItems, LegacyPages, MeetingsPage, PageView,
    PresentPage, PresentationPage, QuizPage,
    SpacePage, TextChannel, Trash, VoiceChannel, WikiReader, WorkItemPage,
};
pub(crate) use board::{DiagramThumb, SlideView};
pub use boards::Boards;
#[cfg(not(feature = "native"))]
pub use docs::{Docs, DocsArticle};
#[cfg(not(feature = "native"))]
pub use download::Download;
#[cfg(not(feature = "native"))]
pub use features::{FeaturePage, Features};
#[cfg(not(feature = "native"))]
pub(crate) use docs::slugs as help_slugs;
pub use feed::{Feed, FeedQuery, FeedView};
pub(crate) use feed::{provide_feed_memory, use_feed_memory};
pub use inbox::InboxPage;
pub use invite::InvitePage;
pub(crate) use inbox::InboxFeedView;
pub use messages::{DirectThread, Friends, Inbox, MessagesLayout, NewMessage, Requests, Thread};
pub(crate) use messages::{MessagesPanel, try_use_inbox};
pub use new_board::NewBoard;
pub use new_post::{NewPost, NewPostButton};
pub use not_found::NotFound;
pub use oauth::OAuthConsent;
pub use password_reset::{ForgotPassword, ResetPassword};
pub use post::PostPage;
pub use privacy::Privacy;
pub use profile::Profile;
pub use public_items::{PublicDeckPage, PublicDiagramPage, PublicSlidesPage};
pub use public_wiki::{PublicWiki, PublicWikiFrame, PublicWikiPage};
pub use support::Support;
pub use terms::Terms;
pub use unsubscribe::Unsubscribe;
#[cfg(feature = "native")]
pub use website::{About, Admin, AdminLayout, AdminReports, AdminSources, AdminSuspended, AdminUserPage, AdminUsers, Blog, BlogArticle, Docs, DocsArticle, Download, FeaturePage, Features};
pub use signin::{SignIn, SignUp};
pub use welcome::Welcome;
