use dioxus::prelude::*;

/// A line icon drawn on a 20×20 grid in the text color.
#[component]
pub fn Icon(paths: &'static [&'static str], #[props(default = 20)] size: u32) -> Element {
    rsx! {
        svg {
            class: "icon",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 20 20",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.5",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in paths {
                path { d: *d }
            }
        }
    }
}

/// Two people: Discover, the social side of the app.
pub const PEOPLE: &[&str] = &[
    "M7.5 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
    "M2 16.5c.5-2.6 2.8-4.25 5.5-4.25s5 1.65 5.5 4.25",
    "M13 3.2a3 3 0 0 1 0 5.6",
    "M15 12.6c1.5.6 2.6 1.9 3 3.9",
];

/// A board's columns: boards, the work side of the app.
pub const BOARDS: &[&str] = &[
    "M3 4.5A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 15.5Z",
    "M7.7 3v14",
    "M12.3 3v8",
];

/// Four squares: all of something.
pub const GRID: &[&str] = &["M3.5 3.5h5v5h-5Z", "M11.5 3.5h5v5h-5Z", "M3.5 11.5h5v5h-5Z", "M11.5 11.5h5v5h-5Z"];

/// A speech bubble: messages.
pub const CHAT: &[&str] =
    &["M3 4.5A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5v8a1.5 1.5 0 0 1-1.5 1.5H8l-3.5 3v-3h0A1.5 1.5 0 0 1 3 12.5Z"];

pub const CHEVRON_DOWN: &[&str] = &["M5.5 8 10 12.5 14.5 8"];

pub const PLUS: &[&str] = &["M10 4.5v11", "M4.5 10h11"];
