//! Pieces used by more than one page. Each has a stylesheet of the same name
//! in `assets/styles/`.
mod access_fields;
mod avatar;
mod back_button;
mod back_link;
mod block_button;
mod board_tile;
mod brand;
pub mod canvas;
pub mod chat;
mod color_wheel;
mod comment_box;
mod confirm;
mod contact;
pub mod download;
mod dropdown;
mod dropped_files;
pub mod editor;
pub mod embed;
pub mod emoji;
mod emoji_icon;
mod footer;
mod form;
mod friend_button;
mod guest_note;
mod hydrated;
pub mod icon;
mod icon_button;
mod invite_menu;
pub mod item_links;
mod join_button;
mod link_icon;
pub mod markdown;
mod pdf_button;
pub mod pictures;
pub mod popover;
mod presence;
mod post_card;
mod post_form;
mod profile_card;
mod reader;
mod redirect;
mod report_button;
mod save_status;
mod screen_bar;
mod search_box;
mod seo;
pub mod share;
mod shortcuts;
mod state;
mod title_field;
mod top_bar;
mod verify_email;
mod website;

pub(crate) use access_fields::{AccessFields, BoardsPick};
pub use avatar::Avatar;
pub(crate) use avatar::insect_src;
pub use back_button::BackButton;
pub use back_link::BackLink;
pub use block_button::BlockButton;
pub use board_tile::BoardTile;
pub use color_wheel::ColorWheel;
pub use brand::{Brand, DESCRIPTION, LOGO, TAGLINE, TITLE};
pub use comment_box::{CommentBox, CommentRow, EditBox};
pub use confirm::{ConfirmAction, TrashedBanner};
pub use contact::ContactForm;
pub use download::DownloadLink;
pub use dropdown::{
    Dropdown, DropdownAction, DropdownField, DropdownItem, DropdownLabel, DropdownLink, DropdownNewTab,
    DropdownSeparator, DropdownShare, DropdownToggle, open_menu,
};
pub use dropped_files::{take_dropped_files, take_picked_files};
pub use emoji_icon::{EmojiPicker, PageIcon, capitalized};
pub use footer::Footer;
pub use form::{
    ErrorLine, FormStatus, Mutation, PasswordField, SaveButton, StatusLine, SubmitButton, fit_to_text, use_mutation,
};
pub use friend_button::FriendButton;
pub(crate) use friend_button::FriendAction;
pub use guest_note::GuestNote;
pub use hydrated::use_hydrated;
pub use icon_button::IconButton;
pub use invite_menu::InviteItems;
pub use join_button::JoinButton;
pub use link_icon::LinkIcon;
pub use markdown::{Markdown, PreloadEditor};
pub use pdf_button::{PdfButton, PdfMenuItem, board_page_pdf, public_wiki_page_pdf};
pub use popover::{DialogActions, DialogSlot, PopoverDialog, use_dialog_slot};
pub use presence::{Person, PresenceCard};
pub use post_card::{PostCard, ago};
pub use post_form::PostForm;
pub use profile_card::{ProfileCard, ProfileLinks, joined};
pub use seo::{BLOG_DESCRIPTION, DESCRIPTION_CHARS, Missing, PageMeta, StructuredData, use_site_url_provider};
pub use share::{PublicButton, ShareButton};
pub use website::WebsiteLink;
// The blog is on the website only (`pages::blog`).
pub use reader::{PagerLink, ReaderFrame, toc_headings};
pub use redirect::{Redirect, RequireSignIn};
pub use report_button::ReportButton;
pub(crate) use save_status::{SaveStatusBadge, is_urgent, use_settled};
pub use screen_bar::ScreenBar;
pub use search_box::SearchBox;
#[cfg(not(feature = "native"))]
pub use seo::{BlogData, BlogPostData, FEATURES_DESCRIPTION, FeatureData, FeaturesData};
pub use shortcuts::use_shortcuts;
pub use state::{EmptyState, LoadError, Loading, LoadingBoundary, LoadingInline, NotHere, not_found};
/// The apps' sign-in gate shows it on its own (`native::gate`).
#[cfg(feature = "native")]
pub use state::WalkingOnSand;
pub use title_field::TitleField;
pub(crate) use top_bar::use_waiting;
pub use top_bar::{BoardBar, InboxLinks, TopBar};
pub use verify_email::{NewBoardLink, VerifyEmailDialog, VerifyEmailNote};
