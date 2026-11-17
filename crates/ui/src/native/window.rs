//! The desktop window opens where it was left: its size, its place on the
//! screen and whether it was maximized, kept in `window.json` in the app's
//! data folder (`~/.local/share/sandhouse` on Linux, `Application
//! Support/sandhouse` on the Mac, `%LOCALAPPDATA%\sandhouse` on Windows).
//! The first time, it opens at a size that fits the app. Debug builds also
//! get dx's own window memory, which runs after ours.
//!
//! No menu bar inside the window (Dioxus would add Window and Edit), and on
//! Linux no title bar either: the app's top bar is that (`native::chrome`).
//! The Mac keeps Dioxus's menu: it's the system's menu bar, which has Quit,
//! Copy and Paste.
//!
//! On the Mac, closing the window (its button, Cmd+W) hides it and the app
//! keeps running, as Mac apps do, so notifications still come; clicking
//! the Dock icon brings it back, and Cmd+Q quits. Elsewhere closing quits.
//!
//! A page can open another of the app's pages in a window of its own
//! (`open_window`: the slides' presenter view), where a browser would use
//! `window.open`, which the web views don't do. That window is the app
//! again, on that page, but leaves what's the main window's to it
//! (`in_second_window`): its place, the version check, notifications.
//! Dioxus draws it from the main window's components (`SecondWindows`, in
//! `ui::App`, above what only the main window has, like the tabs).

use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::{Rc, Weak},
    time::Duration,
};

use dioxus::desktop::WindowCloseBehaviour;
use dioxus::desktop::{
    Config, DesktopService, LogicalSize, Window as AppWindow, WindowBuilder, WindowConfig, WindowEvent,
    tao::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::Event,
        window::Window,
    },
    use_wry_event_handler, window,
};
use dioxus::history::{History, MemoryHistory};
#[cfg(target_os = "macos")]
use dioxus::logger::tracing;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Route;

/// Where and how big the window was, in the screen's own pixels. When it's
/// maximized, the size and place are from before, so un-maximizing after
/// a restart goes back to them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Placement {
    /// The top left corner, `[x, y]`. None on Wayland, where a window
    /// can't see (or choose) where it is.
    position: Option<[i32; 2]>,
    width: u32,
    height: u32,
    maximized: bool,
}

/// The desktop app's launch settings: the window, then put back where it was.
pub fn config() -> Config {
    let window = WindowBuilder::new()
        .with_title("SandHouse")
        .with_inner_size(LogicalSize::new(1280.0, 840.0))
        .with_min_inner_size(LogicalSize::new(360.0, 480.0));
    #[cfg(target_os = "linux")]
    let window = window.with_decorations(false);
    let config = common(window);
    #[cfg(not(target_os = "macos"))]
    let config = config.with_menu(None::<dioxus::desktop::muda::Menu>);
    #[cfg(target_os = "macos")]
    let config = config.with_close_behaviour(WindowCloseBehaviour::WindowHides);
    let config = config.with_on_window(|window, _| {
        restore(&window);
        #[cfg(target_os = "linux")]
        super::chrome::read_layout(&window);
    });
    Config::new().with_window_config(config)
}

/// What every window of the app gets: the page's color from last time, so
/// it doesn't flash white before it's drawn (`native::webview`), the drop
/// handling and the navigation guard.
fn common(window: WindowBuilder) -> WindowConfig {
    let background = super::webview::background();
    let window = match background {
        Some(color) => window.with_background_color(color),
        None => window,
    };
    let config = WindowConfig::new().with_window(window);
    let config = match background {
        Some(color) => config.with_background_color(color),
        None => config,
    };
    // On Windows, wry's drop handler replaces the web view's own, which
    // stops the page's drag and drop (cards, the page tree, spaces). Off,
    // the page reads dropped files itself (`native::webview::dropped_files`).
    #[cfg(target_os = "windows")]
    let config = config.with_disable_drag_drop_handler(true);
    // Dioxus lets through what isn't the app or a web link. A file dropped
    // on the page would open in its place with no way back (the page
    // stops that too, in `native::webview`); nothing else uses `file:`.
    config.with_navigation_handler(|url| !url.starts_with("file:"))
}

