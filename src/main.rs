//! ant — entry point for every build. The code is in the workspace's
//! crates (crates/*); this puts them together.
//!
//! Server: axum via `dioxus::serve`, which renders pages, serves the wasm
//! bundle and assets, and mounts the server functions (`api`); our own
//! routes and state are added by `backend::router`, plus the few routes
//! that need the UI's router too (`site`). It binds `IP`:`PORT` (set by
//! `dx`, or the environment in production). In dev it sits behind nginx
//! (see build/dev) and trusts the proxy for rate limiting.
//!
//! Web: hydrates the server-rendered page.
//!
//! The native apps (`mobile` for iOS, `desktop` for macOS, Windows and
//! Linux): the same UI in a native window, with server functions going to
//! a remote server (see `ui::native`).

// The iOS app launches `scenes::Windows`, which renders it.
#[cfg(not(all(feature = "mobile", not(any(feature = "server", feature = "desktop")))))]
use ui::App;

#[cfg(feature = "server")]
mod site;

#[cfg(feature = "server")]
fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "ant=debug,tower_http=debug,info,loro_internal=warn".into()),
        )
        .init();

    dioxus::serve(|| async move {
        let site = backend::state::Site {
            board_place: ui::board_place,
            wiki_page: ui::wiki_page_path,
            public_wiki_page: ui::public_paths::wiki_page,
            item: ui::item_path,
        };
        let state = backend::state(site).await?;
        let app = dioxus::server::router(App).merge(site::router(state.clone()));
        Ok(backend::router(app, state))
    });
}

#[cfg(not(feature = "server"))]
fn main() {
    // Started by an assistant on this computer as its MCP server: no
    // window, just the relay to the server (ui::native::agents).
    #[cfg(feature = "desktop")]
    if let Some(code) = ui::native::agents::run_from_args() {
        std::process::exit(code);
    }
    // One copy of the desktop app at a time: a second launch brings the
    // first one's window forward and quits (ui::native::instance).
    #[cfg(feature = "desktop")]
    if !ui::native::instance::claim() {
        return;
    }
    // The iOS and macOS apps talk to a remote server (see ui::native).
    #[cfg(feature = "native")]
    ui::native::init();
    // The desktop window opens where it was left (ui::native::window).
    #[cfg(feature = "desktop")]
    dioxus::LaunchBuilder::new().with_cfg(ui::native::window::config()).launch(App);
    // The iOS app opens its own window, and again when iOS drops it
    // (ui::native::scenes).
    #[cfg(all(feature = "mobile", not(feature = "desktop")))]
    dioxus::LaunchBuilder::new().with_cfg(ui::native::scenes::config()).launch(ui::native::scenes::Windows);
    #[cfg(not(any(feature = "desktop", feature = "mobile")))]
    dioxus::launch(App);
}
