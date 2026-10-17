//! The UI, rendered on the server and hydrated in the browser.

use dioxus::prelude::*;

mod components;
mod history;
mod pages;
mod panels;
mod shell;
mod voice;

use crate::{api, models::account::Theme};
use pages::{
    Account, AccountInfo, AccountLayout, Admin, BoardLayout, BoardPage, Boards, Feed, FeedQuery, ForgotPassword, Friends, Inbox, InboxPage, MessagesLayout, NewBoard, NewMessage, NewPost, PostPage,
    NotFound, Preferences, Privacy, Profile, Requests, ResetPassword, SignIn, SignUp, TextChannel, Thread, VoiceChannel, Welcome, Wiki, WikiPage, Trash, WorkItemPage, WorkItems,
};
use shell::{Home, Shell};
use uuid::Uuid;

/// Every stylesheet, loaded once for the whole app rather than by the page
/// that uses it, so client-side navigation never shows a page unstyled.
/// Order matters only for `base.css`, which defines the color tokens.
const STYLESHEETS: &[Asset] = &[
    asset!("/assets/styles/base.css"),
    asset!("/assets/styles/buttons.css"),
    asset!("/assets/styles/forms.css"),
    asset!("/assets/styles/avatar.css"),
    asset!("/assets/styles/back_button.css"),
    asset!("/assets/styles/board_tile.css"),
    asset!("/assets/styles/shell.css"),
    asset!("/assets/styles/link_icon.css"),
    asset!("/assets/styles/brand.css"),
    asset!("/assets/styles/dropdown.css"),
    asset!("/assets/styles/search_box.css"),
    asset!("/assets/styles/top_bar.css"),
    asset!("/assets/styles/tag_field.css"),
    asset!("/assets/styles/footer.css"),
    asset!("/assets/styles/post_card.css"),
    asset!("/assets/styles/profile_card.css"),
    asset!("/assets/styles/feed.css"),
    asset!("/assets/styles/post_page.css"),
    asset!("/assets/styles/auth.css"),
    asset!("/assets/styles/safety.css"),
    asset!("/assets/styles/account.css"),
    asset!("/assets/styles/profile.css"),
    asset!("/assets/styles/compose.css"),
    asset!("/assets/styles/welcome.css"),
    asset!("/assets/styles/messages.css"),
    asset!("/assets/styles/inbox.css"),
    asset!("/assets/styles/panels.css"),
    asset!("/assets/styles/people.css"),
    asset!("/assets/styles/board.css"),
    asset!("/assets/styles/markdown.css"),
    asset!("/assets/styles/channel.css"),
    asset!("/assets/styles/work_items.css"),
    asset!("/assets/styles/wiki.css"),
    asset!("/assets/styles/not_found.css"),
    asset!("/assets/styles/privacy.css"),
];

#[derive(Clone, Debug, PartialEq, Routable)]
enum Route {
    // Every page sits in the shell: the rail of your boards, or the phone
    // switch (see `shell`).
    #[layout(Shell)]
        #[route("/")]
        Home {},
        #[route("/discover?:..query")]
        Feed { query: FeedQuery },
        #[route("/post")]
        NewPost {},
        #[route("/p/:id")]
        PostPage { id: Uuid },
        #[route("/u/:handle")]
        Profile { handle: String },
        #[layout(AccountLayout)]
            #[route("/account?:notice")]
            Account { notice: String },
            #[route("/account/info?:notice")]
            AccountInfo { notice: String },
            #[route("/account/preferences")]
            Preferences {},
        #[end_layout]
        // Static segments before `:id`, so they aren't read as an id.
        #[layout(MessagesLayout)]
            #[route("/messages")]
            Inbox {},
            #[route("/messages/requests")]
            Requests {},
            #[route("/messages/new/:handle")]
            NewMessage { handle: String },
            #[route("/messages/:id")]
            Thread { id: Uuid },
        #[end_layout]
        #[route("/admin")]
        Admin {},
        // Friends are in Messages now; this keeps old links working.
        #[route("/friends")]
        Friends {},
        #[route("/inbox")]
        InboxPage {},
        #[route("/boards")]
        Boards {},
        #[route("/boards/new")]
        NewBoard {},
        // Inside a board: its side panel (channels, work items, pages) and
        // what's open next to it. Non-members only ever see the overview.
        #[nest("/boards/:id")]
            #[layout(BoardLayout)]
                #[route("/")]
                BoardPage { id: Uuid },
                #[route("/c/:channel")]
                TextChannel { id: Uuid, channel: Uuid },
                #[route("/v/:channel")]
                VoiceChannel { id: Uuid, channel: Uuid },
                // `layout` is "list" or "kanban"; anything else (usually
                // nothing) is the one you last used.
                #[route("/items?:layout")]
                WorkItems { id: Uuid, layout: String },
                #[route("/items/:number")]
                WorkItemPage { id: Uuid, number: i32 },
                #[route("/pages")]
                Wiki { id: Uuid },
                // Pages and work items in the trash.
                #[route("/trash")]
                Trash { id: Uuid },
                #[route("/pages/:page")]
                WikiPage { id: Uuid, page: Uuid },
            #[end_layout]
        #[end_nest]
        #[route("/privacy")]
        Privacy {},
        #[route("/signin?:error")]
        SignIn { error: String },
        #[route("/signup?:error")]
        SignUp { error: String },
        // Where a new account lands; outside the shell, like signing up.
        #[route("/welcome")]
        Welcome {},
        #[route("/forgot?:sent")]
        ForgotPassword { sent: String },
        #[route("/reset?:token&:error")]
        ResetPassword { token: String, error: String },
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
}

