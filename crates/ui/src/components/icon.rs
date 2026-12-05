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

/// A compass: Discover, from anywhere else (`ui::shell::SideLinks`).
pub const COMPASS: &[&str] = &["M10 17.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15Z", "m13 7-1.8 4.2L7 13l1.8-4.2Z"];

/// `BOARDS` with a magnifier in its corner: looking for boards to join, as
/// against your own.
pub const FIND_BOARDS: &[&str] = &[
    "M9 17H4.5A1.5 1.5 0 0 1 3 15.5v-11A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5V9",
    "M7.7 3v14",
    "M12.3 3v5",
    "M14 16.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
    "m15.8 15.8 2.2 2.2",
];

/// Four squares: all of something.
pub const GRID: &[&str] = &["M3.5 3.5h5v5h-5Z", "M11.5 3.5h5v5h-5Z", "M3.5 11.5h5v5h-5Z", "M11.5 11.5h5v5h-5Z"];

/// A speech bubble: messages.
pub const CHAT: &[&str] =
    &["M3 4.5A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5v8a1.5 1.5 0 0 1-1.5 1.5H8l-3.5 3v-3h0A1.5 1.5 0 0 1 3 12.5Z"];

pub const CHEVRON_DOWN: &[&str] = &["M5.5 8 10 12.5 14.5 8"];

pub const PLUS: &[&str] = &["M10 4.5v11", "M4.5 10h11"];

pub const CHEVRON_RIGHT: &[&str] = &["M8 5.5 12.5 10 8 14.5"];

/// A house: a board's overview.
pub const HOME: &[&str] =
    &["M3.5 8.5 10 3.5l6.5 5", "M5 7.5v8a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-8", "M8.5 16.5v-4.5h3v4.5"];

/// A ringed check: work items, Plane's "Work items" nav icon.
pub const WORK_ITEMS: &[&str] = &["M10 17a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z", "M7 10.2 9 12.2 13 8"];

/// The icon each kind of space shows when it has no emoji.
pub fn space_kind(kind: models::space::SpaceKind) -> &'static [&'static str] {
    use models::space::SpaceKind;
    match kind {
        SpaceKind::Pages => PAGE,
        SpaceKind::Todo => WORK_ITEMS,
        SpaceKind::Wiki => WIKI,
        SpaceKind::Study => STUDY,
        SpaceKind::Diagram => DIAGRAM,
        SpaceKind::Draw => DRAW,
        SpaceKind::Slides => SLIDES,
        SpaceKind::App => APP,
        SpaceKind::Latex => LATEX,
    }
}

/// A screen on a stand, with bars on it: slide spaces.
pub const SLIDES: &[&str] = &[
    "M2.5 3.5h15",
    "M3.5 3.5V12a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1V3.5",
    "M10 13v3.5",
    "M7 16.5h6",
    "M7 10V8.5",
    "M10 10V6.5",
    "M13 10V7.5",
];

/// A triangle pointing right: present, play.
pub const PLAY: &[&str] = &["M6.5 4.5v11l9-5.5Z"];

/// Two bars: pause.
pub const PAUSE: &[&str] = &["M7 4.5v11", "M13 4.5v11"];

/// A chevron pointing left: back, the slide before.
pub const CHEVRON_LEFT: &[&str] = &["M12 5.5 7.5 10 12 14.5"];

/// Four corners pointing in: leave full screen.
pub const SHRINK: &[&str] = &["M7.5 3.5v4h-4", "M16.5 7.5h-4v-4", "M12.5 16.5v-4h4", "M3.5 12.5h4v4"];

/// A card with lines of text and a speech tail: speaker notes, the
/// presenter view.
pub const NOTES: &[&str] = &["M3.5 4.5h13v9h-7l-3.5 3v-3h-2.5Z", "M6.5 7.5h7", "M6.5 10.5h4.5"];

