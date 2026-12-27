//! The UI, rendered on the server and hydrated in the browser.

use dioxus::prelude::*;

mod cache;
mod components;
mod device_docs;
mod gateway;
mod history;
mod haptics;
mod latest;
mod local_time;
#[cfg(feature = "native")]
pub mod native;
mod pages;
mod panels;
// The `Routable` derive handles an error for `NotFound`'s `Vec<String>`, which
// can't fail to parse: its error is `Infallible`, the never type since Rust
// 1.100, so rustc calls that arm unreachable. The derive's code doesn't take
// the enum's own attributes, only its module's.
#[expect(unreachable_code, reason = "from the `Routable` derive")]
mod route;
mod shell;
mod stored;
mod swipes;
mod viewport;
mod voice;
mod webmcp;

use models::{
    item::{ItemKind, ItemRef, LinkTarget},
    theme::Appearance,
};
use pages::FeedQuery;
use route::Route;
use uuid::Uuid;
use components::TITLE;
/// What the blog is, for its feed (`src/site`, in the app).
pub use components::BLOG_DESCRIPTION;

/// Every stylesheet, loaded once for the whole app rather than by the page
/// that uses it, so client-side navigation never shows a page unstyled.
/// Order matters only for `base.css`, which defines the tokens the rest read.
const STYLESHEETS: &[Asset] = &[
    asset!("/assets/styles/base.css"),
    asset!("/assets/styles/glass.css"),
    asset!("/assets/styles/buttons.css"),
    asset!("/assets/styles/forms.css"),
    asset!("/assets/styles/avatar.css"),
    asset!("/assets/styles/presence.css"),
    asset!("/assets/styles/state.css"),
    asset!("/assets/styles/back_button.css"),
    asset!("/assets/styles/board_tile.css"),
    asset!("/assets/styles/shell.css"),
    asset!("/assets/styles/link_icon.css"),
    asset!("/assets/styles/brand.css"),
    asset!("/assets/styles/dropdown.css"),
    asset!("/assets/styles/search_box.css"),
    asset!("/assets/styles/top_bar.css"),
    asset!("/assets/styles/screen_bar.css"),
    asset!("/assets/styles/footer.css"),
    asset!("/assets/styles/post_card.css"),
    asset!("/assets/styles/profile_card.css"),
    asset!("/assets/styles/feed.css"),
    asset!("/assets/styles/post_page.css"),
    asset!("/assets/styles/auth.css"),
    asset!("/assets/styles/safety.css"),
    // The admin page is the web app's only (`pages::admin`).
    #[cfg(not(feature = "native"))]
    asset!("/assets/styles/admin.css"),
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
    asset!("/assets/styles/editor.css"),
    asset!("/assets/styles/channel.css"),
    asset!("/assets/styles/work_items.css"),
    asset!("/assets/styles/wiki.css"),
    asset!("/assets/styles/wiki_reader.css"),
    asset!("/assets/styles/study.css"),
    asset!("/assets/styles/canvas.css"),
    asset!("/assets/styles/diagrams.css"),
    asset!("/assets/styles/draw.css"),
    asset!("/assets/styles/slides.css"),
    asset!("/assets/styles/latex.css"),
    asset!("/assets/styles/spaces.css"),
    asset!("/assets/styles/board_settings.css"),
    asset!("/assets/styles/board_themes.css"),
    asset!("/assets/styles/meetings.css"),
    asset!("/assets/styles/not_found.css"),
    asset!("/assets/styles/privacy.css"),
    asset!("/assets/styles/docs.css"),
    asset!("/assets/styles/blog.css"),
    asset!("/assets/styles/features.css"),
    asset!("/assets/styles/download.css"),
];

impl Route {
    /// Sign in, with no error to show.
    fn sign_in() -> Self {
        Route::SignIn { error: String::new() }
    }

    /// Sign up, with no error to show.
    fn sign_up() -> Self {
        Route::SignUp { error: String::new() }
    }

