//! Types that cross the wire between the server and the browser. Everything
//! here compiles to wasm, so no sqlx, tokio or axum.
pub mod account;
pub mod auth;
pub mod board;
pub mod channel;
pub mod contact;
pub mod conversation;
pub mod discovery;
pub mod event;
pub mod friend;
pub mod health;
pub mod inbox;
pub mod meeting;
pub mod onboarding;
pub mod order;
pub mod page;
pub mod permission;
pub mod person;
pub mod post;
pub mod response;
pub mod safety;
pub mod space;
pub mod study;
pub mod user;
pub mod voice;
pub mod wiki;
pub mod work_item;