/// A dot with waves either side: presenting live.
pub const LIVE: &[&str] = &[
    "M10 11a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z",
    "M7 7a4.2 4.2 0 0 0 0 6",
    "M13 7a4.2 4.2 0 0 1 0 6",
    "M4.5 4.5a8 8 0 0 0 0 11",
    "M15.5 4.5a8 8 0 0 1 0 11",
];

/// Two boxes joined by an elbowed line: diagrams.
pub const DIAGRAM: &[&str] = &["M3 3.5h5.5v4.5H3Z", "M11.5 12h5.5v4.5h-5.5Z", "M5.75 8v6.25h5.75"];

/// A pencil drawing a wavy line: draw spaces.
pub const DRAW: &[&str] = &[
    "M12.6 3.4a1.4 1.4 0 0 1 2 0l1 1a1.4 1.4 0 0 1 0 2L8.5 13.5 5.5 14.5l1-3Z",
    "M11.25 4.75l3 3",
    "M3 17.5c1.5-1.2 2.8-1.2 4 0s2.5 1.2 4 0 2.8-1.2 4 0",
];

/// A chisel-tipped marker: the highlighter.
pub const HIGHLIGHTER: &[&str] = &["M12.5 3.5l4 4-6.5 6.5-4-4Z", "M6 10l-1.5 4.5 1 1L10 14", "M3 17.5h6"];

/// An eraser, tilted: rubbing strokes out.
pub const ERASER: &[&str] = &[
    "M11.5 3.8a1.5 1.5 0 0 1 2.1 0l2.6 2.6a1.5 1.5 0 0 1 0 2.1L9 15.7H6.2l-2.4-2.4a1.5 1.5 0 0 1 0-2.1Z",
    "M7.6 7.7l4.7 4.7",
    "M9 15.7h7.5",
];

/// An open hand: moving around without drawing.
pub const HAND: &[&str] = &[
    "M7 9.5V4.75a1.25 1.25 0 0 1 2.5 0V9",
    "M9.5 8.5V3.75a1.25 1.25 0 0 1 2.5 0V9",
    "M12 8.75V5a1.25 1.25 0 0 1 2.5 0v6.5a5.5 5.5 0 0 1-5.5 5.5h-.5a5 5 0 0 1-4-2l-2.3-3.1a1.3 1.3 0 0 1 2-1.6L7 11.5",
];

/// A bar: less, zoom out.
pub const MINUS: &[&str] = &["M4.5 10h11"];

/// A window with code brackets in it: a custom app.
pub const APP: &[&str] = &[
    "M3 4.5A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 15.5Z",
    "M3 6.75h14",
    "M8 9.75 6 11.75l2 2",
    "M12 9.75l2 2-2 2",
];

/// A page with a folded corner: pages.
pub const PAGE: &[&str] = &[
    "M5.5 2.5h6l3.5 3.5v10a1.5 1.5 0 0 1-1.5 1.5h-8A1.5 1.5 0 0 1 4 16V4a1.5 1.5 0 0 1 1.5-1.5Z",
    "M11.5 2.5V6H15",
    "M7 10h6",
    "M7 13h4",
];

/// An open book: wikis.
pub const WIKI: &[&str] = &[
    "M10 5.5C8.5 4.3 6.5 3.75 3.5 3.75v11c3 0 5 .55 6.5 1.75",
    "M10 5.5c1.5-1.2 3.5-1.75 6.5-1.75v11c-3 0-5 .55-6.5 1.75",
    "M10 5.5v11",
];

/// A mortarboard: study spaces.
pub const STUDY: &[&str] =
    &["M10 4 2.5 7.5 10 11l7.5-3.5Z", "M5.5 9.2v3.6c1.1 1.3 2.7 2 4.5 2s3.4-.7 4.5-2V9.2", "M17.5 7.5v4"];