    /// Discover, unfiltered.
    fn discover() -> Self {
        Route::Feed { query: FeedQuery::default() }
    }

    /// Whether this page is somewhere in a board worth coming back to: the
    /// overview, a channel, a space, a page, a deck, a diagram or a
    /// presentation. Not settings, the trash, history, a study session or
    /// presenting.
    /// Opening one records it (`MyBoardsState::placed`), and `/` and the
    /// boards icon go back to it.
    fn is_place(&self) -> bool {
        match self {
            Route::BoardPage { .. }
            | Route::TextChannel { .. }
            | Route::ChannelThread { .. }
            | Route::VoiceChannel { .. }
            | Route::MeetingsPage { .. }
            | Route::SpacePage { .. }
            | Route::WorkItemPage { .. }
            | Route::PageView { .. }
            | Route::WikiReader { .. }
            | Route::DeckPage { .. }
            | Route::DeckProgress { .. }
            | Route::DeckQuizzes { .. }
            | Route::DiagramPage { .. }
            | Route::SketchPage { .. }
            | Route::PresentationPage { .. }
            | Route::LatexDocPage { .. } => true,
            Route::BoardSettingsPage { .. }
            | Route::BoardMembers { .. }
            | Route::LegacyItems { .. }
            | Route::LegacyPages { .. }
            | Route::Trash { .. }
            | Route::History { .. }
            | Route::DeckStudy { .. }
            | Route::DeckQuiz { .. }
            | Route::QuizPage { .. }
            | Route::EditQuiz { .. }
            | Route::NewQuiz { .. }
            | Route::PresentPage { .. } => false,
            _ => false,
        }
    }

    /// Whether this page is a space or something in one: what can go full
    /// screen (`pages::board::PaneHeader`). Not the overview, channels,
    /// meetings, settings or the trash.
    fn in_space(&self) -> bool {
        matches!(
            self,
            Route::SpacePage { .. }
                | Route::WorkItemPage { .. }
                | Route::PageView { .. }
                | Route::History { .. }
                | Route::WikiReader { .. }
                | Route::DeckPage { .. }
                | Route::DeckStudy { .. }
                | Route::DeckProgress { .. }
                | Route::DeckQuiz { .. }
                | Route::DeckQuizzes { .. }
                | Route::QuizPage { .. }
                | Route::EditQuiz { .. }
                | Route::NewQuiz { .. }
                | Route::DiagramPage { .. }
                | Route::SketchPage { .. }
                | Route::PresentationPage { .. }
                | Route::PresentPage { .. }
                | Route::LatexDocPage { .. }
        )
    }

    /// Pages for reading, which visitors often land on from outside (a
    /// search, a shared link): About, the policies, the downloads, the help
    /// centre, the blog, the feature pages and public spaces. They get the simple top bar (the brand,
    /// then Discover, your boards and your account, `components::TopBar`),
    /// and visitors who aren't signed in get only the brand and Sign in.
    fn is_simple(&self) -> bool {
        matches!(
            self,
            Route::About {}
                | Route::Support {}
                | Route::Privacy {}
                | Route::Terms {}
                | Route::Download {}
                | Route::Docs {}
                | Route::DocsArticle { .. }
                | Route::Blog {}
                | Route::BlogArticle { .. }
                | Route::Features {}
                | Route::FeaturePage { .. }
                | Route::PublicWiki { .. }
                | Route::PublicWikiPage { .. }
                | Route::PublicDiagramPage { .. }
                | Route::PublicSlidesPage { .. }
                | Route::PublicDeckPage { .. }
        )
    }

