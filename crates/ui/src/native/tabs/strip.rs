//! The strip of tabs down the window's right edge, the keys that work it,
//! and the Ctrl+Tab switcher. Each tab is its board's tile with a badge for
//! what's open (a page, a channel, a deck…), or an icon outside boards;
//! its name is the page's own title (what the window would be called).

use std::rc::Rc;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{
    TabsHandle,
    history::{Scroll, TabbedHistory},
};
use crate::{
    Route,
    components::{
        BoardTile,
        icon::{self, Icon},
    },
    shell::use_my_boards,
};

/// The keys, links opened in a new tab, the page's title, and where pages
/// are scrolled. Its listeners go in once per page load; each strip that
/// mounts (after signing in again) takes over where they send.
const PAGE_JS: &str = r##"
window.__sandhouseTabsSend = (message) => dioxus.send(message);
if (!window.__sandhouseTabs) {
  const mac = navigator.platform.startsWith("Mac");
  const send = (message) => window.__sandhouseTabsSend(message);
  const element = (target) => target instanceof Element ? target : target?.parentElement ?? null;

  // Ctrl+Tab (on the Mac too, as browsers have it), before the page's own
  // keys: a step through the tabs, made when Ctrl comes up.
  let cycling = false;
  const commit = () => {
    if (!cycling) return;
    cycling = false;
    send({ do: "commit" });
  };
  window.addEventListener("keydown", (event) => {
    if (event.key !== "Tab" || !event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    event.stopPropagation();
    cycling = true;
    send({ do: "cycle", back: event.shiftKey });
  }, true);
  window.addEventListener("keyup", (event) => { if (event.key === "Control") commit(); });
  window.addEventListener("blur", commit);

  // The rest after the page's, which may have taken them.
  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented || event.isComposing) return;
    const command = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (!command || event.altKey || event.shiftKey) return;
    const key = event.key.toLowerCase();
    let message = null;
    if (key === "t") message = { do: "new-tab" };
    else if (key === "w") message = { do: "close" };
    else if (/^[1-9]$/.test(key)) message = { do: "nth", n: Number(key) };
    if (!message) return;
    event.preventDefault();
    send(message);
  });

  // A link to a page of the app, Ctrl-clicked or middle-clicked, opens in
  // a new tab. Before Dioxus's own listener and `native::links`'.
  const pathOf = (event) => {
    const link = element(event.target)?.closest("a[href]");
    if (!link || link.target === "_blank") return null;
    const href = link.getAttribute("href") ?? "";
    if (href === "" || href.startsWith("#")) return null;
    let url;
    try { url = new URL(href, location.href); } catch (_) { return null; }
    const here = url.protocol === location.protocol && url.host === location.host;
    if (!here || url.pathname.startsWith("/api/")) return null;
    return url.pathname + url.search + url.hash;
  };
  const openInTab = (event) => {
    const path = pathOf(event);
    if (path === null) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    send({ do: "open", path });
  };
  window.addEventListener("click", (event) => {
    const command = mac ? event.metaKey : event.ctrlKey;
    if (event.button === 0 && command && !event.altKey) openInTab(event);
  }, true);
  window.addEventListener("auxclick", (event) => { if (event.button === 1) openInTab(event); }, true);
  // No autoscroll (or, on Linux, pasting) from the middle button on a link.
  window.addEventListener("mousedown", (event) => {
    if (event.button === 1 && pathOf(event) !== null) event.preventDefault();
  }, true);

  // A tab dragged up or down the strip moves there as it goes. By pointer,
  // which every web view delivers alike, not the web view's drag and drop,
  // which WebKit won't start without data. Not from the close button; a
  // few pixels before it counts as a drag, so a click is still a click.
  let held = null;
  const tabOf = (target) => element(target)?.closest(".tab-strip .tab[data-tab]") ?? null;
  window.addEventListener("dragstart", (event) => {
    if (element(event.target)?.closest(".tab-strip")) event.preventDefault();
  }, true);
  window.addEventListener("pointerdown", (event) => {
    const tab = tabOf(event.target);
    if (event.button !== 0 || !tab || element(event.target).closest(".tab-close")) return;
    held = { id: Number(tab.dataset.tab), y: event.clientY, moving: false, index: null };
  }, true);
  window.addEventListener("pointermove", (event) => {
    if (!held) return;
    if (!held.moving) {
      if (Math.abs(event.clientY - held.y) < 5) return;
      held.moving = true;
      send({ do: "drag", id: held.id });
    }
    // Where it would go among the others: before the first whose middle
    // is below the pointer.
    const others = Array.from(document.querySelectorAll(".tab-strip .tab[data-tab]"))
      .filter((tab) => Number(tab.dataset.tab) !== held.id);
    let index = others.findIndex((tab) => {
      const box = tab.getBoundingClientRect();
      return event.clientY < box.top + box.height / 2;
    });
    if (index === -1) index = others.length;
    if (index !== held.index) {
      held.index = index;
      send({ do: "move", id: held.id, index });
    }
  });
  const letGo = () => {
    if (!held) return;
    const moved = held.moving;
    held = null;
    if (!moved) return;
    send({ do: "drop" });
    // The click that ends a drag doesn't open the tab.
    const swallow = (event) => { event.preventDefault(); event.stopImmediatePropagation(); };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 0);
  };
  window.addEventListener("pointerup", letGo);
  window.addEventListener("pointercancel", letGo);

  // The page's title, as it changes: the open tab's name.
  let title = null;
  const sendTitle = () => {
    if (document.title === title) return;
    title = document.title;
    send({ do: "title", title });
  };
  new MutationObserver(sendTitle).observe(document.head, { subtree: true, childList: true, characterData: true });

  // Where the page and whatever scrolls inside it are scrolled, by a key
  // made of each scroller's tags and classes, and putting that back on a
  // page that's still being drawn: tried again until each one is there
  // and long enough, for a second and a half at most.
  const keyOf = (el) => {
    const parts = [];
    for (let node = el; node && node !== document.body; node = node.parentElement) {
      parts.push(node.tagName.toLowerCase() + Array.from(node.classList, (name) => "." + name).join(""));
    }
    return parts.reverse().join(">");
  };
  const scrollers = () =>
    Array.from(document.querySelectorAll(".app *"))
      .filter((el) => el.scrollHeight > el.clientHeight + 1 && !el.closest(".tab-strip"));
  window.__sandhouseTabs = {
    saveScroll() {
      const out = [["window", window.scrollY]];
      for (const el of scrollers()) if (el.scrollTop > 0) out.push([keyOf(el), el.scrollTop]);
      return out;
    },
    restoreScroll(saved) {
      const started = Date.now();
      let left = saved;
      const pass = () => {
        // Everything again for the first moments, while the old page may
        // still be the one on screen; then only what isn't there yet.
        const todo = Date.now() - started < 400 ? saved : left;
        const byKey = new Map();
        for (const el of scrollers()) {
          const key = keyOf(el);
          if (!byKey.has(key)) byKey.set(key, el);
        }
        left = todo.filter(([key, top]) => {
          if (key === "window") {
            const room = document.documentElement.scrollHeight - window.innerHeight;
            window.scrollTo(0, Math.min(top, Math.max(room, 0)));
            return room < top;
          }
          const el = byKey.get(key);
          if (!el) return true;
          el.scrollTop = top;
          return el.scrollHeight - el.clientHeight < top;
        });
        const elapsed = Date.now() - started;
        if (elapsed < 400 || (left.length && elapsed < 1500)) setTimeout(pass, 80);
      };
      setTimeout(pass, 30);
    },
  };
}
await new Promise(() => {});
"##;

