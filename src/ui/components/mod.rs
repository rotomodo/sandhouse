//! Pieces used by more than one page. Each has a stylesheet of the same name
//! in `assets/styles/`.
mod avatar;
mod brand;
mod footer;
mod friend_button;
mod link_icon;
mod post_card;
mod profile_card;
mod search_box;
mod top_bar;

pub use avatar::Avatar;
pub use brand::Brand;
pub use footer::Footer;
pub use friend_button::FriendButton;
pub use link_icon::LinkIcon;
pub use post_card::{PostCard, ago};
pub use profile_card::{ProfileCard, ProfileLinks, joined};
pub use search_box::SearchBox;
pub use top_bar::TopBar;