    /// The board item this page shows (`models::item`), whatever's being
    /// done to it: a page (or its history), a deck (studied, quizzed, ...),
    /// a diagram, a presentation (or presenting it) or a LaTeX document.
    /// Not a work item, whose address is its number, nor a sketch, which
    /// links don't go to.
    fn item(&self) -> Option<ItemRef> {
        let (kind, id) = match *self {
            Route::PageView { page, .. } | Route::History { page, .. } | Route::WikiReader { page, .. } => {
                (ItemKind::Page, page)
            }
            Route::DeckPage { deck, .. }
            | Route::DeckStudy { deck, .. }
            | Route::DeckProgress { deck, .. }
            | Route::DeckQuiz { deck, .. }
            | Route::DeckQuizzes { deck, .. }
            | Route::NewQuiz { deck, .. }
            | Route::QuizPage { deck, .. }
            | Route::EditQuiz { deck, .. } => (ItemKind::Deck, deck),
            Route::DiagramPage { diagram, .. } => (ItemKind::Diagram, diagram),
            Route::PresentationPage { presentation, .. } | Route::PresentPage { presentation, .. } => {
                (ItemKind::Slides, presentation)
            }
            Route::LatexDocPage { doc, .. } => (ItemKind::Latex, doc),
            _ => return None,
        };
        Some(ItemRef::new(kind, id))
    }

    /// The board a page is inside, if any.
    fn board_id(&self) -> Option<Uuid> {
        match *self {
            Route::BoardPage { id }
            | Route::BoardSettingsPage { id, .. }
            | Route::BoardMembers { id }
            | Route::TextChannel { id, .. }
            | Route::ChannelThread { id, .. }
            | Route::VoiceChannel { id, .. }
            | Route::MeetingsPage { id }
            | Route::SpacePage { id, .. }
            | Route::LegacyItems { id, .. }
            | Route::WorkItemPage { id, .. }
            | Route::LegacyPages { id }
            | Route::Trash { id }
            | Route::PageView { id, .. }
            | Route::History { id, .. }
            | Route::WikiReader { id, .. }
            | Route::DeckPage { id, .. }
            | Route::DeckStudy { id, .. }
            | Route::DeckProgress { id, .. }
            | Route::DeckQuiz { id, .. }
            | Route::DeckQuizzes { id, .. }
            | Route::QuizPage { id, .. }
            | Route::EditQuiz { id, .. }
            | Route::NewQuiz { id, .. }
            | Route::DiagramPage { id, .. }
            | Route::SketchPage { id, .. }
            | Route::PresentationPage { id, .. }
            | Route::LatexDocPage { id, .. }
            | Route::PresentPage { id, .. } => Some(id),
            _ => None,
        }
    }
}

/// The place in `board` that `path` is (see `Route::is_place`), as stored:
/// `None` for anything else, so a stored place is always an app page in
/// that board and never somewhere outside the site. The server checks what
/// it's sent with this, and `/` checks again before redirecting there.
pub fn board_place(board: Uuid, path: &str) -> Option<String> {
    let route = path.parse::<Route>().ok()?;
    (route.is_place() && route.board_id() == Some(board)).then(|| address(&route))
}

/// Where a wiki's page is read on its board, for a PDF's `[[links]]`
/// (`backend::state::Site`).
pub fn wiki_page_path(board: Uuid, page: Uuid) -> String {
    address(&Route::WikiReader { id: board, page })
}

/// Where a link to `target` goes (`models::item`): where it opens on its
/// board, or with `public`, for readers who may not be on it (on a public
/// page, or reading from another board), its public page if it's public.
pub(crate) fn item_route(target: &LinkTarget, public: bool) -> Route {
    let id = target.board_id;
    let thing = target.item.id;
    if public && target.public {
        match target.item.kind {
            ItemKind::Page => return Route::PublicWikiPage { space: target.space_id, page: thing },
            ItemKind::Diagram => return Route::PublicDiagramPage { diagram: thing },
            ItemKind::Slides => return Route::PublicSlidesPage { presentation: thing, slide: String::new() },
            ItemKind::Deck => return Route::PublicDeckPage { deck: thing },
            // Todo boards and LaTeX documents are never public.
            ItemKind::WorkItem | ItemKind::Latex => {}
        }
    }
    match target.item.kind {
        ItemKind::Page => Route::PageView { id, page: thing },
        ItemKind::WorkItem => match target.number {
            Some(number) => Route::WorkItemPage { id, number },
            None => Route::SpacePage { id, space: target.space_id, folder: None, layout: String::new() },
        },
        ItemKind::Diagram => Route::DiagramPage { id, diagram: thing },
        ItemKind::Slides => Route::PresentationPage { id, presentation: thing },
        ItemKind::Deck => Route::DeckPage { id, deck: thing },
        ItemKind::Latex => Route::LatexDocPage { id, doc: thing },
    }
}

