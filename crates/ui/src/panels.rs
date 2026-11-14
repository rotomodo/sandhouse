//! The side panel on wide screens: the top bar's Messages and Inbox open in
//! it, on the right, over whatever page you're on, instead of taking you to
//! their pages (which narrower screens still go to). It closes on the ×, on
//! Esc anywhere, and when you go to another page.
//!
//! The shell also keeps what the top bar's dots are for (`Panels::counts`),
//! checking again whenever the gateway says they've changed, so the buttons
//! and what's opened in the panel agree: reading the inbox clears its dot
//! straight away.

use dioxus::prelude::*;

use uuid::Uuid;

use crate::{
    Route,
    components::icon::{self, Icon},
    gateway::use_topic,
    pages::{InboxFeedView, MessagesPanel},
};
use models::{conversation::InboxCounts, gateway::Topic};

/// How often the dots check for news while the gateway isn't saying, in
/// milliseconds.
const COUNTS_POLL_MS: u32 = 30_000;

/// What the panel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Panel {
    Messages,
    Inbox,
}

#[derive(Clone, Copy)]
pub(crate) struct Panels {
    pub open: Signal<Option<Panel>>,
    /// The latest counts: what came with the page, then the shell's
    /// checks. `None` when signed out.
    pub counts: Signal<Option<InboxCounts>>,
}

impl Panels {
    pub fn toggle(self, panel: Panel) {
        let mut open = self.open;
        let now = *open.peek();
        open.set(if now == Some(panel) { None } else { Some(panel) });
    }

    pub fn close(self) {
        let mut open = self.open;
        if open.peek().is_some() {
            open.set(None);
        }
    }

    /// Checks the counts again now, after something that changes them.
    pub fn refresh_counts(self) {
        let mut counts = self.counts;
        spawn(async move {
            if let Ok(Some(fresh)) = api::conversations::inbox_counts().await {
                counts.set(Some(fresh));
            }
        });
    }

    /// The inbox has been read: its dot goes, unless a channel's still
    /// busy, which the fresh counts say.
    pub fn inbox_read(self) {
        let mut counts = self.counts;
        if let Some(counts) = counts.write().as_mut() {
            counts.inbox = 0;
        }
        self.refresh_counts();
    }
}

/// Outside the shell (signing in, `/welcome`) there's no panel.
pub(crate) fn use_panels() -> Option<Panels> {
    try_use_context()
}

/// Provides `Panels`, starting from `counts` (loaded with the page, or
/// kept from before if `stale`, and then fetched at once), and keeps the
/// counts fresh for `me`, who's signed in. Called by the shell.
pub(crate) fn provide_panels(counts: Option<InboxCounts>, stale: bool, me: Option<Uuid>) -> Panels {
    let panels = use_context_provider(|| Panels { open: Signal::new(None), counts: Signal::new(counts) });
    let news = use_topic(me.map(Topic::Inbox));
    use_future(move || async move {
        let mut now = stale;
        loop {
            if !std::mem::take(&mut now) {
                news.changed(COUNTS_POLL_MS).await;
            }
            if let Ok(Some(fresh)) = api::conversations::inbox_counts().await {
                let mut counts = panels.counts;
                if *counts.peek() != Some(fresh) {
                    counts.set(Some(fresh));
                }
            }
        }
    });
    // The apps' icon shows the same total (on Apple platforms).
    #[cfg(feature = "native")]
    use_effect(move || {
        let total = (panels.counts)().map_or(0, |counts| counts.inbox + counts.messages());
        crate::native::notify::set_badge(total);
    });
    panels
}

/// The panel itself, when one's open. Rendered once, by the shell.
#[component]
pub(crate) fn PanelHost() -> Element {
    let Some(panels) = use_panels() else {
        return rsx! {};
    };
    let route = use_route::<Route>();
    // Going somewhere closes it: a row in it was clicked, or a link
    // elsewhere.
    use_effect(use_reactive!(|route| {
        let _ = route;
        panels.close();
    }));
    // So does Esc, wherever focus is (often still on the top bar's
    // button), unless it's closing a menu first.
    use_future(move || async move {
        let mut keys = document::eval(
            "document.addEventListener('keydown', (event) => {
                if (event.key === 'Escape' && !document.querySelector(':popover-open')) dioxus.send(true);
            });",
        );
        while keys.recv::<bool>().await.is_ok() {
            panels.close();
        }
    });

    let Some(panel) = panels.open.cloned() else {
        return rsx! {};
    };
    let (title, page, page_label) = match panel {
        Panel::Messages => ("Messages", Route::Inbox {}, "Open Messages"),
        Panel::Inbox => ("Inbox", Route::InboxPage {}, "Open the inbox"),
    };

    rsx! {
        aside {
            class: "side-panel",
            "aria-label": title,
            tabindex: "-1",
            onmounted: move |event| async move {
                let _ = event.set_focus(true).await;
            },
            header { class: "side-panel-head",
                h2 { "{title}" }
                Link { class: "side-panel-page", to: page, title: page_label, "aria-label": page_label,
                    Icon { paths: icon::LINK_OUT, size: 16 }
                }
                button {
                    class: "side-panel-close",
                    r#type: "button",
                    title: "Close",
                    "aria-label": "Close",
                    onclick: move |_| panels.close(),
                    Icon { paths: icon::CLOSE, size: 16 }
                }
            }
            div { class: "side-panel-body",
                match panel {
                    Panel::Messages => rsx! { MessagesPanel {} },
                    Panel::Inbox => rsx! { InboxFeedView { compact: true } },
                }
            }
        }
    }
}