/// Two stacked cards: a flash card deck.
pub const DECK: &[&str] = &[
    "M4.5 7.5a1.5 1.5 0 0 1 1.5-1.5h8a1.5 1.5 0 0 1 1.5 1.5v7a1.5 1.5 0 0 1-1.5 1.5H6a1.5 1.5 0 0 1-1.5-1.5Z",
    "M7 3.5h7.5A2 2 0 0 1 16.5 5.5V12",
    "M7.5 11h5",
];

/// Arrows going round: flipping a card, studying again.
pub const FLIP: &[&str] =
    &["M15.5 8A6 6 0 0 0 4.7 6.5", "M4.5 3.5v3h3", "M4.5 12A6 6 0 0 0 15.3 13.5", "M15.5 16.5v-3h-3"];

/// A clock with an arrow round it: history.
pub const HISTORY: &[&str] = &["M3.5 10a6.5 6.5 0 1 0 1.9-4.6", "M3.5 3.5v3.5H7", "M10 6.5V10l2.5 1.5"];

/// `#`: a text channel.
pub const HASH: &[&str] = &["M8 3.5 6.5 16.5", "M13.5 3.5 12 16.5", "M4 7.5h12.5", "M3.5 12.5H16"];

/// A speaker: a voice channel.
pub const SPEAKER: &[&str] = &[
    "M3.5 8v4a1 1 0 0 0 1 1h2.5l4 3.5v-13L7 7H4.5a1 1 0 0 0-1 1Z",
    "M14 7.5a3.5 3.5 0 0 1 0 5",
    "M16 5.5a6.5 6.5 0 0 1 0 9",
];

pub const MIC: &[&str] = &[
    "M10 12.5a2.5 2.5 0 0 0 2.5-2.5V5a2.5 2.5 0 0 0-5 0v5a2.5 2.5 0 0 0 2.5 2.5Z",
    "M5 9.5a5 5 0 0 0 10 0",
    "M10 14.5V17",
];

/// A crossed-out microphone: muted.
pub const MIC_OFF: &[&str] = &[
    "M12.5 8.5V5a2.5 2.5 0 0 0-4.9-.7",
    "M7.5 7.5V10a2.5 2.5 0 0 0 4 2",
    "M5 9.5a5 5 0 0 0 8.4 3.7",
    "M15 9.5a5 5 0 0 1-.3 1.7",
    "M10 14.5V17",
    "M3.5 3.5l13 13",
];

/// A hung-up handset: leave the voice channel.
pub const HANG_UP: &[&str] = &[
    "M2.8 11.6c-.4-.9-.1-1.9.8-2.4C5.5 8.1 7.7 7.5 10 7.5s4.5.6 6.4 1.7c.9.5 1.2 1.5.8 2.4l-.5 1a1.2 1.2 0 0 1-1.5.6l-2.3-.9a1.2 1.2 0 0 1-.7-1.1V10a8 8 0 0 0-4.4 0v1.2c0 .5-.3.9-.7 1.1l-2.3.9a1.2 1.2 0 0 1-1.5-.6Z",
];

/// A monitor: sharing your screen.
pub const SCREEN: &[&str] =
    &["M3.5 4.5h13a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1Z", "M7 17.5h6", "M10 14.5v3"];

/// Headphones: hearing the call; crossed out, deafened.
pub const HEADPHONES: &[&str] = &[
    "M3.5 14v-3.5a6.5 6.5 0 0 1 13 0V14",
    "M3.5 12.5h2a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1h-1a1 1 0 0 1-1-1Z",
    "M16.5 12.5h-2a1 1 0 0 0-1 1v2.5a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1Z",
];
pub const HEADPHONES_OFF: &[&str] = &[
    "M3.5 14v-3.5a6.5 6.5 0 0 1 11-4.7",
    "M16.3 9a6.5 6.5 0 0 1 .2 1.5V14",
    "M3.5 12.5h2a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1h-1a1 1 0 0 1-1-1Z",
    "M16.5 12.5h-2a1 1 0 0 0-1 1v2.5a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1Z",
    "M3.5 3.5l13 13",
];

