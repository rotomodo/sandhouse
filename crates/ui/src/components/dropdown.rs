//! A button that opens a menu of choices, kept inside the window.
//!
//! The menu is a `popover`, so the browser draws it above everything else
//! (no parent's `overflow` clips it, no `z-index` buries it) and closes it
//! on Esc or a click elsewhere. Where it goes is up to a small script: under
//! the button, or above it when there's more room there, slid sideways to
//! stay inside the window, and shortened to scroll when it's taller than
//! the room it has. It follows the button as the page scrolls or resizes.

use dioxus::prelude::*;

use super::{
    icon::{self, Icon},
    popover,
    share::{Shared, share},
};
use crate::Route;

/// Which menu the items inside a `Dropdown` close.
#[derive(Clone)]
struct MenuId(String);

/// `trigger` inside a button that opens `children`: choices
/// (`DropdownItem`), actions (`DropdownAction`), links (`DropdownLink`), and
/// `DropdownLabel`s and `DropdownSeparator`s between them.
#[component]
pub fn Dropdown(
    /// Unique on the page and the same from render to render: it ties the
    /// button to its menu.
    id: String,
    /// The button's classes, on top of `dropdown-trigger`.
    #[props(default)]
    class: String,
    /// What the button is for, shown on hover and read out by screen
    /// readers.
    label: String,
    trigger: Element,
    /// Line the menu up with the button's right edge, not its left.
    #[props(default)]
    align_end: bool,
    children: Element,
) -> Element {
    use_context_provider(|| MenuId(id.clone()));
    use_effect(install);

    rsx! {
        button {
            class: "dropdown-trigger {class}",
            r#type: "button",
            title: "{label}",
            "aria-label": "{label}",
            "aria-haspopup": "menu",
            "aria-expanded": "false",
            "popovertarget": "{id}",
            {trigger}
        }
        div {
            id: "{id}",
            class: "dropdown-menu",
            role: "menu",
            "aria-label": "{label}",
            "popover": "auto",
            "data-align": if align_end { "end" } else { "start" },
            {children}
        }
    }
}

/// A `Dropdown` in a form, in place of a `select`: a field showing the
/// choice made (`text`), or `placeholder` in grey until there is one, and a
/// chevron. Its `DropdownItem`s are the choices; the menu is at least as
/// wide as the field.
#[component]
pub fn DropdownField(
    id: String,
    /// What's being chosen, for screen readers and the hover title (the
    /// form's own label is beside it).
    label: String,
    text: Option<String>,
    #[props(default = "Pick one".to_string())] placeholder: String,
    children: Element,
) -> Element {
    let label = match &text {
        Some(text) => format!("{label}: {text}"),
        None => label,
    };
    rsx! {
        Dropdown { id, class: "dropdown-field", label,
            trigger: rsx! {
                match text {
                    Some(text) => rsx! { span { class: "dropdown-field-text", "{text}" } },
                    None => rsx! { span { class: "dropdown-field-text dropdown-field-empty", "{placeholder}" } },
                }
                Icon { paths: icon::CHEVRON_DOWN, size: 14 }
            },
            {children}
        }
    }
}

/// Opens `Dropdown` `id`'s menu from code, as on right-clicking what it's
/// the menu of; placed by its button, as when that's clicked. Already open,
/// it stays so.
///
/// Linux's web view (WebKitGTK) fires `contextmenu` as the button goes
/// down, and letting go then counts as a click outside the menu, which
/// closes it. So with a button held, it opens once that's let go.
pub fn open_menu(id: &str) {
    let _ = document::eval(
        "const menu = document.getElementById(await dioxus.recv());
         const show = () => { if (menu?.isConnected && !menu.matches(':popover-open')) menu.showPopover(); };
         if (window.__shDropdownHeld) {
             addEventListener('pointerup', () => setTimeout(show), { once: true, capture: true });
         } else {
             show();
         }",
    )
    .send(id);
}