/// Marks the app in a window `open_window` made.
#[derive(Clone, Copy)]
struct SecondWindow;

/// Whether this is a window `open_window` made, rather than the app's own.
/// The same for as long as the window's open, so it may decide which hooks
/// run.
pub fn in_second_window() -> bool {
    try_consume_context::<SecondWindow>().is_some()
}

thread_local! {
    /// The windows `open_window` made, by name, while they're open.
    static OPENED: RefCell<HashMap<String, Weak<DesktopService>>> = RefCell::new(HashMap::new());
}

/// A window `open_window` asked for.
#[derive(Clone, PartialEq)]
struct Opened {
    name: String,
    path: String,
    width: f64,
    height: f64,
}

/// The windows `open_window` asked for, drawn by `SecondWindows`.
static WINDOWS: GlobalSignal<Vec<Opened>> = Signal::global(Vec::new);

/// Opens `route` in a window of its own, `width` by `height`: the app
/// again, on that page. `name` says which window, as `window.open`'s does:
/// while one of that name is open, it's brought forward instead.
pub(crate) fn open_window(name: String, route: Route, width: f64, height: f64) {
    let open = OPENED.with(|opened| opened.borrow().get(&name).and_then(Weak::upgrade));
    if let Some(open) = open {
        open.window.set_visible(true);
        open.window.set_minimized(false);
        open.window.set_focus();
        return;
    }
    let mut windows = WINDOWS.write();
    if !windows.iter().any(|opened| opened.name == name) {
        windows.push(Opened { name, path: route.to_string(), width, height });
    }
}

/// The windows `open_window` opened, each the app in a native window of its
/// own. In the main window's `App`, above what's only the main window's
/// (its tabs), which a second window would otherwise find too.
#[component]
pub fn SecondWindows() -> Element {
    if in_second_window() {
        return rsx! {};
    }
    rsx! {
        for opened in WINDOWS() {
            AppWindow {
                key: "{opened.name}",
                config: second_window(opened.width, opened.height),
                onclose: {
                    let name = opened.name.clone();
                    move |_| WINDOWS.write().retain(|other| other.name != name)
                },
                SecondWindowApp { name: opened.name.clone(), path: opened.path.clone() }
            }
        }
    }
}

/// A second window's settings, `width` by `height`.
fn second_window(width: f64, height: f64) -> WindowConfig {
    // With its own title bar everywhere (on Linux, the GTK one): the app's
    // window buttons are the main window's.
    let window = WindowBuilder::new()
        .with_title("SandHouse")
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(360.0, 320.0));
    // No menu of its own; on the Mac, the app's stays in the menu bar.
    common(window).with_menu(None::<dioxus::desktop::muda::Menu>)
}

/// Closes the windows `open_window` made, with the main window they belong
/// to: left open, the app would run on without it, and launching it again
/// would find nothing to bring forward (`native::instance`). Not on the
/// Mac, where closing the main window only hides it.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn close_others() {
    let open: Vec<_> =
        OPENED.with(|opened| opened.borrow_mut().drain().filter_map(|(_, window)| window.upgrade()).collect());
    for window in open {
        window.close();
    }
}

/// The app in a window of `open_window`'s, `name`, starting on `path`.
#[component]
fn SecondWindowApp(name: String, path: String) -> Element {
    use_hook(|| {
        provide_context(SecondWindow);
        let history: Rc<dyn History> = Rc::new(MemoryHistory::with_initial_path(path));
        provide_context(history);
        // This window's own, from `AppWindow`, for bringing it forward.
        let opened = window();
        OPENED.with(|windows| {
            let mut windows = windows.borrow_mut();
            windows.retain(|_, window| window.strong_count() > 0);
            windows.insert(name, Rc::downgrade(&opened));
        });
    });
    rsx! {
        crate::App {}
    }
}