/// `item_route`'s address, for a PDF's links (`backend::state::Site`).
pub fn item_path(target: &LinkTarget, public: bool) -> String {
    address(&item_route(target, public))
}

/// A route's address as its page gives it to search engines: without the
/// empty `?` the router leaves on routes with an optional query.
fn address(route: &Route) -> String {
    let path = route.to_string();
    path.strip_suffix('?').map(str::to_owned).unwrap_or(path)
}

/// The addresses of what anyone may read, for the sitemap
/// (src/site/seo.rs, in the app). Made by the router like every link, so they're
/// the same as the canonical address each of those pages gives. The
/// server's alone: the apps don't have the help centre's articles.
#[cfg(not(feature = "native"))]
pub mod public_paths {
    use uuid::Uuid;

    use super::{FeedQuery, Route, address, pages::help_slugs};
    use models::{item::ItemKind, post::PostKind};

    pub fn board(id: Uuid) -> String {
        address(&Route::BoardPage { id })
    }

    pub fn post(id: Uuid) -> String {
        address(&Route::PostPage { id })
    }

    /// Discover's posts of one kind.
    pub fn kind(kind: PostKind) -> String {
        address(&Route::Feed { query: FeedQuery { kind: Some(kind), ..FeedQuery::default() } })
    }

    pub fn wiki_page(space: Uuid, page: Uuid) -> String {
        address(&Route::PublicWikiPage { space, page })
    }

    /// A public diagram's, presentation's or deck's page; `None` for kinds
    /// without one of their own.
    pub fn item(kind: ItemKind, id: Uuid) -> Option<String> {
        let route = match kind {
            ItemKind::Diagram => Route::PublicDiagramPage { diagram: id },
            ItemKind::Slides => Route::PublicSlidesPage { presentation: id, slide: String::new() },
            ItemKind::Deck => Route::PublicDeckPage { deck: id },
            ItemKind::Page | ItemKind::WorkItem | ItemKind::Latex => return None,
        };
        Some(address(&route))
    }

    /// The blog's index.
    pub fn blog() -> String {
        address(&Route::Blog {})
    }

    /// A blog post (`backend::blog`).
    pub fn blog_post(slug: &str) -> String {
        address(&Route::BlogArticle { slug: slug.to_owned() })
    }

    /// The feature pages' index.
    pub fn features() -> String {
        address(&Route::Features {})
    }

    /// A feature's page (`backend::features`).
    pub fn feature(slug: &str) -> String {
        address(&Route::FeaturePage { slug: slug.to_owned() })
    }

    /// What's always there: Discover, the help centre and its articles,
    /// About, the policies. (The blog's posts and the feature pages are
    /// listed by the server, which has them: `blog`, `blog_post`,
    /// `features`, `feature`.)
    pub fn fixed() -> Vec<String> {
        let mut paths = vec![address(&Route::discover()), address(&Route::Docs {})];
        paths.extend(help_slugs().map(|slug| address(&Route::DocsArticle { slug: slug.to_owned() })));
        paths.extend([
            address(&Route::About {}),
            address(&Route::Support {}),
            address(&Route::Download {}),
            address(&Route::Privacy {}),
            address(&Route::Terms {}),
        ]);
        paths
    }
}

