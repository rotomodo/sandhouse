//! `/boards/<id>/presentations/<presentation>/present`: presenting, over
//! the whole window (and the whole screen once asked for). `view` picks
//! what for:
//!
//! - nothing: the slides, for the room. Arrow keys, Space, Page Up/Down,
//!   Home and End move; a click goes on; Esc goes back to the editor. The
//!   controls show while the mouse moves.
//! - `presenter`: for you, usually in a window of its own: the slide, the
//!   next one, your notes and a timer.
//! - `follow`: someone else's live presentation, on whatever slide they're
//!   on (`live.rs`). You can look back and forth, then catch up.
//!
//! The presenter view and the room's window keep to the same slide through
//! a `BroadcastChannel` named after the presentation, so either can drive.
//! Presenting live (`live.rs`) goes from whichever window turned it on; a
//! move in the other reaches it through the channel.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    live::{FollowStatus, LiveCmd, LiveStatus, use_following, use_presenting},
    view::SlideView,
};
use crate::{
    Route,
    components::{
        Loading, Markdown,
        icon::{self, Icon},
        item_links::use_slides_links,
    },
    device_docs::{use_device_docs, use_doc},
    keyed, sleep,
};
use models::slides::{PRESENTATION, PresentationFile, SlideDoc};

/// How long the controls stay after the mouse stops, in milliseconds.
const CONTROLS_MS: i64 = 2_500;

/// Asks for the whole screen. Only works in a click or key handler, while
/// the browser still counts it as the person's doing.
pub(super) fn enter_fullscreen() {
    document::eval("document.documentElement.requestFullscreen?.().catch(() => {});");
}

fn leave_fullscreen() {
    document::eval("if (document.fullscreenElement) document.exitFullscreen().catch(() => {});");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Audience,
    Presenter,
    Follow,
}

impl Mode {
    fn of(view: &str) -> Mode {
        match view {
            "presenter" => Mode::Presenter,
            "follow" => Mode::Follow,
            _ => Mode::Audience,
        }
    }
}

#[component]
pub fn PresentPage(id: Uuid, presentation: Uuid, view: String, slide: String) -> Element {
    let found = use_doc::<PresentationFile>(id, presentation, &PRESENTATION);
    let back = Route::PresentationPage { id, presentation };
    match found {
        None => rsx! { div { class: "sl-stage", Loading {} } },
        Some(Err((_, err))) => rsx! {
            div { class: "sl-stage",
                div { class: "sl-stage-note",
                    p { "Couldn't open this presentation: {err}" }
                    Link { class: "button button-ghost button-small", to: back, "Back" }
                }
            }
        },
        Some(Ok((_, found))) => {
            let start = Uuid::parse_str(&slide).ok();
            let first = start.and_then(|start| found.doc.index_of(start)).unwrap_or(0);
            // Keyed, so switching views starts the stage over.
            keyed(
                rsx! { Stage { key: "{view}", board: id, presentation, title: found.title, mode: Mode::of(&view), first } },
            )
        }
    }
}

/// What every part of the stage works on.
#[derive(Clone, Copy, PartialEq)]
struct Show {
    board: Uuid,
    presentation: Uuid,
    /// The slides as they are on this device, changing as others change
    /// them.
    doc: Memo<SlideDoc>,
    index: Signal<usize>,
    /// A slide to go to once it's here (someone added it since).
    waiting: Signal<Option<Uuid>>,
    current: Memo<Option<Uuid>>,
    /// Following: looked away from the presenter's slide.
    detached: Signal<bool>,
}

impl Show {
    fn count(self) -> usize {
        self.doc.read().slides.len()
    }

    fn go(self, to: usize) {
        let mut index = self.index;
        let last = self.count().saturating_sub(1);
        let to = to.min(last);
        if *index.peek() != to {
            index.set(to);
        }
    }

    fn step(self, by: isize) {
        let at = *self.index.peek() as isize + by;
        self.go(at.max(0) as usize);
    }

    /// Goes to slide `id`, once it's here if it isn't yet (someone added
    /// it since).
    fn go_to(self, id: Uuid) {
        let mut waiting = self.waiting;
        match self.doc.peek().index_of(id) {
            Some(at) => {
                waiting.set(None);
                self.go(at);
            }
            None => waiting.set(Some(id)),
        }
    }
}