/// Corners pulled out: full screen.
pub const EXPAND: &[&str] = &["M3.5 7.5v-4h4", "M12.5 3.5h4v4", "M16.5 12.5v4h-4", "M7.5 16.5h-4v-4"];

/// Rows: the list layout.
pub const LIST: &[&str] = &["M7 5.5h9.5", "M7 10h9.5", "M7 14.5h9.5", "M3.5 5.5h.01", "M3.5 10h.01", "M3.5 14.5h.01"];

/// Columns of cards: the kanban layout.
pub const KANBAN: &[&str] = &["M3.5 3.5h3.5v13H3.5Z", "M8.25 3.5h3.5v9h-3.5Z", "M13 3.5h3.5v6H13Z"];

pub const TRASH: &[&str] = &[
    "M3.5 5.5h13",
    "M8 5.5V4a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5",
    "M5 5.5l.8 10.1a1.5 1.5 0 0 0 1.5 1.4h5.4a1.5 1.5 0 0 0 1.5-1.4L15 5.5",
];

/// A bell: notifications.
pub const BELL: &[&str] = &["M5 13.5V9a5 5 0 0 1 10 0v4.5l1.5 1.5h-13Z", "M8.25 17a1.9 1.9 0 0 0 3.5 0"];
/// A bell struck through: no notifications.
pub const BELL_OFF: &[&str] =
    &["M7 4.6A5 5 0 0 1 15 9v4", "M5 8.2V13.5L3.5 15h11.5", "M8.25 17a1.9 1.9 0 0 0 3.5 0", "M3 3l14 14"];
/// A pushpin: pinned messages.
pub const PIN: &[&str] = &["M7.5 3.5h5l-.75 5 2.75 2.5v1.5h-9V11l2.75-2.5Z", "M10 12.5v4.5"];
/// A pencil: edit.
pub const PENCIL: &[&str] = &["M12.5 4.5l3 3L7 16H4v-3Z", "M10.5 6.5l3 3"];

/// A calendar: due dates.
pub const CALENDAR: &[&str] = &[
    "M4.5 4.5h11a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1Z",
    "M3.5 8.5h13",
    "M7 3v3",
    "M13 3v3",
];

/// A person outline: no one assigned.
pub const PERSON: &[&str] =
    &["M10 10a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z", "M4.5 16.5c.6-2.6 2.8-4.25 5.5-4.25s4.9 1.65 5.5 4.25"];

pub const CLOSE: &[&str] = &["M5.5 5.5l9 9", "M14.5 5.5l-9 9"];

/// Share: a box with an arrow out of its top, as iOS and macOS draw it.
pub const SHARE: &[&str] = &[
    "M10 2.5v10",
    "M6.5 6 10 2.5 13.5 6",
    "M7 8.5H5.5a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-7a1 1 0 0 0-1-1H13",
];

/// A tick: done, copied.
pub const CHECK: &[&str] = &["M4.5 10.5 8 14l7.5-8"];

/// Three dots in a row: more actions.
pub const DOTS: &[&str] = &["M5 10h.01", "M10 10h.01", "M15 10h.01"];

/// Two overlapping sheets: duplicate.
/// A page with a stamp in its corner: a template, or one made from it.
pub const TEMPLATE: &[&str] = &[
    "M12 17.5H5.5A1.5 1.5 0 0 1 4 16V4a1.5 1.5 0 0 1 1.5-1.5h9A1.5 1.5 0 0 1 16 4v6",
    "M7 6.5h6",
    "M7 9.5h4",
    "M13 13v5",
    "M10.5 15.5h5",
];

pub const COPY: &[&str] = &[
    "M7.5 7.5h8a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1Z",
    "M4.5 12.5h-.5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h7.5a1 1 0 0 1 1 1v.5",
];

/// An arrow curling back: put back, restore.
pub const RESTORE: &[&str] = &["M4 4.5v4h4", "M4.6 8.5A6 6 0 1 1 4.5 12"];

