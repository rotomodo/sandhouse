//! Pieces used by more than one page. Each has a stylesheet of the same name
//! in `assets/styles/`.
mod avatar;
mod back_button;
mod block_button;
mod board_tile;
mod brand;
mod footer;
mod friend_button;
pub mod icon;
mod join_button;
mod link_icon;
pub mod markdown;
mod post_card;
mod profile_card;
mod redirect;
mod report_button;
mod search_box;
mod tag_field;
mod top_bar;

pub use avatar::Avatar;
pub use back_button::BackButton;
pub use block_button::BlockButton;
pub use board_tile::BoardTile;
pub use brand::{Brand, LOGO};
pub use footer::Footer;
pub use friend_button::FriendButton;
pub use join_button::JoinButton;
pub use link_icon::LinkIcon;
pub use markdown::Markdown;
pub use post_card::{PostCard, ago};
pub use profile_card::{ProfileCard, ProfileLinks, joined};
pub use redirect::Redirect;
pub use report_button::ReportButton;
pub use search_box::SearchBox;
pub use tag_field::{TagField, finish_tag_draft};
pub use top_bar::{BoardBar, TopBar};