#[component]
fn Stage(board: Uuid, presentation: Uuid, title: String, mode: Mode, first: usize) -> Element {
    let id = presentation;
    let docs = use_device_docs();
    let doc = use_memo(move || docs.value::<PresentationFile>(board, id).map(|file| file.doc).unwrap_or_default());
    let index = use_signal(|| first);
    let current = use_memo(move || doc.read().slides.get(index()).map(|slide| slide.id));
    let waiting = use_signal(|| None);
    let show = Show { board, presentation: id, doc, index, waiting, current, detached: use_signal(|| false) };
    use_slides_links(board, id, false, Some(&doc.read()));
    // A slide gone to before it was here, once it is.
    use_effect(move || {
        let _ = doc.read();
        if let Some(slide) = *waiting.peek() {
            show.go_to(slide);
        }
    });

    let (live, live_status) = use_presenting(board, id, current);
    // The room's window and the presenter's stay together; following goes
    // by the presenter instead.
    use_window_sync(show, mode != Mode::Follow);
    use_effect(move || {
        if let Some(slide) = current() {
            live.send(LiveCmd::Go(slide));
        }
    });

    // Whether it's full screen, as the browser says (Esc leaves it without
    // telling the page otherwise).
    let mut fullscreen = use_signal(|| false);
    use_effect(move || {
        let mut eval = document::eval(
            "const say = () => dioxus.send(!!document.fullscreenElement);
             document.addEventListener('fullscreenchange', say);
             say();
             await new Promise(() => {});",
        );
        spawn(async move {
            while let Ok(on) = eval.recv::<bool>().await {
                fullscreen.set(on);
            }
        });
    });
    // Leaving takes the screen back.
    use_drop(leave_fullscreen);

    let mut shown = use_signal(|| true);
    let mut moved = use_signal(|| Utc::now().timestamp_millis());
    let mut hovering = use_signal(|| false);
    use_future(move || async move {
        loop {
            sleep(500).await;
            let idle = Utc::now().timestamp_millis() - *moved.peek() > CONTROLS_MS;
            if idle && !*hovering.peek() && *shown.peek() {
                shown.set(false);
            }
        }
    });

    let back = Route::PresentationPage { id: board, presentation: id };
    let on_key = {
        let back = back.clone();
        move |event: KeyboardEvent| {
            let by: Option<isize> = match event.key() {
                Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::PageDown) | Key::Named(NamedKey::Enter) => Some(1),
                Key::Character(c) if c == " " => Some(1),
                Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::PageUp) | Key::Named(NamedKey::Backspace) => Some(-1),
                Key::Named(NamedKey::Home) => Some(isize::MIN / 2),
                Key::Named(NamedKey::End) => Some(isize::MAX / 2),
                Key::Named(NamedKey::Escape) => {
                    navigator().push(back.clone());
                    None
                }
                _ => None,
            };
            if let Some(by) = by {
                event.prevent_default();
                if mode == Mode::Follow {
                    let mut detached = show.detached;
                    detached.set(true);
                }
                show.step(by);
            }
        }
    };

    let body = if show.count() == 0 {
        rsx! {
            div { class: "sl-stage-note",
                p { "This presentation has no slides yet." }
                Link { class: "button button-ghost button-small", to: back.clone(), "Back to the editor" }
            }
        }
    } else if mode == Mode::Presenter {
        rsx! { PresenterView { show, title: title.clone(), live, live_status, back: back.clone() } }
    } else {
        let slide = doc.read().slides.get(index()).cloned();
        let theme = doc.read().theme;
        rsx! {
            div {
                class: "sl-stage-frame",
                onclick: move |_| {
                    if mode == Mode::Follow {
                        let mut detached = show.detached;
                        detached.set(true);
                    }
                    show.step(1);
                },
                if let Some(slide) = slide {
                    SlideView { slide, theme }
                }
            }
            if mode == Mode::Follow {
                FollowBar { show, back: back.clone() }
            }
            div {
                class: if shown() { "sl-controls sl-controls-on" } else { "sl-controls" },
                onmouseenter: move |_| hovering.set(true),
                onmouseleave: move |_| hovering.set(false),
                Controls { show, mode, live, live_status, fullscreen, back: back.clone() }
            }
        }
    };

    rsx! {
        document::Title { "{title} · SandHouse" }
        div {
            class: if mode == Mode::Presenter { "sl-stage sl-stage-presenter" } else if shown() { "sl-stage" } else { "sl-stage sl-stage-idle" },
            tabindex: "0",
            onkeydown: on_key,
            onmousemove: move |_| {
                moved.set(Utc::now().timestamp_millis());
                if !*shown.peek() {
                    shown.set(true);
                }
            },
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
            },
            {body}
        }
    }
}

