//! Pieces used by more than one page. Each has a stylesheet of the same name
//! in `assets/styles/`.
mod avatar;
mod back_button;
mod block_button;
mod board_tile;
mod brand;
pub mod chat;
mod confirm;
mod contact;
pub mod download;
mod dropdown;
mod dropped_files;
pub mod emoji;
mod emoji_icon;
pub mod embed;
mod footer;
mod form;
mod friend_button;
mod guest_note;
pub mod icon;
pub mod item_links;
mod join_button;
mod link_icon;
pub mod pictures;
pub mod popover;
pub mod editor;
pub mod markdown;
mod post_card;
mod pdf_button;
mod post_form;
mod profile_card;
mod reader;
mod redirect;
mod report_button;
mod screen_bar;
mod search_box;
mod seo;
pub mod share;
mod state;
mod tag_field;
mod title_field;
mod top_bar;
mod verify_email;
mod website;

pub use avatar::Avatar;
pub use back_button::BackButton;
pub use block_button::BlockButton;
pub use board_tile::BoardTile;
pub use brand::{Brand, DESCRIPTION, LOGO, TAGLINE, TITLE};
pub use confirm::{ConfirmAction, TrashedBanner};
pub use contact::ContactForm;
pub use download::DownloadLink;
pub use dropdown::{
    Dropdown, DropdownAction, DropdownField, DropdownItem, DropdownLabel, DropdownLink, DropdownNewTab, DropdownSeparator,
    open_menu,
};
pub use dropped_files::{take_dropped_files, take_picked_files};
pub use emoji_icon::{EmojiPicker, PageIcon, capitalized};
pub use footer::Footer;
pub use form::{ErrorLine, FormStatus, Mutation, StatusLine, SubmitButton, fit_to_text, use_mutation};
pub use friend_button::FriendButton;
pub use guest_note::GuestNote;
pub use join_button::JoinButton;
pub use link_icon::LinkIcon;
pub use markdown::Markdown;
pub use post_card::{PostCard, ago};
pub use post_form::PostForm;
pub use popover::PopoverDialog;
pub use pdf_button::{PdfButton, PdfMenuItem, board_page_pdf, public_wiki_page_pdf};
pub use profile_card::{ProfileCard, ProfileLinks, joined};
pub use share::{PublicButton, ShareButton};
pub use website::WebsiteLink;
pub use seo::{BLOG_DESCRIPTION, DESCRIPTION_CHARS, Missing, PageMeta, StructuredData, use_site_url_provider};
// The blog is on the website only (`pages::blog`).
#[cfg(not(feature = "native"))]
pub use seo::{BlogData, BlogPostData};
pub use reader::{PagerLink, ReaderFrame, toc_headings};
pub use redirect::{Redirect, RequireSignIn};
pub use report_button::ReportButton;
pub use screen_bar::ScreenBar;
pub use search_box::SearchBox;
pub use state::{EmptyState, LoadError, Loading, LoadingBoundary, LoadingInline, NotHere, not_found};
pub use tag_field::{TagField, finish_tag_draft};
pub use title_field::TitleField;
pub use top_bar::{BoardBar, InboxLinks, TopBar};
pub(crate) use top_bar::use_waiting;
pub use verify_email::{NewBoardLink, VerifyEmailDialog, VerifyEmailNote};