/// A gear: account settings.
pub const GEAR: &[&str] = &[
    "M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
    "M8.6 3.2 8.3 4.8a5.5 5.5 0 0 0-1.6.9l-1.5-.6-1.4 2.4 1.2 1a5.6 5.6 0 0 0 0 1.9l-1.2 1 1.4 2.4 1.5-.6a5.5 5.5 0 0 0 1.6.9l.3 1.6h2.8l.3-1.6a5.5 5.5 0 0 0 1.6-.9l1.5.6 1.4-2.4-1.2-1a5.6 5.6 0 0 0 0-1.9l1.2-1-1.4-2.4-1.5.6a5.5 5.5 0 0 0-1.6-.9l-.3-1.6Z",
];

/// Sliders: preferences.
pub const SLIDERS: &[&str] = &["M3.5 6h6", "M13.5 6h3", "M3.5 14h3", "M10.5 14h6", "M11.5 4v4", "M8.5 12v4"];

/// A shield: roles and permissions.
pub const SHIELD: &[&str] =
    &["M10 2.5 4 5v4.5c0 3.7 2.6 6.7 6 8 3.4-1.3 6-4.3 6-8V5l-6-2.5Z", "m7.5 10 1.8 1.8 3.2-3.6"];

/// A painter's palette: how a board looks.
pub const PALETTE: &[&str] = &[
    "M10 2.5a7.5 7.5 0 0 0 0 15c1 0 1.5-.6 1.5-1.4 0-.4-.2-.7-.4-1-.3-.3-.4-.6-.4-1 0-.8.6-1.4 1.4-1.4h1.7a3.7 3.7 0 0 0 3.7-3.7C17.5 5.4 14.1 2.5 10 2.5Z",
    "M6.3 9.6h.01",
    "M8.4 6.3h.01",
    "M12.1 6.1h.01",
    "M14.2 9h.01",
];

/// A picture: a board's image or background.
pub const IMAGE: &[&str] = &[
    "M4 3.5h12a.5.5 0 0 1 .5.5v12a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5V4a.5.5 0 0 1 .5-.5Z",
    "M7.5 8.5a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z",
    "m16.5 12.5-4-4-9 8",
];

/// A globe: who can find a board.
pub const GLOBE: &[&str] = &[
    "M10 17.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15Z",
    "M2.5 10h15",
    "M10 2.5c1.9 2 2.9 4.6 2.9 7.5s-1 5.5-2.9 7.5c-1.9-2-2.9-4.6-2.9-7.5s1-5.5 2.9-7.5Z",
];

/// A paper plane: send.
pub const SEND: &[&str] = &["M16.5 3.5 3.5 8.5l5.5 2.5 2.5 5.5Z", "M16.5 3.5 9 11"];

/// A flag on a pole: reporting something.
pub const FLAG: &[&str] = &["M4.5 17.5v-14", "M4.5 3.5h10l-2.5 3.5 2.5 3.5h-10"];

/// A triangle with a mark: something that can't be undone.
pub const ALERT: &[&str] = &["M10 3 2.5 16.5h15L10 3Z", "M10 8.5v3.5", "M10 14.5h.01"];

/// An open eye: who can see something.
/// A smiling face: a space's icon, to change it to an emoji.
pub const SMILE: &[&str] =
    &["M10 17.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15Z", "M6.75 11.5a4 4 0 0 0 6.5 0", "M7.5 8h.01", "M12.5 8h.01"];

pub const EYE: &[&str] = &[
    "M1.75 10S4.75 4.5 10 4.5 18.25 10 18.25 10 15.25 15.5 10 15.5 1.75 10 1.75 10Z",
    "M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
];

/// A padlock: private.
pub const LOCK: &[&str] =
    &["M5.5 9h9a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z", "M7 9V6.5a3 3 0 0 1 6 0V9"];

/// A plug: MCP, other tools connecting in.
pub const PLUG: &[&str] = &["M7 2.5v4", "M13 2.5v4", "M5 6.5h10v3a5 5 0 0 1-10 0v-3Z", "M10 14.5v3"];