/// Runs as the window is made, before it's shown (on Linux, just after).
fn restore(window: &Window) {
    let Some(saved) = load() else { return };
    window.set_inner_size(PhysicalSize::new(saved.width, saved.height));
    // Only onto a screen that's still there: one unplugged since would
    // leave the window out of sight.
    if let Some([x, y]) = saved.position {
        let (title_x, title_y) = (x.saturating_add(60), y.saturating_add(16));
        let on_screen = window.available_monitors().any(|monitor| {
            let (at, size) = (monitor.position(), monitor.size());
            (at.x..at.x.saturating_add(size.width as i32)).contains(&title_x)
                && (at.y..at.y.saturating_add(size.height as i32)).contains(&title_y)
        });
        if on_screen {
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }
    if saved.maximized {
        window.set_maximized(true);
    }
}

/// Keeps `window.json` up to date as the window moves and resizes: noted on
/// each change, written at most once a second, and at once on closing.
pub fn use_remember_window() {
    let desktop = window();
    let state = use_hook(|| Rc::new(RefCell::new(Memory { latest: load(), saved: load() })));
    use_context_provider(|| Remembered(state.clone()));

    let on_event = state.clone();
    use_wry_event_handler(move |event, _| {
        let event = match event {
            Event::WindowEvent { window_id, event, .. } if *window_id == desktop.window.id() => event,
            // Quitting (Cmd+Q, with the window maybe only hidden).
            Event::LoopDestroyed => return on_event.borrow_mut().flush(),
            // The Dock icon, clicked with the window hidden (closed).
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } => {
                desktop.window.set_visible(true);
                desktop.window.set_minimized(false);
                desktop.window.set_focus();
                return;
            }
            _ => return,
        };
        let mut memory = on_event.borrow_mut();
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if let Some(now) = placement(&desktop.window, memory.latest) {
                    memory.latest = Some(now);
                }
            }
            WindowEvent::CloseRequested => {
                memory.flush();
                // On the Mac the window only hides, and its others stay.
                #[cfg(not(target_os = "macos"))]
                close_others();
            }
            WindowEvent::Destroyed => memory.flush(),
            _ => {}
        }
    });

    use_future(move || {
        let state = state.clone();
        async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                state.borrow_mut().flush();
            }
        }
    });
}

#[derive(Clone)]
struct Remembered(Rc<RefCell<Memory>>);

/// Writes the window's place now, for closing it from the page
/// (`native::chrome`), which skips the close event.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn save_now() {
    if let Some(Remembered(memory)) = try_consume_context::<Remembered>() {
        memory.borrow_mut().flush();
    }
}

struct Memory {
    /// Where the window is now.
    latest: Option<Placement>,
    /// What's in the file.
    saved: Option<Placement>,
}

impl Memory {
    fn flush(&mut self) {
        let Some(latest) = self.latest else { return };
        if self.saved == Some(latest) {
            return;
        }
        match save(&latest) {
            Ok(()) => self.saved = Some(latest),
            Err(err) => tracing::warn!("saving the window's place: {err}"),
        }
    }
}

/// The window's placement now. Maximized, it keeps the size and place from
/// before; minimized, nothing changes.
fn placement(window: &Window, before: Option<Placement>) -> Option<Placement> {
    if window.is_minimized() {
        return None;
    }
    if window.is_maximized() {
        return before.map(|before| Placement { maximized: true, ..before });
    }
    let position = window.outer_position().ok().map(|at| [at.x, at.y]);
    let size = window.inner_size();
    Some(Placement { position, width: size.width, height: size.height, maximized: false })
}

fn path() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse").join("window.json"))
}

fn load() -> Option<Placement> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let placement: Placement = serde_json::from_str(&text).ok()?;
    // A window too small to use (or a broken file) isn't worth restoring.
    (placement.width >= 200 && placement.height >= 200).then_some(placement)
}

fn save(placement: &Placement) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("no data folder"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string(placement).map_err(std::io::Error::other)?)
}