const SAVE_SCROLL_JS: &str = "return window.__sandhouseTabs?.saveScroll() ?? [];";
const RESTORE_SCROLL_JS: &str = "const saved = await dioxus.recv(); window.__sandhouseTabs?.restoreScroll(saved);";

/// What the page asks for.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "kebab-case")]
enum Ask {
    NewTab,
    /// The open tab.
    Close,
    /// The `n`th tab from the top; 9 is the last.
    Nth {
        n: usize,
    },
    /// A step through the tabs, most recent first (`back`: the other way).
    Cycle {
        back: bool,
    },
    /// Ctrl came up: open the tab the steps reached.
    Commit,
    /// A link to open in a new tab.
    Open {
        path: String,
    },
    Title {
        title: String,
    },
    /// A tab picked up, to drag along the strip.
    Drag {
        id: u64,
    },
    /// The dragged tab, to `index` in the strip.
    Move {
        id: u64,
        index: usize,
    },
    /// The dragged tab let go.
    Drop,
}

/// Ctrl+Tab held down: the tabs in the order it steps through them, and
/// how far it's got.
#[derive(Clone, Debug, PartialEq)]
struct Cycling {
    order: Vec<u64>,
    at: usize,
    steps: u32,
}

/// The strip, for `me`'s tabs. Nothing outside the main window, which has
/// no tabs.
#[component]
pub fn TabStrip(me: Uuid) -> Element {
    if try_use_context::<TabsHandle>().is_none() {
        return rsx! {};
    }
    rsx! { Strip { me } }
}