/// A key: access tokens.
pub const KEY: &[&str] = &["M7 13a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z", "M9.5 9.5h8", "M15 9.5V12", "M17.5 9.5V11.5"];

/// A door with an arrow out: log out.
pub const LOG_OUT: &[&str] = &["M8 16.5H5a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1h3", "M13 13.5 16.5 10 13 6.5", "M16.5 10h-9"];

/// A tray: the inbox, for what happened on your boards.
pub const INBOX: &[&str] = &[
    "M3.5 11.5h3.75l1.25 2h3l1.25-2h3.75",
    "M5.6 4.5h8.8a1 1 0 0 1 .95.68l1.65 5.07v4.75a1 1 0 0 1-1 1h-12a1 1 0 0 1-1-1v-4.75l1.65-5.07a1 1 0 0 1 .95-.68Z",
];

/// Two stacked cards: posts.
pub const POSTS: &[&str] = &[
    "M4.5 3.5h11a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1Z",
    "M4.5 11.5h11a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1Z",
];

/// A tag with a hole: labels.
pub const TAG: &[&str] = &["M3.5 3.5h6.2l7 7a1.5 1.5 0 0 1 0 2.1l-4.1 4.1a1.5 1.5 0 0 1-2.1 0l-7-7Z", "M7 7.01V7"];

/// A funnel: filters.
pub const FILTER: &[&str] = &["M3.5 4.5h13l-5 6v5l-3-1.5v-3.5Z"];

/// A magnifying glass: search.
pub const SEARCH: &[&str] = &["M9 15a6 6 0 1 0 0-12 6 6 0 0 0 0 12Z", "M16.5 16.5 13.3 13.3"];

/// Two links of a chain: a link, to copy.
pub const LINK: &[&str] = &[
    "M8.5 11.5a3.5 3.5 0 0 0 5 .3l2.5-2.5a3.5 3.5 0 0 0-5-5l-1.4 1.4",
    "M11.5 8.5a3.5 3.5 0 0 0-5-.3L4 10.7a3.5 3.5 0 0 0 5 5l1.4-1.4",
];

/// An arrow out of a box: open in its own page.
pub const LINK_OUT: &[&str] =
    &["M11.5 3.5h5v5", "M16.5 3.5 9.5 10.5", "M14.5 11.5v4a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1h4"];

/// An arrow pointer: selecting, in the diagram editor.
pub const POINTER: &[&str] = &["M5 3.5 15 9l-4.25 1.25L8.5 15Z", "M10.75 10.25 14.5 15"];

/// A line with an arrowhead: drawing arrows.
pub const ARROW_LINE: &[&str] = &["M4 16 15.5 4.5", "M9.5 4.5h6v6"];

/// Two arrows, up and down: swap the ends of something.
pub const SWAP: &[&str] = &["M7 16.5v-13", "M4 6.5l3-3 3 3", "M13 3.5v13", "M10 13.5l3 3 3-3"];

/// Two squares, the front one solid-edged: bring to front.
pub const TO_FRONT: &[&str] = &["M3.5 3.5h7v7h-7Z", "M9.5 13v3.5h7v-7H13"];

/// Two squares, the back one solid-edged: send to back.
pub const TO_BACK: &[&str] = &["M9.5 9.5h7v7h-7Z", "M10.5 7V3.5h-7v7H7"];

/// A curved arrow back: undo.
pub const UNDO: &[&str] = &["M7 4.5 3.5 8 7 11.5", "M3.5 8h8a4.5 4.5 0 0 1 0 9H8"];

/// A curved arrow on: redo.
pub const REDO: &[&str] = &["M13 4.5 16.5 8 13 11.5", "M16.5 8h-8a4.5 4.5 0 0 0 0 9H12"];

