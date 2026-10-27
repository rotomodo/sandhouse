//! Database access. Every query goes through sqlx's checked macros
//! (`query!`, `query_as!`), which compare SQL, column types and nullability
//! against the live schema at compile time, so the structs here can't drift
//! from postgres without a build error.
pub mod account;
pub mod apps;
pub mod api_tokens;
pub mod blocks;
pub mod boards;
pub mod channels;
pub mod comments;
pub mod conversations;
pub mod diagrams;
pub mod email_verifications;
pub mod embeddings;
pub mod events;
pub mod friends;
pub mod inbox;
pub mod interests;
pub mod link_sites;
pub mod meetings;
pub mod oauth;
pub mod pages;
pub mod people;
pub mod password_resets;
pub mod passwords;
pub mod post_images;
pub mod posts;
pub mod reports;
pub mod responses;
pub mod sessions;
pub mod sitemap;
pub mod spaces;
pub mod study;
pub mod users;
pub mod work_items;