/// Keeps this window on the same slide as the presentation's others (the
/// presenter view and the room's): through a `BroadcastChannel` in the
/// browser, and in the desktop app, whose windows are web views of their
/// own, through `apps::SLIDES`.
#[cfg(feature = "native")]
fn use_window_sync(show: Show, on: bool) {
    // The slide another window last sent, so it isn't sent straight back.
    let mut heard = use_signal(|| None::<Uuid>);
    // Which window this is, to skip its own.
    let me = use_hook(rand::random::<u64>);
    let presentation = show.presentation;
    use_future(move || async move {
        if !on {
            return;
        }
        let mut slides = apps::SLIDES.subscribe();
        loop {
            match slides.recv().await {
                Ok(apps::Moved { presentation: of, slide, from }) if of == presentation && from != me => {
                    heard.set(Some(slide));
                    show.go_to(slide);
                }
                Ok(_) | Err(apps::RecvError::Lagged(_)) => {}
                Err(apps::RecvError::Closed) => return,
            }
        }
    });
    use_effect(move || {
        let Some(slide) = (show.current)() else { return };
        if !on || *heard.peek() == Some(slide) {
            return;
        }
        // Nobody listening is fine.
        let _ = apps::SLIDES.send(apps::Moved { presentation, slide, from: me });
    });
}

/// Moves between the app's windows (`use_window_sync`).
#[cfg(feature = "native")]
mod apps {
    use std::sync::LazyLock;

    pub use tokio::sync::broadcast::error::RecvError;
    use tokio::sync::broadcast::{self, Sender};
    use uuid::Uuid;

    #[derive(Clone, Copy)]
    pub struct Moved {
        pub presentation: Uuid,
        pub slide: Uuid,
        /// The window that moved.
        pub from: u64,
    }

    pub static SLIDES: LazyLock<Sender<Moved>> = LazyLock::new(|| broadcast::channel(16).0);
}

/// Keeps this window on the same slide as the presentation's others (the
/// presenter view and the room's), through a `BroadcastChannel`.
#[cfg(not(feature = "native"))]
fn use_window_sync(show: Show, on: bool) {
    // The slide another window last sent, so it isn't sent straight back.
    let mut heard = use_signal(|| None::<Uuid>);
    let mut channel = use_signal(|| None::<document::Eval>);
    let presentation = show.presentation;
    use_effect(move || {
        if !on {
            return;
        }
        // The channel's name comes first, then the slides to post.
        let mut eval = document::eval(
            "const channel = new BroadcastChannel('sl-' + await dioxus.recv());
             channel.onmessage = (event) => dioxus.send(event.data);
             while (true) channel.postMessage(await dioxus.recv());",
        );
        if eval.send(presentation.to_string()).is_err() {
            return;
        }
        channel.set(Some(eval));
        spawn(async move {
            while let Ok(id) = eval.recv::<String>().await {
                if let Ok(id) = Uuid::parse_str(&id) {
                    heard.set(Some(id));
                    show.go_to(id);
                }
            }
        });
    });
    use_effect(move || {
        let Some(slide) = (show.current)() else { return };
        if *heard.peek() == Some(slide) {
            return;
        }
        if let Some(channel) = *channel.peek() {
            let _ = channel.send(slide.to_string());
        }
    });
}

