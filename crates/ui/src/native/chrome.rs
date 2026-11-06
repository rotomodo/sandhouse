//! The Linux app's title bar, which is the app's own top bar. On Wayland,
//! tao would give the window a GTK header bar of its own (just the title and
//! fixed buttons, over the app's top bar) and Dioxus a Window / Edit menu
//! under it. So the window has no decorations (`window::config`), and here:
//!
//! - dragging the top bar (anywhere but its buttons and links) or the rail's
//!   corner moves the window, and so does the empty page on screens with
//!   no bar (sign-in, the gate's); double-clicking maximizes it;
//! - the window buttons sit in the top right corner (`.window-controls`
//!   in native.css, which also keeps the bars clear of them), the ones the
//!   desktop asks for (GTK's `gtk-decoration-layout`: GNOME's is just
//!   close), in its order;
//! - tao itself lets the window be resized from its edges.

use std::sync::OnceLock;

use dioxus::desktop::{
    WindowEvent,
    tao::{event::Event, window::Window},
    use_wry_event_handler, window,
};
use dioxus::prelude::*;
use gtk::prelude::GtkSettingsExt;

use crate::components::icon::Icon;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

/// GTK's own default, for a desktop that doesn't say.
const DEFAULT_LAYOUT: &str = "menu:minimize,maximize,close";

static BUTTONS: OnceLock<Vec<Button>> = OnceLock::new();

/// Notes which buttons the desktop wants. Called as the window is made: on
/// GTK's thread, once GTK is up.
pub fn read_layout(_window: &Window) {
    let layout = gtk::Settings::default().and_then(|settings| settings.gtk_decoration_layout());
    let _ = BUTTONS.set(buttons(layout.as_deref().unwrap_or(DEFAULT_LAYOUT)));
}

/// The window buttons in a GTK layout ("icon,menu:minimize,close"), in its
/// order. Both sides go on the right: the rail's corner has the left.
fn buttons(layout: &str) -> Vec<Button> {
    layout
        .split([':', ','])
        .filter_map(|name| match name.trim() {
            "minimize" => Some(Button::Minimize),
            "maximize" => Some(Button::Maximize),
            "close" => Some(Button::Close),
            _ => None,
        })
        .collect()
}

/// Moving the window from the page. Drags start on mousedown, so the
/// compositor gets the press it's moving with.
const DRAG_JS: &str = r#"
if (!window.__sandhouseDrag) {
  window.__sandhouseDrag = true;
  const bars = ".topbar, .topbar-board, .screenbar, .rail-corner, .dm-thread-head";
  const page = "html, body, .app, .auth, .native-gate";
  const controls = "a, button, input, textarea, select, label, summary, [role], [contenteditable], [tabindex]";
  document.addEventListener("mousedown", (event) => {
    const target = event.target;
    if (event.button !== 0 || !(target instanceof Element)) return;
    const onBar = target.closest(bars) && !target.closest(controls);
    // The empty page, on screens without a bar (sign-in, the gate's).
    const onPage = target.matches(page) && !document.querySelector(bars);
    if (!onBar && !onPage) return;
    event.preventDefault();
    dioxus.send(event.detail === 2 ? "maximize" : "drag");
  });
}
"#;

#[component]
pub fn WindowControls() -> Element {
    let desktop = window();
    let mut maximized = use_signal(|| desktop.window.is_maximized());

    let on_event = desktop.clone();
    use_wry_event_handler(move |event, _| {
        if let Event::WindowEvent { window_id, event: WindowEvent::Resized(_), .. } = event
            && *window_id == on_event.window.id()
        {
            let now = on_event.window.is_maximized();
            if *maximized.peek() != now {
                maximized.set(now);
            }
        }
    });

    let on_page = desktop.clone();
    use_future(move || {
        let desktop = on_page.clone();
        async move {
            let mut page = document::eval(DRAG_JS);
            while let Ok(what) = page.recv::<String>().await {
                match what.as_str() {
                    "drag" => desktop.drag(),
                    "maximize" => desktop.toggle_maximized(),
                    _ => {}
                }
            }
        }
    });

    let buttons = BUTTONS.get().cloned().unwrap_or_else(|| buttons(DEFAULT_LAYOUT));
    if buttons.is_empty() {
        return rsx! {};
    }
    let count = buttons.len();
    rsx! {
        div { class: "window-controls", "data-buttons": count,
            for button in buttons {
                WindowButton { button, maximized: maximized() }
            }
        }
    }
}

#[component]
fn WindowButton(button: Button, maximized: bool) -> Element {
    let (label, paths): (&str, &'static [&'static str]) = match button {
        Button::Minimize => ("Minimize", &["M6 10h8"]),
        Button::Maximize if maximized => ("Restore", &["M6 8h6v6H6Z", "M8 8V6h6v6h-2"]),
        Button::Maximize => ("Maximize", &["M6 6h8v8H6Z"]),
        Button::Close => ("Close", &["M6.5 6.5l7 7", "M13.5 6.5l-7 7"]),
    };
    let onclick = move |_| {
        let desktop = window();
        match button {
            Button::Minimize => desktop.window.set_minimized(true),
            Button::Maximize => desktop.toggle_maximized(),
            Button::Close => {
                // Closing from here skips the close event that would save it.
                super::window::save_now();
                super::window::close_others();
                desktop.close();
            }
        }
    };
    rsx! {
        button {
            class: if button == Button::Close { "window-button window-button-close" } else { "window-button" },
            r#type: "button",
            title: label,
            "aria-label": label,
            onclick,
            Icon { paths, size: 16 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Button::*, buttons};

    #[test]
    fn reads_gtk_layouts() {
        assert_eq!(buttons("appmenu:close"), vec![Close]);
        assert_eq!(buttons("menu:minimize,maximize,close"), vec![Minimize, Maximize, Close]);
        assert_eq!(buttons("close,minimize,maximize:icon"), vec![Close, Minimize, Maximize]);
        assert_eq!(buttons("icon:"), vec![]);
    }
}