#[component]
fn Strip(me: Uuid) -> Element {
    let handle = use_context::<TabsHandle>();
    let history = handle.history.clone();
    // Re-drawn when the route changes (a link followed, a tab switched to:
    // the router's `refresh`), and on `version` for the rest.
    let route = use_route::<Route>();
    let TabsHandle { mut version, arriving, .. } = handle.clone();
    let mut cycling = use_signal(|| None::<Cycling>);
    let mut dragging = use_signal(|| None::<u64>);
    let mut tip = use_signal(|| None::<(u64, f64)>);
    let my_boards = use_my_boards();

    // The tabs are `me`'s: theirs from last time, the first time.
    use_effect({
        let history = history.clone();
        move || {
            if history.claim(me) {
                history.refresh();
            }
            version += 1;
        }
    });

    // The open tab's name, once its page has had a moment to say: the
    // title may not change (another page of the same space), so the page
    // script wouldn't send it.
    use_effect({
        let history = history.clone();
        use_reactive!(|route| {
            let history = history.clone();
            spawn(async move {
                crate::sleep(400).await;
                let Ok(title) = document::eval("return document.title;").join::<String>().await else {
                    return;
                };
                if history.tabs().open_tab().path == route.to_string() && name_tab(&history, &title) {
                    version += 1;
                }
            });
        })
    });

    use_future({
        let history = history.clone();
        let handle = handle.clone();
        move || {
            let history = history.clone();
            let handle = handle.clone();
            async move {
                let mut page = document::eval(PAGE_JS);
                while let Ok(ask) = page.recv::<Ask>().await {
                    let now = history.tabs();
                    match ask {
                        Ask::NewTab => {
                            let path = my_boards.target().to_string();
                            let id = history.change(false, |tabs| tabs.open(path));
                            switch_to(history.clone(), id).await;
                        }
                        Ask::Close => close(&history, now.active),
                        Ask::Nth { n } => {
                            let tab = if n >= 9 { now.tabs.last() } else { now.tabs.get(n - 1) };
                            if let Some(tab) = tab {
                                switch_to(history.clone(), tab.id).await;
                            }
                        }
                        Ask::Cycle { back } => {
                            let len = now.recent.len();
                            if len < 2 {
                                continue;
                            }
                            let mut step = cycling.peek().clone().unwrap_or(Cycling {
                                order: now.recent.clone(),
                                at: 0,
                                steps: 0,
                            });
                            step.at = if back { (step.at + len - 1) % len } else { (step.at + 1) % len };
                            step.steps += 1;
                            cycling.set(Some(step));
                        }
                        Ask::Commit => {
                            let reached = cycling.take();
                            if let Some(id) = reached.and_then(|step| step.order.get(step.at).copied()) {
                                switch_to(history.clone(), id).await;
                            }
                        }
                        Ask::Open { path } => {
                            handle.open_in_background(path);
                            continue;
                        }
                        Ask::Title { title } => {
                            if !name_tab(&history, &title) {
                                continue;
                            }
                        }
                        Ask::Drag { id } => {
                            tip.set(None);
                            dragging.set(Some(id));
                            continue;
                        }
                        Ask::Move { id, index } => {
                            if !history.change(false, |tabs| tabs.move_to(id, index)) {
                                continue;
                            }
                        }
                        Ask::Drop => {
                            dragging.set(None);
                            continue;
                        }
                    }
                    version += 1;
                }
            }
        }
    });

    let _ = version();
    let now = history.tabs();
    let wide = history.wide();
    let many = now.tabs.len() > 1;
    let shown = cycling().filter(|step| step.steps > 1);
    let hovered = tip().and_then(|(id, top)| now.get(id).map(|tab| (tab.clone(), top)));

    rsx! {
        aside { class: if wide { "tab-strip tab-strip-wide" } else { "tab-strip" }, "aria-label": "Tabs",
            ol { class: "tab-list", role: "tablist",
                for tab in now.tabs.iter().cloned() {
                    li {
                        key: "{tab.id}",
                        class: tab_class(tab.id == now.active, Some(tab.id) == arriving(), Some(tab.id) == dragging()),
                        role: "tab",
                        "aria-selected": tab.id == now.active,
                        // For dragging it along the strip (`PAGE_JS`).
                        "data-tab": "{tab.id}",
                        onclick: {
                            let history = history.clone();
                            move |_| {
                                tip.set(None);
                                spawn(switch_to(history.clone(), tab.id));
                            }
                        },
                        onauxclick: {
                            let history = history.clone();
                            move |event: PointerEvent| {
                                if event.trigger_button() == Some(MouseButton::Auxiliary) {
                                    event.prevent_default();
                                    tip.set(None);
                                    close(&history, tab.id);
                                    version += 1;
                                }
                            }
                        },
                        onmouseenter: move |event: MouseEvent| {
                            if dragging.peek().is_none() {
                                let top = event.client_coordinates().y - event.element_coordinates().y;
                                tip.set(Some((tab.id, top)));
                            }
                        },
                        onmouseleave: move |_| tip.set(None),
                        TabFace { path: tab.path.clone(), title: tab.title.clone() }
                        if many {
                            button {
                                class: "tab-close",
                                r#type: "button",
                                title: "Close tab",
                                "aria-label": "Close tab",
                                onclick: {
                                    let history = history.clone();
                                    move |event: MouseEvent| {
                                        event.stop_propagation();
                                        tip.set(None);
                                        close(&history, tab.id);
                                        version += 1;
                                    }
                                },
                                Icon { paths: icon::CLOSE, size: 14 }
                            }
                        }
                    }
                }
            }
            div { class: "tab-foot",
                button {
                    class: "tab-button tab-new",
                    r#type: "button",
                    title: "New tab",
                    "aria-label": "New tab",
                    onclick: {
                        let history = history.clone();
                        move |_| {
                            let path = my_boards.target().to_string();
                            let id = history.change(false, |tabs| tabs.open(path));
                            spawn(switch_to(history.clone(), id));
                            version += 1;
                        }
                    },
                    Icon { paths: icon::PLUS, size: 16 }
                    span { "New tab" }
                }
                button {
                    class: "tab-button tab-widen",
                    r#type: "button",
                    title: if wide { "Hide names" } else { "Show names" },
                    "aria-label": if wide { "Hide names" } else { "Show names" },
                    "aria-pressed": wide,
                    onclick: {
                        let history = history.clone();
                        move |_| {
                            history.set_wide(!wide);
                            version += 1;
                        }
                    },
                    Icon { paths: if wide { icon::CHEVRON_RIGHT } else { icon::CHEVRON_LEFT }, size: 16 }
                    span { "Hide names" }
                }
            }
        }
        // The name of the tab under the pointer, while names are hidden:
        // outside the strip, which would clip it.
        if let Some((tab, top)) = hovered {
            div { class: "tab-tip", style: "top: {top}px", role: "tooltip",
                TabFace { path: tab.path.clone(), title: tab.title.clone(), text_only: true }
            }
        }
        if let Some(step) = shown {
            div { class: "tab-switcher",
                div { class: "tab-switcher-box", role: "listbox", "aria-label": "Recent tabs",
                    p { class: "tab-switcher-label", "Recent tabs" }
                    for (i, id) in step.order.iter().copied().enumerate() {
                        if let Some(tab) = now.get(id) {
                            div {
                                key: "{id}",
                                class: if i == step.at { "tab-switcher-item tab-switcher-item-on" } else { "tab-switcher-item" },
                                role: "option",
                                "aria-selected": i == step.at,
                                TabFace { path: tab.path.clone(), title: tab.title.clone() }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn tab_class(open: bool, arriving: bool, dragged: bool) -> String {
    let mut class = String::from("tab");
    if open {
        class.push_str(" tab-open");
    }
    if arriving {
        class.push_str(" tab-arriving");
    }
    if dragged {
        class.push_str(" tab-dragged");
    }
    class
}

/// Gives the open tab the name in the page's `title`, if it says one. True
/// if that's a change.
fn name_tab(history: &TabbedHistory, title: &str) -> bool {
    let Some(name) = name(title) else { return false };
    history.change(false, |tabs| {
        let active = tabs.active;
        let tab = tabs.get_mut(active).expect("the open tab is one of the tabs");
        if tab.title == name {
            return false;
        }
        tab.title = name;
        true
    })
}

/// A tab's name from its page's title: the first part, as pages are titled
/// "Page · Board · SandHouse". None for the app's own title, which pages
/// without one of their own leave showing, and Dioxus's, from before any.
fn name(title: &str) -> Option<String> {
    if title == crate::components::TITLE || title == super::DEFAULT_TITLE {
        return None;
    }
    title.split(" · ").map(str::trim).find(|part| !part.is_empty() && *part != "SandHouse").map(str::to_owned)
}

/// Opens tab `id`, keeping where the one you're leaving was scrolled and
/// putting back where `id`'s was.
async fn switch_to(history: Rc<TabbedHistory>, id: u64) {
    let from = history.tabs().active;
    if from == id {
        return;
    }
    let scroll = document::eval(SAVE_SCROLL_JS).join::<Scroll>().await.unwrap_or_default();
    let switched = history.change(false, |tabs| {
        if let Some(tab) = tabs.get_mut(from) {
            tab.scroll = scroll;
        }
        tabs.switch_to(id)
    });
    if switched {
        history.refresh();
        restore_scroll(&history);
    }
}

/// Closes tab `id`; if it was open, the last one open before it opens.
fn close(history: &Rc<TabbedHistory>, id: u64) {
    let was_open = history.tabs().active == id;
    if history.change(false, |tabs| tabs.close(id)) && was_open {
        history.refresh();
        restore_scroll(history);
    }
}

/// Scrolls the open tab's page back to where it was: the top, for one
/// never left.
fn restore_scroll(history: &TabbedHistory) {
    let mut scroll = history.tabs().open_tab().scroll.clone();
    if scroll.is_empty() {
        scroll.push(("window".to_owned(), 0.0));
    }
    spawn(async move {
        let page = document::eval(RESTORE_SCROLL_JS);
        if page.send(scroll).is_ok() {
            let _ = page.join::<serde_json::Value>().await;
        }
    });
}

/// A tab's icon and name: its board's tile with a badge for what's open,
/// or an icon for pages outside boards. `text_only` for the hover label.
#[component]
fn TabFace(path: String, title: String, #[props(default)] text_only: bool) -> Element {
    let my_boards = use_my_boards();
    let route = path.parse::<Route>().ok();
    let board = route.as_ref().and_then(Route::board_id).and_then(|id| {
        my_boards.boards.read().as_ref().and_then(|mine| mine.boards.iter().find(|board| board.id == id).cloned())
    });
    let kind = route.as_ref().map_or(icon::FILE, kind_icon);
    let place = board.as_ref().map_or_else(|| "SandHouse".to_owned(), |board| board.name.clone());
    let name = if !title.is_empty() {
        title
    } else if let Some(board) = &board {
        board.name.clone()
    } else {
        route.as_ref().map_or("SandHouse", fallback_name).to_owned()
    };

    rsx! {
        if !text_only {
            span { class: "tab-icon", "aria-hidden": "true",
                if let Some(board) = board {
                    BoardTile { id: board.id, name: board.name.clone(), size: 32, image: board.image_url.clone(), color: board.color }
                    span { class: "tab-kind", Icon { paths: kind, size: 12 } }
                } else {
                    span { class: "tab-glyph", Icon { paths: kind, size: 18 } }
                }
            }
        }
        span { class: "tab-text",
            span { class: "tab-name", "{name}" }
            span { class: "tab-place", "{place}" }
        }
    }
}

/// What's open, as a tab's badge (or, outside boards, its icon).
fn kind_icon(route: &Route) -> &'static [&'static str] {
    match route {
        Route::BoardPage { .. } => icon::HOME,
        Route::BoardSettingsPage { .. } => icon::GEAR,
        Route::BoardMembers { .. } => icon::PEOPLE,
        Route::TextChannel { .. } | Route::ChannelThread { .. } => icon::HASH,
        Route::VoiceChannel { .. } => icon::SPEAKER,
        Route::MeetingsPage { .. } => icon::CALENDAR,
        Route::SpacePage { .. } => icon::FOLDER,
        Route::LegacyItems { .. } | Route::WorkItemPage { .. } => icon::WORK_ITEMS,
        Route::LegacyPages { .. } | Route::PageView { .. } => icon::PAGE,
        Route::WikiReader { .. } => icon::WIKI,
        Route::History { .. } => icon::HISTORY,
        Route::Trash { .. } => icon::TRASH,
        Route::DeckPage { .. }
        | Route::DeckStudy { .. }
        | Route::DeckProgress { .. }
        | Route::DeckQuiz { .. }
        | Route::DeckQuizzes { .. }
        | Route::QuizPage { .. }
        | Route::EditQuiz { .. }
        | Route::NewQuiz { .. } => icon::DECK,
        Route::DiagramPage { .. } => icon::DIAGRAM,
        Route::PresentationPage { .. } | Route::PresentPage { .. } => icon::SLIDES,
        Route::LatexDocPage { .. } => icon::LATEX,
        Route::Feed { .. } | Route::PostPage { .. } | Route::Profile { .. } | Route::NewPost { .. } => icon::PEOPLE,
        Route::Inbox {}
        | Route::Requests {}
        | Route::NewMessage { .. }
        | Route::Thread { .. }
        | Route::DirectThread { .. }
        | Route::Friends {} => icon::CHAT,
        Route::InboxPage {} => icon::INBOX,
        Route::Home {} | Route::Boards {} | Route::NewBoard {} => icon::BOARDS,
        Route::Account { .. }
        | Route::AccountInfo { .. }
        | Route::Preferences {}
        | Route::AccessTokens {}
        | Route::MatchSettings {} => icon::PERSON,
        _ => icon::FILE,
    }
}

/// A name for a tab outside boards whose page hasn't said one yet.
fn fallback_name(route: &Route) -> &'static str {
    match route {
        Route::Feed { .. } => "Discover",
        Route::Home {} | Route::Boards {} => "Your boards",
        Route::NewBoard {} => "New board",
        Route::Inbox {}
        | Route::Requests {}
        | Route::NewMessage { .. }
        | Route::Thread { .. }
        | Route::DirectThread { .. } => "Messages",
        Route::InboxPage {} => "Inbox",
        _ => "SandHouse",
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, name};

    #[test]
    fn names_tabs_from_page_titles() {
        assert_eq!(name("Onboarding · Rotomodo · SandHouse").as_deref(), Some("Onboarding"));
        assert_eq!(name("Meetings · Rotomodo · SandHouse").as_deref(), Some("Meetings"));
        assert_eq!(name("Rotomodo · SandHouse").as_deref(), Some("Rotomodo"));
        assert_eq!(name("Discover").as_deref(), Some("Discover"));
        // The app's own title, and nothing at all, aren't names.
        assert_eq!(name(crate::components::TITLE), None);
        assert_eq!(name(super::super::DEFAULT_TITLE), None);
        assert_eq!(name("SandHouse"), None);
        assert_eq!(name(""), None);
    }

    #[test]
    fn reads_what_the_page_asks() {
        let ask: Ask = serde_json::from_str(r#"{"do":"new-tab"}"#).unwrap();
        assert_eq!(ask, Ask::NewTab);
        let ask: Ask = serde_json::from_str(r#"{"do":"nth","n":3}"#).unwrap();
        assert_eq!(ask, Ask::Nth { n: 3 });
        let ask: Ask = serde_json::from_str(r#"{"do":"cycle","back":true}"#).unwrap();
        assert_eq!(ask, Ask::Cycle { back: true });
        let ask: Ask = serde_json::from_str(r#"{"do":"open","path":"/discover"}"#).unwrap();
        assert_eq!(ask, Ask::Open { path: "/discover".into() });
        let ask: Ask = serde_json::from_str(r#"{"do":"move","id":4,"index":0}"#).unwrap();
        assert_eq!(ask, Ask::Move { id: 4, index: 0 });
        let ask: Ask = serde_json::from_str(r#"{"do":"drop"}"#).unwrap();
        assert_eq!(ask, Ask::Drop);
    }
}