/// One choice in a `Dropdown`, ticked when `selected`; choosing it closes
/// the menu. Its face is `icon`, then the children, then `label` (see
/// `ItemFace`).
#[component]
pub fn DropdownItem(
    #[props(default)] selected: bool,
    onclick: EventHandler<()>,
    icon: Option<&'static [&'static str]>,
    label: Option<String>,
    children: Element,
) -> Element {
    let MenuId(menu) = use_context::<MenuId>();
    rsx! {
        button {
            class: if selected { "dropdown-item dropdown-item-on" } else { "dropdown-item" },
            r#type: "button",
            role: "menuitemradio",
            "aria-checked": if selected { "true" } else { "false" },
            "popovertarget": "{menu}",
            "popovertargetaction": "hide",
            onclick: move |_| onclick.call(()),
            ItemFace { icon, label, {children} }
            span { class: "dropdown-item-check",
                if selected {
                    Icon { paths: icon::CHECK, size: 14 }
                }
            }
        }
    }
}

/// One of a set that can each be on or off (labels, filters), ticked when
/// `on`. Choosing it leaves the menu open, for choosing the next.
#[component]
pub fn DropdownToggle(
    on: bool,
    onclick: EventHandler<()>,
    icon: Option<&'static [&'static str]>,
    label: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        button {
            class: if on { "dropdown-item dropdown-item-on" } else { "dropdown-item" },
            r#type: "button",
            role: "menuitemcheckbox",
            "aria-checked": if on { "true" } else { "false" },
            onclick: move |_| onclick.call(()),
            ItemFace { icon, label, {children} }
            span { class: "dropdown-item-check",
                if on {
                    Icon { paths: icon::CHECK, size: 14 }
                }
            }
        }
    }
}

/// Something to do, like Rename; `danger` for one that destroys something.
/// Choosing it closes the menu. Most are one line:
/// `DropdownAction { icon: icon::PENCIL, label: "Rename", onclick }`.
#[component]
pub fn DropdownAction(
    #[props(default)] danger: bool,
    onclick: EventHandler<()>,
    icon: Option<&'static [&'static str]>,
    label: Option<String>,
    children: Element,
) -> Element {
    let MenuId(menu) = use_context::<MenuId>();
    rsx! {
        button {
            class: if danger { "dropdown-item dropdown-item-danger" } else { "dropdown-item" },
            r#type: "button",
            role: "menuitem",
            "popovertarget": "{menu}",
            "popovertargetaction": "hide",
            onclick: move |_| onclick.call(()),
            ItemFace { icon, label, {children} }
        }
    }
}

/// Somewhere to go. The menu closes when the page changes (see `install`).
/// `selected` ticks it, for a menu of places where one is the current one
/// (like Discover's kinds); a plain link otherwise.
#[component]
pub fn DropdownLink(
    to: Route,
    #[props(default)] selected: bool,
    icon: Option<&'static [&'static str]>,
    label: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        Link {
            class: if selected { "dropdown-item dropdown-item-on" } else { "dropdown-item" },
            to,
            role: "menuitem",
            "aria-current": if selected { "true" },
            ItemFace { icon, label, {children} }
            if selected {
                span { class: "dropdown-item-check", Icon { paths: icon::CHECK, size: 14 } }
            }
        }
    }
}

/// What an item shows: `icon` (16px), then the children (a colored dot, a
/// board's tile), then `label` as its `dropdown-item-text`. Each optional.
#[component]
fn ItemFace(icon: Option<&'static [&'static str]>, label: Option<String>, children: Element) -> Element {
    rsx! {
        if let Some(paths) = icon {
            Icon { paths, size: 16 }
        }
        {children}
        if let Some(label) = label {
            span { class: "dropdown-item-text", "{label}" }
        }
    }
}