/// Latin Modern Math (GUST Font License), as pulldown-latex suggests: for
/// equations' MathML, until KaTeX (with fonts of its own) has set them.
const MATH_FONT: Asset = asset!("/assets/fonts/latinmodern-math.woff2");

#[component]
pub fn App() -> Element {
    components::use_site_url_provider();
    // Code blocks highlighted and diagrams drawn, on every page that has
    // rendered Markdown. Effects only run in the browser and the apps.
    use_effect(components::markdown::start_markdown);
    use_page_lang();
    rsx! {
        // Pages give their own description (`components::PageMeta`); one
        // here would be a second.
        document::Title { {TITLE} }
        // The iOS app: let the page run under the status bar and home
        // indicator, so the top bar can cover the status bar's strip
        // (`--safe-top` in base.css) instead of the page scrolling there.
        if cfg!(feature = "native") {
            document::Meta {
                name: "viewport",
                content: "width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, viewport-fit=cover",
            }
        }
        // The tab icon: the brand's ant, dark or light to suit the browser.
        document::Link { rel: "icon", r#type: "image/svg+xml", href: components::LOGO }
        for href in STYLESHEETS {
            document::Stylesheet { href: *href }
        }
        // Equations' font (see `markdown::math`), only fetched
        // once a page has one, and only if the system hasn't got it.
        document::Style {
            "@font-face {{ font-family: 'Latin Modern Math'; src: local('Latin Modern Math'), local('LatinModernMath-Regular'), url({MATH_FONT}) format('woff2'); font-display: swap; }}"
        }
        Session {}
        // The desktop app's other windows (the presenter view), above what's
        // only the main window's.
        {second_windows()}
    }
}

#[cfg(feature = "desktop")]
fn second_windows() -> Element {
    rsx! { native::window::SecondWindows {} }
}

#[cfg(not(feature = "desktop"))]
fn second_windows() -> Element {
    rsx! {}
}

/// `<html lang="en">`, which dx's page template leaves out: screen readers
/// pick their voice by it. Set once the page is live.
fn use_page_lang() {
    use_effect(|| {
        document::eval("document.documentElement.lang = 'en';");
    });
}

/// The router in the user's theme. In the native apps, everything under
/// here loads again after signing in or out (see `native::SessionEpoch`),
/// as the browser's redirect would make it, and waits until the server has
/// answered (`native::Gate`).
#[component]
fn Session() -> Element {
    #[cfg(feature = "native")]
    {
        // A window of the app's own making (the presenter view's) leaves
        // the main window's jobs to it: its place, being the one copy, the
        // version check, the window buttons. The same for the window's
        // whole life, so the hooks below don't change between renders.
        let second = native::in_second_window();
        native::use_api_proxy();
        #[cfg(feature = "desktop")]
        {
            if !second {
                // The router's history: one per tab (`native::tabs`).
                native::tabs::use_tabs_provider();
                native::window::use_remember_window();
                native::instance::use_handoff();
            }
            native::webview::use_desktop_page();
        }
        // Below whatever provides the history (the tabs, above), as the
        // router's.
        native::to_top::use_to_top_on_push();
        // File inputs open the system's picker (`native::page_files`).
        #[cfg(target_os = "ios")]
        native::page_files::use_ios_file_inputs();
        // `data-device` on the page, for one model's looks (the Duo's).
        #[cfg(target_os = "ios")]
        native::device::use_device_attribute();
        // The page fits above the keyboard (`native::keyboard`).
        #[cfg(target_os = "ios")]
        native::keyboard::use_fit_above_keyboard();
        // A dead page gets a new window (`native::page_process`).
        #[cfg(target_os = "ios")]
        native::page_process::use_reopen_when_page_dies();
        let epoch = native::use_session_epoch_provider();
        let app = keyed(rsx! { Themed { key: "{epoch}", Router::<Route> {} } });
        rsx! {
            if second {
                {app}
            } else {
                native::Gate { {app} }
            }
            // Links in what people wrote, and over every screen, the
            // gate's too, the window buttons.
            native::links::ServerLinks {}
            if !second {
                {window_controls()}
            }
        }
    }
    #[cfg(not(feature = "native"))]
    rsx! {
        Themed { Router::<Route> {} }
    }
}

/// The Linux app's window buttons (`native::chrome`); nothing elsewhere.
#[cfg(feature = "native")]
fn window_controls() -> Element {
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    return rsx! { native::chrome::WindowControls {} };
    #[cfg(not(all(feature = "desktop", target_os = "linux")))]
    rsx! {}
}

/// Wraps the app in the signed-in user's look (`models::theme`): its colors
/// and text size as a stylesheet, and light or dark as `data-color-scheme`,
/// which `base.css` pins the page to. Resolved during server rendering, so
/// the first paint is already right. It's shared as a `Signal<Appearance>`
/// context, so the account page restyles everything the moment a choice
/// is clicked.
#[component]
fn Themed(children: Element) -> Element {
    // If it can't be loaded, the default (follow the OS) is a fine fallback.
    let saved = use_server_future(|| async { api::account::appearance().await.unwrap_or_default() })?;
    let initial = saved.read().unwrap_or_default();
    let appearance = use_context_provider(|| Signal::new(initial));
    let current = appearance();

    // The iOS app's bars, menus and buttons are glass (glass.css).
    let platform = if cfg!(all(feature = "native", target_os = "ios")) { Some("ios") } else { None };

    rsx! {
        div { class: "app", "data-color-scheme": current.scheme.slug(), "data-platform": platform,
            // Our own constants (`theme::tests::colors_are_plain_values`),
            // and a style element's text mustn't be escaped.
            style { dangerous_inner_html: current.css() }
            {children}
        }
    }
}

/// The look picked on the account page; set it to restyle the whole app.
pub fn use_appearance() -> Signal<Appearance> {
    use_context()
}

/// Waits `ms` milliseconds, for polling. Only the browser ever wakes up:
/// on the server (where effects and futures don't outlive the render) it
/// never finishes.
async fn sleep(ms: u32) {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    gloo_timers::future::TimeoutFuture::new(ms).await;
    // The native apps poll like the browser does.
    #[cfg(feature = "native")]
    tokio::time::sleep(std::time::Duration::from_millis(ms.into())).await;
    #[cfg(not(any(all(feature = "web", target_arch = "wasm32"), feature = "native")))]
    {
        let _ = ms;
        std::future::pending::<()>().await;
    }
}

/// Makes `node`'s `key` count, so a new key starts it over (fresh hooks,
/// fresh signals). Dioxus only compares keys between the nodes of a list or
/// of a `{…}` child: on a component's root (a `match` arm) or as a plain
/// child in a template, `key` is ignored, and the old component is kept
/// and handed the new props. Wrap the keyed node:
/// `keyed(rsx! { View { key: "{id}", … } })`, or `{keyed(…)}` in a template.
fn keyed(node: Element) -> Element {
    rsx! { {node} }
}

/// What a server function's error says, for showing under a form. One
/// that never got an answer (the server restarting, the device offline)
/// says so, not what the HTTP client said.
fn error_text(err: &HttpError) -> String {
    match err.message.as_deref() {
        Some(message) if never_answered(message) => UNREACHABLE.to_owned(),
        Some(message) => message.to_owned(),
        None => err.status.to_string(),
    }
}

/// `error_text` for a request that never got an answer, in the server's
/// lower case, as it follows "Couldn't …: ".
const UNREACHABLE: &str = "couldn't reach SandHouse; check that you're online and try again";

/// Whether `message` is how Dioxus words a request that never got an
/// answer. It hands the client those as a 500 whose message is the
/// `RequestError` itself, so its wording is all there is to go on.
fn never_answered(message: &str) -> bool {
    ["error sending request", "error timing out", "error upgrading connection"]
        .iter()
        .any(|start| message.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::{Route, UNREACHABLE, board_place, error_text, item_route};
    use dioxus::fullstack::{HttpError, RequestError, http::StatusCode};
    use models::item::{ItemKind, ItemRef, LinkTarget};
    use uuid::Uuid;

    #[test]
    fn an_items_page_names_the_item_and_its_link_comes_back_to_it() {
        let (id, thing) = (Uuid::from_u128(1), Uuid::from_u128(2));
        for kind in [ItemKind::Page, ItemKind::Diagram, ItemKind::Slides, ItemKind::Deck, ItemKind::Latex] {
            let target = LinkTarget {
                item: ItemRef::new(kind, thing),
                board_id: id,
                space_id: Uuid::from_u128(3),
                title: String::new(),
                number: None,
                public: true,
                board_name: None,
            };
            // Where a shared link goes inside the board names it again.
            assert_eq!(item_route(&target, false).item(), Some(target.item), "{kind:?}");
        }
        let deck = ItemRef::new(ItemKind::Deck, thing);
        assert_eq!(Route::DeckStudy { id, deck: thing, mode: "all".into() }.item(), Some(deck));
        assert_eq!(Route::QuizPage { id, deck: thing, quiz: Uuid::from_u128(4) }.item(), Some(deck));
        let page = ItemRef::new(ItemKind::Page, thing);
        assert_eq!(Route::WikiReader { id, page: thing }.item(), Some(page));
        assert_eq!(Route::History { id, page: thing }.item(), Some(page));
        // The rest of the board isn't one.
        assert_eq!(Route::BoardPage { id }.item(), None);
        assert_eq!(Route::WorkItemPage { id, number: 4 }.item(), None);
        assert_eq!(Route::SketchPage { id, sketch: thing }.item(), None);
        assert_eq!(Route::Trash { id }.item(), None);
    }

    #[test]
    fn requests_that_never_got_an_answer_say_so() {
        // As the client turns a `RequestError` into the `HttpError` a
        // server function returns.
        let lost = |err: RequestError| HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
        let sending = RequestError::Request("error sending request for url (https://sandhouse.app/api/x)".into());
        assert_eq!(error_text(&lost(sending)), UNREACHABLE);
        assert_eq!(error_text(&lost(RequestError::Timeout("deadline".into()))), UNREACHABLE);
        assert_eq!(error_text(&lost(RequestError::Connect("refused".into()))), UNREACHABLE);

        // The server's own answers come through as they are.
        let refused = HttpError::new(StatusCode::FORBIDDEN, "the owner stays the owner");
        assert_eq!(error_text(&refused), "the owner stays the owner");
    }

    #[test]
    fn only_pages_inside_the_board_are_places() {
        let board = Uuid::new_v4();
        let other = Uuid::new_v4();
        let channel = format!("/boards/{board}/c/{}", Uuid::new_v4());
        assert_eq!(board_place(board, &channel), Some(channel.clone()));
        let page = format!("/boards/{board}/pages/{}", Uuid::new_v4());
        assert_eq!(board_place(board, &page), Some(page));

        // The overview, as the router writes it (with the slash) however
        // it's sent.
        let overview = format!("/boards/{board}/");
        assert_eq!(board_place(board, &format!("/boards/{board}")), Some(overview.clone()));
        assert_eq!(board_place(board, &overview), Some(overview));

        // Settings and the like aren't places.
        assert_eq!(board_place(board, &format!("/boards/{board}/settings?tab=")), None);
        assert_eq!(board_place(board, &format!("/boards/{board}/trash")), None);
        // Another board's, pages outside boards, and other sites never are.
        assert_eq!(board_place(other, &channel), None);
        assert_eq!(board_place(board, "/discover"), None);
        assert_eq!(board_place(board, "https://evil.example/boards"), None);
        assert_eq!(board_place(board, &format!("//evil.example/boards/{board}/c/{board}")), None);
    }
}