impl Route {
    /// The board a page is inside, if any.
    fn board_id(&self) -> Option<Uuid> {
        match *self {
            Route::BoardPage { id }
            | Route::TextChannel { id, .. }
            | Route::VoiceChannel { id, .. }
            | Route::WorkItems { id, .. }
            | Route::WorkItemPage { id, .. }
            | Route::Wiki { id }
            | Route::Trash { id }
            | Route::WikiPage { id, .. } => Some(id),
            _ => None,
        }
    }
}

#[component]
pub fn App() -> Element {
    rsx! {
        document::Title { "SandHouse: find people who want the same big thing" }
        document::Meta {
            name: "description",
            content: "SandHouse brings together people with the same ambitions, whether that's a trip, a startup, a research project or something else, so they can go after it together.",
        }
        // The tab icon: the brand's ant, dark or light to suit the browser.
        document::Link { rel: "icon", r#type: "image/svg+xml", href: components::LOGO }
        for href in STYLESHEETS {
            document::Stylesheet { href: *href }
        }
        Themed { Router::<Route> {} }
    }
}

/// Wraps the app in the signed-in user's theme (see `assets/styles/base.css`).
/// Resolved during server rendering, so the first paint is already right.
/// The theme is shared as a `Signal<Theme>` context, so the account page's
/// picker restyles everything the moment it's clicked.
#[component]
fn Themed(children: Element) -> Element {
    // If it can't be loaded, the default (follow the OS) is a fine fallback.
    let saved = use_server_future(|| async { api::account::theme().await.unwrap_or_default() })?;
    let initial = saved.read().unwrap_or_default();
    let theme = use_context_provider(|| Signal::new(initial));

    rsx! {
        div { class: "app", "data-theme": theme.read().slug(), {children} }
    }
}

/// The theme picked on the account page; set it to restyle the whole app.
pub fn use_theme() -> Signal<Theme> {
    use_context()
}

/// Waits `ms` milliseconds, for polling. Only the browser ever wakes up:
/// on the server (where effects and futures don't outlive the render) it
/// never finishes.
async fn sleep(ms: u32) {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    gloo_timers::future::TimeoutFuture::new(ms).await;
    #[cfg(not(all(feature = "web", target_arch = "wasm32")))]
    {
        let _ = ms;
        std::future::pending::<()>().await;
    }
}

/// Copies `route`'s full address (this site's, then its path) for a "Copy
/// link" button. False if the browser wouldn't (no permission, say).
async fn copy_link(route: &Route) -> bool {
    let path = route.to_string();
    document::eval(&format!("await navigator.clipboard.writeText(location.origin + {path:?}); return true;"))
        .join::<bool>()
        .await
        .is_ok()
}

/// What a server function's error says, for showing under a form.
fn error_text(err: &HttpError) -> String {
    err.message.clone().unwrap_or_else(|| err.status.to_string())
}
