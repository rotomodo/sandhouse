//! One module per route in `ui::Route`.
mod about;
mod account;
mod admin;
mod blog;
mod board;
mod boards;
mod docs;
mod download;
mod feed;
mod inbox;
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
mod welcome;

pub use about::About;
pub use account::{AccessTokens, Account, AccountInfo, AccountLayout, MatchSettings, Preferences};
pub use admin::Admin;
pub use blog::{Blog, BlogArticle};
pub use board::{
    BoardLayout, BoardPage, BoardSettingsPage, DeckPage, DeckQuiz, DeckStudy, DiagramPage, History, LatexDocPage, LegacyItems, LegacyPages, MeetingsPage, PageView,
    PresentPage, PresentationPage,
    SpacePage, TextChannel, Trash, VoiceChannel, WikiReader, WorkItemPage,
};
pub(crate) use board::{DiagramThumb, SlideView};
pub use boards::Boards;
pub use docs::{Docs, DocsArticle};
pub use download::Download;
pub(crate) use docs::slugs as help_slugs;
pub use feed::{Feed, FeedQuery, FeedView};
pub(crate) use feed::{provide_feed_memory, use_feed_memory};
pub use inbox::InboxPage;
pub(crate) use inbox::InboxFeedView;
pub use messages::{Friends, Inbox, MessagesLayout, NewMessage, Requests, Thread};
pub(crate) use messages::{MessagesPanel, try_use_inbox};
pub use new_board::NewBoard;
pub use new_post::NewPost;
pub use not_found::NotFound;
pub use oauth::OAuthConsent;
pub use password_reset::{ForgotPassword, ResetPassword};
pub use post::PostPage;
pub use privacy::Privacy;
pub use profile::Profile;
pub use public_items::{PublicDeckPage, PublicDiagramPage, PublicSlidesPage};
pub use public_wiki::{PublicWiki, PublicWikiPage};
pub use support::Support;
pub use terms::Terms;
pub use signin::{SignIn, SignUp};
pub use welcome::Welcome;