/// The bar along the bottom: back and forth, where you are, the screen,
/// the presenter view, presenting live, and out.
#[component]
fn Controls(
    show: Show,
    mode: Mode,
    live: Coroutine<LiveCmd>,
    live_status: Signal<LiveStatus>,
    fullscreen: Signal<bool>,
    back: Route,
) -> Element {
    let at = (show.index)() + 1;
    let count = show.count();
    let presenter = Route::PresentPage {
        id: show.board,
        presentation: show.presentation,
        view: "presenter".into(),
        slide: (show.current)().map(|id| id.to_string()).unwrap_or_default(),
    };
    rsx! {
        button { class: "sl-control", r#type: "button", title: "Previous slide", "aria-label": "Previous slide", disabled: at <= 1,
            onclick: move |event| {
                event.stop_propagation();
                show.step(-1);
            },
            Icon { paths: icon::CHEVRON_LEFT, size: 18 }
        }
        span { class: "sl-control-count", "{at} / {count}" }
        button { class: "sl-control", r#type: "button", title: "Next slide", "aria-label": "Next slide", disabled: at >= count,
            onclick: move |event| {
                event.stop_propagation();
                show.step(1);
            },
            Icon { paths: icon::CHEVRON_RIGHT, size: 18 }
        }
        span { class: "sl-control-gap" }
        if mode == Mode::Audience {
            LiveButton { live, status: live_status }
            // Not on a phone or tablet, which has the one window.
            if !cfg!(all(feature = "native", not(feature = "desktop"))) {
                button { class: "sl-control", r#type: "button", title: "Your notes, the next slide and a timer, in another window",
                    onclick: move |event| {
                        event.stop_propagation();
                        let opening = open_presenter(&presenter, show.presentation);
                        spawn(async move {
                            opening.await;
                        });
                    },
                    Icon { paths: icon::NOTES, size: 18 }
                    span { class: "sl-control-label", "Presenter view" }
                }
            }
        }
        button { class: "sl-control", r#type: "button",
            title: if fullscreen() { "Leave full screen" } else { "Full screen" },
            "aria-label": if fullscreen() { "Leave full screen" } else { "Full screen" },
            onclick: move |event| {
                event.stop_propagation();
                // Decided in the page, so asking for it stays in the click.
                document::eval(
                    "if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
                     else document.documentElement.requestFullscreen?.().catch(() => {});",
                );
            },
            Icon { paths: if fullscreen() { icon::SHRINK } else { icon::EXPAND }, size: 18 }
        }
        Link { class: "sl-control", to: back, title: "Stop presenting (Esc)", "aria-label": "Stop presenting",
            onclick: move |event: MouseEvent| event.stop_propagation(),
            Icon { paths: icon::CLOSE, size: 18 }
        }
    }
}

/// Opens `presenter` (the presenter view) in a window of its own, named for
/// the presentation so a second click brings it back rather than opening
/// another. The desktop app makes the window itself
/// (`native::window::open_window`): its web views don't open any.
///
/// Call it in the click, so the browser lets the window open: it's asked
/// for straight away, and the answer (false if the browser blocked it)
/// comes after.
pub(super) fn open_presenter(presenter: &Route, presentation: Uuid) -> impl Future<Output = bool> + use<> {
    let name = format!("sl-presenter-{presentation}");
    #[cfg(feature = "desktop")]
    {
        crate::native::window::open_window(name, presenter.clone(), 1200.0, 760.0);
        std::future::ready(true)
    }
    #[cfg(not(feature = "desktop"))]
    {
        let eval = document::eval(
            "const [path, name] = await dioxus.recv();
             return !!window.open(path, name, 'popup,width=1200,height=760');",
        );
        let sent = eval.send((presenter.to_string(), name)).is_ok();
        async move { sent && eval.join::<bool>().await.unwrap_or(false) }
    }
}

/// Turns presenting live on and off, and says how it's going.
#[component]
fn LiveButton(live: Coroutine<LiveCmd>, status: Signal<LiveStatus>) -> Element {
    let (label, on, title) = match &*status.read() {
        LiveStatus::Off => (
            "Present live".to_owned(),
            false,
            "Let everyone on the board follow along, on the slide you're on".to_owned(),
        ),
        LiveStatus::Connecting => ("Going live…".to_owned(), true, "Stop presenting live".to_owned()),
        LiveStatus::Live { following } => {
            let who = match following {
                0 => "nobody following yet".to_owned(),
                1 => "1 following".to_owned(),
                n => format!("{n} following"),
            };
            (format!("Live · {who}"), true, "Stop presenting live".to_owned())
        }
        LiveStatus::Stopped(why) => ("Present live".to_owned(), false, why.clone()),
    };
    let stopped = match &*status.read() {
        LiveStatus::Stopped(why) => Some(why.clone()),
        _ => None,
    };
    rsx! {
        if let Some(why) = stopped {
            span { class: "sl-control-note", role: "status", "{why}" }
        }
        button {
            class: if on { "sl-control sl-control-live" } else { "sl-control" },
            r#type: "button",
            title: "{title}",
            "aria-pressed": on,
            onclick: move |event| {
                event.stop_propagation();
                live.send(if on { LiveCmd::Stop } else { LiveCmd::Start });
            },
            Icon { paths: icon::LIVE, size: 18 }
            span { class: "sl-control-label", "{label}" }
        }
    }
}

