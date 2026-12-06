//! Types that cross the wire between the server and the browser. Everything
//! here compiles to wasm, so no sqlx, tokio or axum.
pub mod account;
// The admin page is the web app's only (see `ui::pages`), but the server
// reads into these too (`backend::db::users`), so they stay whenever it's
// built, even beside `native` (`ui`'s native tests turn on both).
#[cfg(any(not(feature = "native"), feature = "server"))]
pub mod admin;
pub mod app_version;
pub mod auth;
pub mod blog;
pub mod board;
pub mod channel;
pub mod collab;
pub mod contact;
pub mod conversation;
pub mod diagram;
pub mod discovery;
pub mod event;
pub mod feature;
pub mod files;
pub mod folder;
pub mod friend;
pub mod gateway;
pub mod health;
pub mod history;
pub mod inbox;
pub mod invite;
pub mod matching;
pub mod math;
pub mod item;
pub mod latex;
pub mod meeting;
pub mod notify;
pub mod merge;
pub mod oauth;
pub mod onboarding;
pub mod order;
pub mod page;
pub mod pdf;
pub mod permission;
pub mod person;
pub mod post;
pub mod push;
pub mod safety;
pub mod sketch;
pub mod slides;
pub mod slug;
pub mod space;
pub mod space_doc;
pub mod sync;
pub mod study;
pub mod text;
pub mod text_changes;
pub mod theme;
pub mod token;
pub mod user;
pub mod voice;
pub mod web;
pub mod webhook;
pub mod wiki;
pub mod work_item;

pub use text::Invalid;
