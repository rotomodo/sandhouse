//! One module per route in `ui::Route`.
mod account;
mod admin;
mod board;
mod boards;
mod feed;
mod friends;
mod messages;
mod new_board;
mod new_post;
mod not_found;
mod password_reset;
mod profile;
mod signin;

pub use account::{Account, AccountInfo, AccountLayout, Preferences};
pub use admin::Admin;
pub use board::{BoardLayout, BoardPage, TextChannel, VoiceChannel, Wiki, WikiPage, WorkItemPage, WorkItems};
pub use boards::Boards;
pub use feed::{Feed, FeedQuery};
pub use friends::Friends;
pub use messages::{Inbox, MessagesLayout, NewMessage, Requests, Thread};
pub(crate) use messages::try_use_inbox;
pub use new_board::NewBoard;
pub use new_post::NewPost;
pub use not_found::NotFound;
pub use password_reset::{ForgotPassword, ResetPassword};
pub use profile::Profile;
pub use signin::{SignIn, SignUp};