/// Following: whose presentation it is, a way back to their slide after
/// looking around, and what to do once they've stopped.
#[component]
fn FollowBar(show: Show, back: Route) -> Element {
    let (status, theirs) = use_following(show.board, show.presentation);
    let mut detached = show.detached;
    // Their moves, unless you're looking elsewhere.
    use_effect(move || {
        if let Some(slide) = theirs()
            && !detached()
        {
            show.go_to(slide);
        }
    });
    let away = detached() && theirs().is_some() && theirs() != (show.current)();
    match status() {
        FollowStatus::Connecting => rsx! { div { class: "sl-follow", span { "Joining…" } } },
        FollowStatus::Live { presenter } => rsx! {
            div { class: "sl-follow",
                span { class: "sl-follow-live", Icon { paths: icon::LIVE, size: 14 } "Following {presenter.display_name()}" }
                if away {
                    button { class: "button button-primary button-small", r#type: "button",
                        onclick: move |event| {
                            event.stop_propagation();
                            detached.set(false);
                        },
                        "Back to {presenter.display_name()}'s slide"
                    }
                }
            }
        },
        FollowStatus::NotLive { ended } => rsx! {
            div { class: "sl-stage-note sl-stage-note-over",
                p { if ended { "The presentation has ended." } else { "Nobody's presenting this right now." } }
                Link { class: "button button-ghost button-small", to: back, "Open the presentation" }
            }
        },
        FollowStatus::Lost => rsx! {
            div { class: "sl-follow",
                span { "Lost the connection to the presentation. Reload to follow again." }
            }
        },
    }
}

/// For the presenter: this slide, the next, the notes and a timer.
#[component]
fn PresenterView(
    show: Show,
    title: String,
    live: Coroutine<LiveCmd>,
    live_status: Signal<LiveStatus>,
    back: Route,
) -> Element {
    let at = (show.index)();
    let (slide, next, theme) = {
        let doc = show.doc.read();
        (doc.slides.get(at).cloned(), doc.slides.get(at + 1).cloned(), doc.theme)
    };
    let count = show.count();
    let mut elapsed = use_signal(|| 0u64);
    let mut running = use_signal(|| true);
    use_future(move || async move {
        loop {
            sleep(1_000).await;
            if *running.peek() {
                elapsed += 1;
            }
        }
    });
    let secs = elapsed();
    let clock = if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    };
    let notes = slide.as_ref().map(|slide| slide.notes.clone()).unwrap_or_default();

    rsx! {
        div { class: "sl-presenter",
            header { class: "sl-presenter-head",
                span { class: "sl-presenter-title", "{title}" }
                span { class: "sl-presenter-count", "Slide {at + 1} of {count}" }
                span { class: "sl-presenter-clock", "{clock}" }
                button { class: "sl-control", r#type: "button",
                    title: if running() { "Pause the timer" } else { "Start the timer" },
                    "aria-label": if running() { "Pause the timer" } else { "Start the timer" },
                    onclick: move |_| running.toggle(),
                    Icon { paths: if running() { icon::PAUSE } else { icon::PLAY }, size: 16 }
                }
                button { class: "sl-control", r#type: "button", onclick: move |_| elapsed.set(0), "Reset" }
                span { class: "sl-control-gap" }
                LiveButton { live, status: live_status }
                Link { class: "sl-control", to: back, title: "Stop presenting", "aria-label": "Stop presenting",
                    Icon { paths: icon::CLOSE, size: 18 }
                }
            }
            div { class: "sl-presenter-main",
                div { class: "sl-presenter-now",
                    if let Some(slide) = slide {
                        SlideView { slide, theme }
                    }
                    div { class: "sl-presenter-nav",
                        button { class: "button button-ghost", r#type: "button", disabled: at == 0, onclick: move |_| show.step(-1),
                            Icon { paths: icon::CHEVRON_LEFT, size: 16 }
                            "Previous"
                        }
                        button { class: "button button-primary", r#type: "button", disabled: at + 1 >= count, onclick: move |_| show.step(1),
                            "Next"
                            Icon { paths: icon::CHEVRON_RIGHT, size: 16 }
                        }
                    }
                }
                aside { class: "sl-presenter-side",
                    p { class: "sl-presenter-label", "Next" }
                    match next {
                        Some(next) => rsx! { div { class: "sl-presenter-next", SlideView { slide: next, theme } } },
                        None => rsx! { p { class: "sl-presenter-end", "That's the last slide." } },
                    }
                    p { class: "sl-presenter-label", "Notes" }
                    div { class: "sl-presenter-notes",
                        Markdown { source: notes, empty: "No notes for this slide." }
                    }
                }
            }
        }
    }
}