/// Four corners: fit to the screen.
pub const FIT: &[&str] = &["M3.5 7.5v-4h4", "M12.5 3.5h4v4", "M16.5 12.5v4h-4", "M7.5 16.5h-4v-4"];

/// Two arrows out along a diagonal (Material's OpenInFull): fit to the
/// width, beside an `EXPAND` button (the LaTeX PDF's toolbar).
pub const FIT_WIDTH: &[&str] = &["M11.5 3.5h5v5", "M8.5 16.5h-5v-5", "M16.5 3.5l-13 13"];

/// An arrow down onto a tray: download.
pub const DOWNLOAD: &[&str] = &["M10 3.5v9", "M6 8.5l4 4 4-4", "M3.5 13.5v2a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-2"];

/// A paper clip: attach a file.
pub const PAPERCLIP: &[&str] =
    &["m15.5 9.5-5.8 5.8a3.5 3.5 0 0 1-5-5l6.2-6.2a2.3 2.3 0 0 1 3.3 3.3l-6.2 6.2a1.2 1.2 0 0 1-1.7-1.7l5.6-5.6"];

/// A page with its corner folded: a file.
pub const FILE: &[&str] =
    &["M11.5 2.5h-6A1.5 1.5 0 0 0 4 4v12a1.5 1.5 0 0 0 1.5 1.5h9A1.5 1.5 0 0 0 16 16V7Z", "M11.5 2.5V7H16"];

/// A page with a square root sign on it: LaTeX spaces and documents.
pub const LATEX: &[&str] = &[
    "M5.5 2.5h6l3.5 3.5v10a1.5 1.5 0 0 1-1.5 1.5h-8A1.5 1.5 0 0 1 4 16V4a1.5 1.5 0 0 1 1.5-1.5Z",
    "M11.5 2.5V6H15",
    "M6.5 11.5h1l1.5 3 2-6.5h2.5",
];

/// An open book: a LaTeX space's library of references.
pub const BOOK: &[&str] =
    &["M10 5.5C8.5 4.3 6.5 3.8 3 4v11c3.5-.2 5.5.3 7 1.5 1.5-1.2 3.5-1.7 7-1.5V4c-3.5-.2-5.5.3-7 1.5Z", "M10 5.5v11"];

/// A folder: folders in a LaTeX document's files.
pub const FOLDER: &[&str] = &["M2.5 5.5a1 1 0 0 1 1-1h4l1.5 1.5h7.5a1 1 0 0 1 1 1V15a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1Z"];

/// An arrow up out of a tray: uploading.
pub const UPLOAD: &[&str] = &["M10 12.5v-9", "M6 7.5l4-4 4 4", "M3.5 13.5v2a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-2"];

/// Apple's logo, from Simple Icons (CC0): one path in a 24×24 box, unlike
/// the icons above. For "Continue with Apple" (Apple's own style) and the
/// download page's Mac card. So not in the Windows and Linux apps, which
/// have neither.
#[cfg(any(not(feature = "native"), target_os = "ios", all(feature = "desktop", target_os = "macos")))]
pub const APPLE_LOGO: &str = "M12.152 6.896c-.948 0-2.415-1.078-3.96-1.04-2.04.027-3.91 1.183-4.961 3.014-2.117 3.675-.546 9.103 1.519 12.09 1.013 1.454 2.208 3.09 3.792 3.039 1.52-.065 2.09-.987 3.935-.987 1.831 0 2.35.987 3.96.948 1.637-.026 2.676-1.48 3.676-2.948 1.156-1.688 1.636-3.325 1.662-3.415-.039-.013-3.182-1.221-3.22-4.857-.026-3.04 2.48-4.494 2.597-4.559-1.429-2.09-3.623-2.324-4.39-2.376-2-.156-3.675 1.09-4.61 1.09zM15.53 3.83c.843-1.012 1.4-2.427 1.245-3.83-1.207.052-2.662.805-3.532 1.818-.78.896-1.454 2.338-1.273 3.714 1.338.104 2.715-.688 3.559-1.701";