/// Share, for the menu of something with an address (a page, a diagram…):
/// the platform's share sheet for `to`'s link, titled `title`, pointing at
/// the menu (`share::share`). Where there's no share sheet the link is
/// copied, and the item says so for a moment before the menu closes.
#[component]
pub fn DropdownShare(to: Route, title: String) -> Element {
    let MenuId(menu) = use_context::<MenuId>();
    let mut shown = use_signal(|| None::<Shared>);
    let onclick = move |_| {
        let (to, title, menu) = (to.clone(), title.clone(), menu.clone());
        spawn(async move {
            let shared = share(&to, &title, Some(&menu)).await;
            if shared != Shared::Opened {
                shown.set(Some(shared));
                crate::sleep(SHOWN_MS).await;
                shown.set(None);
            }
            popover::hide(&menu);
        });
    };
    let (paths, label) = match shown() {
        Some(Shared::Copied) => (icon::CHECK, "Link copied"),
        Some(Shared::Failed) => (icon::SHARE, "Couldn't share it"),
        _ => (icon::SHARE, "Share"),
    };
    rsx! {
        // Stays open until it's shared, to say how it went.
        button { class: "dropdown-item", r#type: "button", role: "menuitem", onclick,
            ItemFace { icon: Some(paths), label: Some(label.to_owned()) }
        }
        if shown().is_some() {
            span { class: "visually-hidden", role: "status", "{label}" }
        }
    }
}

/// How long `DropdownShare` says how it went, in milliseconds.
const SHOWN_MS: u32 = 1_500;

/// "Open in new tab", for the menu of something that opens as a page (a
/// space, a page, a channel, a deck…): a new tab in the browser, or one
/// behind the open one in the desktop app's strip (`native::tabs`). Not in
/// the iOS app, and hidden on phone-sized screens (dropdown.css), where
/// there's no tab to see.
#[component]
pub fn DropdownNewTab(to: Route) -> Element {
    #[cfg(feature = "desktop")]
    return new_tab_in_strip(to);
    #[cfg(all(feature = "native", not(feature = "desktop")))]
    return {
        let _ = to;
        rsx! {}
    };
    // The browser opens it itself; the placing script closes the menu.
    #[cfg(not(feature = "native"))]
    rsx! {
        a {
            class: "dropdown-item dropdown-new-tab",
            href: "{to}",
            target: "_blank",
            rel: "noopener",
            role: "menuitem",
            Icon { paths: icon::LINK_OUT, size: 16 }
            span { class: "dropdown-item-text", "Open in new tab" }
        }
    }
}

/// `DropdownNewTab` in the desktop app: a button that opens one of the
/// app's own tabs, where a link would only be followed in place
/// (`native::links`). Nothing in a window without tabs.
#[cfg(feature = "desktop")]
fn new_tab_in_strip(to: Route) -> Element {
    let MenuId(menu) = use_context::<MenuId>();
    let Some(open) = crate::native::tabs::use_open_in_tab() else {
        return rsx! {};
    };
    rsx! {
        button {
            class: "dropdown-item dropdown-new-tab",
            r#type: "button",
            role: "menuitem",
            "popovertarget": "{menu}",
            "popovertargetaction": "hide",
            onclick: move |_| open(to.clone()),
            Icon { paths: icon::LINK_OUT, size: 16 }
            span { class: "dropdown-item-text", "Open in new tab" }
        }
    }
}

/// A line between groups of items.
#[component]
pub fn DropdownSeparator() -> Element {
    rsx! {
        div { class: "dropdown-separator", role: "separator" }
    }
}

/// A heading over the items after it.
#[component]
pub fn DropdownLabel(children: Element) -> Element {
    rsx! {
        p { class: "dropdown-label", role: "presentation", {children} }
    }
}

/// Installs the placing script, once per page load. Until it has placed a
/// menu, the menu stays hidden (see `dropdown.css`), so it's never seen in
/// the browser's default spot, mid-window.
fn install() {
    document::eval(
        "if (!window.__shDropdown) {
            window.__shDropdown = true;
            // Between the button and the menu, and between the menu and the
            // window's edges.
            const GAP = 4, EDGE = 8;
            const open = new Set();
            const anchorOf = (menu) =>
                document.querySelector(`.dropdown-trigger[popovertarget='${CSS.escape(menu.id)}']`);
            const place = (menu) => {
                const anchor = anchorOf(menu);
                if (!anchor || !menu.isConnected) {
                    open.delete(menu);
                    return;
                }
                const at = anchor.getBoundingClientRect();
                // Scrolled out of sight: a menu pointing at nothing.
                if (at.bottom < 0 || at.top > window.innerHeight) {
                    menu.hidePopover();
                    return;
                }
                const width = document.documentElement.clientWidth;
                const height = window.innerHeight;
                menu.style.maxHeight = '';
                // A form's field (`DropdownField`): no narrower than it.
                if (anchor.classList.contains('dropdown-field')) menu.style.minWidth = `${at.width}px`;
                const below = height - at.bottom - GAP - EDGE;
                const above = at.top - GAP - EDGE;
                let tall = menu.offsetHeight;
                const wide = menu.offsetWidth;
                const up = tall > below && above > below;
                const room = Math.max(0, up ? above : below);
                if (tall > room) {
                    menu.style.maxHeight = `${room}px`;
                    tall = room;
                }
                const top = up ? at.top - GAP - tall : at.bottom + GAP;
                const start = menu.dataset.align === 'end' ? at.right - wide : at.left;
                const left = Math.max(EDGE, Math.min(start, width - EDGE - wide));
                menu.style.top = `${top}px`;
                menu.style.left = `${left}px`;
                menu.dataset.placed = up ? 'above' : 'below';
            };
            const placeAll = () => open.forEach(place);
            // Whether a button is held, for `open_menu`.
            window.__shDropdownHeld = false;
            const held = (event) => { window.__shDropdownHeld = event.buttons !== 0; };
            for (const kind of ['pointerdown', 'pointerup', 'pointercancel']) {
                window.addEventListener(kind, held, true);
            }
            // Slid in once placed, without a fade: WebKitGTK (the Linux
            // app) leaves an open popover at whatever opacity a fade had
            // reached, a CSS transition from `@starting-style` and a script
            // animation alike, even once the animation has finished, so the
            // menu stayed see-through while open. Moving it is fine.
            const still = matchMedia('(prefers-reduced-motion: reduce)');
            const slideIn = (menu) => {
                if (still.matches || !menu.animate) return;
                const dy = menu.dataset.placed === 'above' ? 4 : -4;
                menu.animate(
                    [{ transform: `translateY(${dy}px)` }, { transform: 'none' }],
                    { duration: 120, easing: 'ease' },
                );
            };
            // `toggle` doesn't bubble, but a captured listener still hears it.
            document.addEventListener('toggle', (event) => {
                const menu = event.target;
                if (!(menu instanceof HTMLElement) || !menu.classList.contains('dropdown-menu')) return;
                anchorOf(menu)?.setAttribute('aria-expanded', String(event.newState === 'open'));
                if (event.newState === 'open') {
                    open.add(menu);
                    place(menu);
                    if (menu.dataset.placed) slideIn(menu);
                } else {
                    open.delete(menu);
                    delete menu.dataset.placed;
                }
            }, true);
            window.addEventListener('resize', placeAll);
            window.addEventListener('scroll', placeAll, true);
            // A link inside goes somewhere else; the menu shouldn't stay.
            document.addEventListener('click', (event) => {
                const link = event.target.closest?.('a.dropdown-item');
                link?.closest('.dropdown-menu')?.hidePopover();
            });
            // Arrow keys move between the items, and from the button into
            // its open menu.
            document.addEventListener('keydown', (event) => {
                if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
                let menu = event.target.closest?.('.dropdown-menu');
                if (!menu && event.target.matches?.('.dropdown-trigger')) {
                    menu = document.getElementById(event.target.getAttribute('popovertarget'));
                    if (!menu?.matches(':popover-open')) return;
                }
                if (!menu) return;
                const items = [...menu.querySelectorAll('.dropdown-item')];
                if (!items.length) return;
                event.preventDefault();
                const at = items.indexOf(document.activeElement);
                const step = event.key === 'ArrowDown' ? 1 : -1;
                const next = at < 0
                    ? (step > 0 ? 0 : items.length - 1)
                    : (at + step + items.length) % items.length;
                items[next].focus();
            });
        }",
    );
}
