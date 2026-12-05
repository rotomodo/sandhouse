//! The icons a diagram's icon shapes can show (`models::diagram::ICONS`
//! names them): line drawings on a 20×20 grid, like the app's own
//! (`components::icon`), drawn in the shape's line color; and the pages the
//! picker shows them in (`GROUPS`).

use crate::components::icon;

/// A page of the picker's icons: a field's, or the ones that fit no field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconGroup {
    /// What it's kept as (`stored`), so the picker opens on it again.
    pub key: &'static str,
    pub title: &'static str,
    pub icons: &'static [&'static str],
}

/// The picker's pages, flipped through with its arrows. Between them,
/// every icon in `models::diagram::ICONS`, each once.
pub const GROUPS: &[IconGroup] = &[
    IconGroup {
        key: "system-design",
        title: "System design icons",
        icons: &[
            "server",
            "database",
            "storage",
            "cloud",
            "globe",
            "user",
            "users",
            "laptop",
            "phone",
            "lock",
            "key",
            "shield",
            "mail",
            "queue",
            "function",
            "gear",
            "file",
            "chart",
            "cart",
            "bell",
            "bolt",
            "cache",
            "api",
            "container",
        ],
    },
    IconGroup {
        key: "science",
        title: "Science icons",
        icons: &[
            "atom",
            "flask",
            "beaker",
            "test-tube",
            "microscope",
            "dna",
            "molecule",
            "magnet",
            "telescope",
            "planet",
            "thermometer",
            "leaf",
            "cell",
            "wave",
            "drop",
            "sun",
        ],
    },
    IconGroup {
        key: "engineering",
        title: "Engineering icons",
        icons: &[
            "wrench", "hammer", "ruler", "compass", "cog", "chip", "battery", "plug", "circuit", "antenna", "valve",
            "factory", "robot", "hard-hat", "beam", "spring",
        ],
    },
    IconGroup {
        key: "business",
        title: "Business icons",
        icons: &[
            "briefcase",
            "building",
            "calendar",
            "clock",
            "money",
            "pie",
            "trend",
            "target",
            "presentation",
            "folder",
            "clipboard",
            "lightbulb",
            "trophy",
            "megaphone",
            "receipt",
        ],
    },
    IconGroup {
        key: "misc",
        title: "Misc icons",
        icons: &[
            "star",
            "heart",
            "home",
            "pin",
            "flag",
            "check",
            "cross",
            "warning",
            "info",
            "question",
            "chat",
            "search",
            "link",
            "tag",
            "hourglass",
            "book",
            "graduation",
            "pencil",
            "camera",
            "photo",
            "music",
            "smile",
            "moon",
            "tree",
            "car",
            "plane",
            "truck",
        ],
    },
];

/// The group kept as `key`; the first for one that isn't (or no longer is)
/// a group.
pub fn group_at(key: Option<&str>) -> usize {
    key.and_then(|key| GROUPS.iter().position(|group| group.key == key)).unwrap_or(0)
}

/// The drawing for an icon's name; a box for one this app doesn't know
/// (from a newer one).
pub fn paths(name: &str) -> &'static [&'static str] {
    match name {
        "server" => &["M3 3.5h14v5H3z", "M3 11.5h14v5H3z", "M6 6h.01", "M6 14h.01", "M9 6h5", "M9 14h5"],
        "database" => &[
            "M3 5c0-1.4 3.1-2.5 7-2.5s7 1.1 7 2.5-3.1 2.5-7 2.5S3 6.4 3 5Z",
            "M3 5v10c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5V5",
            "M3 10c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5",
        ],
        "storage" => &["M2.5 11.5h15v4a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1z", "M2.5 11.5 5 4.5h10l2.5 7", "M14 14h.01"],
        "cloud" => &["M6 15.5a3.5 3.5 0 1 1 .6-6.95A5 5 0 0 1 16 9.5a3 3 0 0 1-.5 6Z"],
        "globe" => &[
            "M10 2.5a7.5 7.5 0 1 0 0 15 7.5 7.5 0 0 0 0-15Z",
            "M2.5 10h15",
            "M10 2.5c2 2 3 4.6 3 7.5s-1 5.5-3 7.5c-2-2-3-4.6-3-7.5s1-5.5 3-7.5Z",
        ],
        "user" => &[
            "M10 9a3.25 3.25 0 1 0 0-6.5A3.25 3.25 0 0 0 10 9Z",
            "M3.5 17.5c.6-3.2 3.2-5.25 6.5-5.25s5.9 2.05 6.5 5.25",
        ],
        "users" => icon::PEOPLE,
        "laptop" => &["M4 4.5h12v8H4z", "M2 15.5h16"],
        "phone" => &["M6.5 2.5h7a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1Z", "M9 15h2"],
        "lock" => &["M5 9h10v8.5H5z", "M7 9V6.5a3 3 0 0 1 6 0V9", "M10 12.5v2"],
        "key" => &["M6.5 10a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7Z", "M9 11l8-8", "M14 6l2 2", "M12 8l1.5 1.5"],
        "shield" => &["M10 2.5 16 5v5c0 3.8-2.6 6.4-6 7.5-3.4-1.1-6-3.7-6-7.5V5Z", "M7.5 10l2 2 3.5-4"],
        "mail" => &["M2.5 4.5h15v11h-15z", "M2.5 5l7.5 6 7.5-6"],
        "queue" => &["M2.5 7h15v6h-15z", "M6.5 7v6", "M10 7v6", "M13.5 7v6"],
        "function" => &["M7 17.5c1.5 0 2-1 2.3-2.5L11 5c.3-1.5.8-2.5 2.5-2.5", "M6.5 8.5h7"],
        "gear" => &[
            "M10 7a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z",
            "M10 2v2.5M10 15.5V18M2 10h2.5M15.5 10H18M4.3 4.3l1.8 1.8M13.9 13.9l1.8 1.8M4.3 15.7l1.8-1.8M13.9 6.1l1.8-1.8",
        ],
        "file" => &["M5 2.5h6.5L15 6v11.5H5z", "M11.5 2.5V6H15", "M7.5 10h5", "M7.5 13h5"],
        "chart" => &["M3 17h14", "M5.5 14V9", "M10 14V5", "M14.5 14v-3"],
        "cart" => &["M2.5 3h2l2 10h9.5l1.5-7H6", "M8 16.5h.01", "M15 16.5h.01"],
        "bell" => &["M5 13.5V9a5 5 0 0 1 10 0v4.5l1.5 2h-13Z", "M8.5 17.5h3"],
        "bolt" => &["M11 2 4.5 11H10l-1 7 6.5-9H10Z"],
        "cache" => &["M5 5h10v10H5z", "M8 2.5V5M12 2.5V5M8 15v2.5M12 15v2.5M2.5 8H5M2.5 12H5M15 8h2.5M15 12h2.5"],
        "api" => &["M7 5 3 10l4 5", "M13 5l4 5-4 5", "M11 4l-2 12"],
        "container" => &["M10 2.5 17 6v8l-7 3.5L3 14V6Z", "M3 6l7 3.5L17 6", "M10 9.5v8"],
        "atom" => &[
            "M18 10A8 3 0 1 0 2 10A8 3 0 1 0 18 10Z",
            "M14 16.93A8 3 60 1 0 6 3.07A8 3 60 1 0 14 16.93Z",
            "M6 16.93A8 3 120 1 0 14 3.07A8 3 120 1 0 6 16.93Z",
            "M10 10h.01",
        ],
        "flask" => {
            &["M7.5 2.5h5", "M8.5 2.5v5L3.6 15.9a1 1 0 0 0 .9 1.6h11a1 1 0 0 0 .9-1.6L11.5 7.5v-5", "M5.6 12.5h8.8"]
        }
        "beaker" => &["M3.5 3h13", "M5 3v12.5a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2V3", "M5 8h3", "M5 11h3", "M5 14h3"],
        "test-tube" => &["M6.5 2.5h7", "M8 2.5v12a2 2 0 0 0 4 0v-12", "M8 9.5h4"],
        "microscope" => &[
            "M7.6 2.6l2.6 1.2-3 6.4-2.6-1.2Z",
            "M8.9 7c3 .5 5.1 2.8 5.1 5.5 0 2-1 3.6-2.6 5",
            "M3.5 17.5h13",
            "M4.5 13.5h6",
        ],
        "dna" => &["M6 2.5c0 5 8 5 8 7.5s-8 2.5-8 7.5", "M14 2.5c0 5-8 5-8 7.5s8 2.5 8 7.5", "M7 4.5h6", "M7 15.5h6"],
        "molecule" => &[
            "M8 5a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z",
            "M3 14a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z",
            "M13 14a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z",
            "M8.9 6.9l-2.8 5.2",
            "M11.1 6.9l2.8 5.2",
            "M7 14h6",
        ],
        "magnet" => &["M4 3v7a6 6 0 0 0 12 0V3h-3.5v7a2.5 2.5 0 0 1-5 0V3Z", "M4 6.5h3.5", "M12.5 6.5H16"],
        "telescope" => &[
            "M2.5 11.5 14 6l1.6 3.4L4.1 15Z",
            "M9.6 12.7l-2.6 4.8",
            "M9.6 12.7l2.6 4.8",
            "M14.3 4.2l1.3-.6 2.3 4.9-1.3.6",
        ],
        "planet" => &[
            "M5.5 10a4.5 4.5 0 1 0 9 0 4.5 4.5 0 0 0-9 0Z",
            "M5.8 11.6C3.4 12.6 2 13.6 2.3 14.4c.5 1.3 4.6.8 9.2-1.2s7.4-4.5 6.9-5.8c-.3-.8-1.9-1-4.2-.5",
        ],
        "thermometer" => &["M8 12.5V4a2 2 0 0 1 4 0v8.5a3.5 3.5 0 1 1-4 0Z", "M10 8.5v6"],
        "leaf" => &["M4 16C4 8 9 3.5 16.5 3.5 16.5 11 12 16 4 16Z", "M4 16l7-7"],
        "cell" => &[
            "M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z",
            "M9 9a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0Z",
            "M6 13h.01",
            "M6.5 7h.01",
            "M13 14h.01",
        ],
        "wave" => &["M2.5 10c1.25-3.5 3.75-3.5 5 0s3.75 3.5 5 0 3.75-3.5 5 0"],
        "drop" => &["M10 2.5S4.5 8.5 4.5 12a5.5 5.5 0 0 0 11 0C15.5 8.5 10 2.5 10 2.5Z"],
        "sun" => &[
            "M6.5 10a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0Z",
            "M10 1.5v2M10 16.5v2M1.5 10h2M16.5 10h2M4 4l1.4 1.4M14.6 14.6 16 16M4 16l1.4-1.4M14.6 5.4 16 4",
        ],
        "wrench" => {
            &["M14.5 2.8a4 4 0 0 0-5.3 5L3 14a2.1 2.1 0 0 0 3 3l6.2-6.2a4 4 0 0 0 5-5.3l-2.4 2.4-2.6-.4-.4-2.6Z"]
        }
        "hammer" => &["M11.4 2.9 17.1 8.6 14.6 11.1 8.9 5.4Z", "M11.7 8.3 3 17"],
        "ruler" => &["M2.5 13.5 13.5 2.5l4 4-11 11Z", "M5 11l1.5 1.5", "M7.5 8.5l2.5 2.5", "M10 6l1.5 1.5"],
        "compass" => &[
            "M10 2.5v2",
            "M8.5 6a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0Z",
            "M9.3 7.4 4.5 17.5",
            "M10.7 7.4l4.8 10.1",
            "M6.2 14c2.4 1 5.2 1 7.6 0",
        ],
        "cog" => &[
            "M15.9 8.08 17.81 8.29 17.81 11.71 15.9 11.92 15.52 12.81 16.74 14.31 14.31 16.74 12.81 15.52 11.92 15.9 11.71 17.81 8.29 17.81 8.08 15.9 7.19 15.52 5.69 16.74 3.26 14.31 4.48 12.81 4.1 11.92 2.19 11.71 2.19 8.29 4.1 8.08 4.48 7.19 3.26 5.69 5.69 3.26 7.19 4.48 8.08 4.1 8.29 2.19 11.71 2.19 11.92 4.1 12.81 4.48 14.31 3.26 16.74 5.69 15.52 7.19Z",
            "M7.5 10a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0Z",
        ],
        "chip" => &[
            "M5.5 5.5h9v9h-9z",
            "M8 8h4v4H8z",
            "M8 2.5v3M12 2.5v3M8 14.5v3M12 14.5v3M2.5 8h3M2.5 12h3M14.5 8h3M14.5 12h3",
        ],
        "battery" => &["M2.5 6.5h13v7h-13z", "M15.5 8.5h2v3h-2", "M5 9v2", "M8 9v2"],
        "plug" => &["M7 2.5v4", "M13 2.5v4", "M5 6.5h10v3a5 5 0 0 1-10 0Z", "M10 14.5v3"],
        "circuit" => &["M1.5 10h3L6 6.5l2 7 2-7 2 7 2-7 1.5 3.5h3"],
        "antenna" => &[
            "M10 9v8.5",
            "M7.5 17.5h5",
            "M10 9h.01",
            "M7 5.5a5 5 0 0 0 0 7",
            "M13 5.5a5 5 0 0 1 0 7",
            "M4.5 3a8.5 8.5 0 0 0 0 12",
            "M15.5 3a8.5 8.5 0 0 1 0 12",
        ],
        "valve" => &["M3 7v6l14-6v6Z", "M10 10V5", "M7.5 4h5"],
        "factory" => &["M2.5 17.5V9l4 2.5V9l4 2.5V9l4 2.5V3.5h3v14Z", "M5.5 14.5h1", "M9.5 14.5h1"],
        "robot" => &[
            "M4.5 6.5h11v9h-11z",
            "M10 3.5v3",
            "M7.5 10h.01",
            "M12.5 10h.01",
            "M8 13h4",
            "M2.5 10v2.5",
            "M17.5 10v2.5",
        ],
        "hard-hat" => &["M3 14.5a7 7 0 0 1 14 0", "M2 14.5h16v2H2z", "M8.5 7.7V5.5h3v2.2"],
        "beam" => &["M4 3h12v3h-4.5v8H16v3H4v-3h4.5V6H4Z"],
        "spring" => &["M10 2v2", "M10 4 5 6l10 2-10 2 10 2-10 2 5 2", "M10 16v2"],
        "briefcase" => &["M2.5 6.5h15v10h-15z", "M7 6.5v-2a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2", "M2.5 11h15"],
        "building" => &[
            "M4 17.5v-14h8v14",
            "M12 8.5h4v9",
            "M2.5 17.5h15",
            "M6.5 6.5h.01M9.5 6.5h.01M6.5 9.5h.01M9.5 9.5h.01M6.5 12.5h.01M9.5 12.5h.01",
        ],
        "calendar" => &[
            "M3 4.5h14v13H3z",
            "M3 8.5h14",
            "M7 2.5v4",
            "M13 2.5v4",
            "M7 12h.01M10 12h.01M13 12h.01M7 15h.01M10 15h.01",
        ],
        "clock" => &["M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z", "M10 6v4l3 2"],
        "money" => &["M2 5.5h16v9H2z", "M7.5 10a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0Z", "M4.5 10h.01", "M15.5 10h.01"],
        "pie" => &["M8.5 4.5a7 7 0 1 0 7 7h-7Z", "M10.5 2.5a7 7 0 0 1 7 7h-7Z"],
        "trend" => &["M2.5 14.5l5-5 3 3 7-7", "M13 5.5h4.5V10"],
        "target" => &[
            "M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z",
            "M5.5 10a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0-9 0Z",
            "M10 10h.01",
        ],
        "presentation" => &["M2.5 3.5h15v10h-15z", "M10 13.5V16", "M7 17.5l3-1.5 3 1.5", "M5.5 10.5l3-3 2 2 4-4"],
        "folder" => &["M2.5 5a1 1 0 0 1 1-1h4l2 2h7a1 1 0 0 1 1 1v8.5a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1Z"],
        "clipboard" => &["M5 4h10v13.5H5z", "M7.5 2.5h5v3h-5z", "M7.5 9.5h5", "M7.5 12.5h5"],
        "lightbulb" => &["M7.5 14.5c0-1.5-3-3.2-3-6.5a5.5 5.5 0 0 1 11 0c0 3.3-3 5-3 6.5Z", "M8 17.5h4"],
        "trophy" => &[
            "M6 3h8v5a4 4 0 0 1-8 0Z",
            "M6 5H3.5c0 2.5 1 3.5 2.7 3.8",
            "M14 5h2.5c0 2.5-1 3.5-2.7 3.8",
            "M10 12v3",
            "M6.5 17.5h7l-.5-2.5h-6Z",
        ],
        "megaphone" => &["M3 8v4h3l8 4V4L6 8Z", "M6 12l1 5h2l-.7-4.5", "M16.5 8.5v3"],
        "receipt" => {
            &["M4.5 2.5h11v15l-2-1.3-1.8 1.3-1.7-1.3-1.7 1.3-1.8-1.3-2 1.3Z", "M7.5 7h5", "M7.5 10h5", "M7.5 13h3"]
        }
        "star" => &["M10 2.6 12 7.85 17.61 8.13 13.23 11.65 14.7 17.07 10 14 5.3 17.07 6.77 11.65 2.39 8.13 8 7.85Z"],
        "heart" => &["M10 16.5S2.5 12 2.5 7a4 4 0 0 1 7.5-2 4 4 0 0 1 7.5 2c0 5-7.5 9.5-7.5 9.5Z"],
        "home" => &["M2.5 9.5 10 3l7.5 6.5", "M4.5 8v9.5h11V8", "M8.5 17.5v-5h3v5"],
        "pin" => &[
            "M10 17.5s-5.5-5.2-5.5-9.5a5.5 5.5 0 0 1 11 0c0 4.3-5.5 9.5-5.5 9.5Z",
            "M8 8a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z",
        ],
        "flag" => &["M4.5 17.5V3", "M4.5 3.5h10l-2 3.5 2 3.5h-10"],
        "check" => &["M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z", "M6.5 10.2 9 12.7l4.5-5"],
        "cross" => &["M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z", "M7 7l6 6", "M13 7l-6 6"],
        "warning" => &["M10 3 18 16.5H2Z", "M10 8v4", "M10 14.5h.01"],
        "info" => &["M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z", "M10 9v5", "M10 6.5h.01"],
        "question" => &[
            "M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z",
            "M7.8 7.8a2.3 2.3 0 0 1 4.4.9c0 1.5-2.2 2-2.2 3.3",
            "M10 14.5h.01",
        ],
        "chat" => &["M3 4h14v9.5H9l-4 3.5v-3.5H3Z"],
        "search" => &["M3 8.5a5.5 5.5 0 1 0 11 0a5.5 5.5 0 1 0-11 0Z", "M12.5 12.5 17 17"],
        "link" => &[
            "M8.5 11.5a3 3 0 0 0 4.2 0l3-3a3 3 0 0 0-4.2-4.2l-1 1",
            "M11.5 8.5a3 3 0 0 0-4.2 0l-3 3a3 3 0 0 0 4.2 4.2l1-1",
        ],
        "tag" => &["M2.5 2.5h7l8 8-7 7-8-8Z", "M6 6h.01"],
        "hourglass" => &["M5 2.5h10", "M5 17.5h10", "M6 2.5V5l4 5 4-5V2.5", "M6 17.5V15l4-5 4 5v2.5"],
        "book" => {
            &["M10 5.5C8.5 4 6 3.5 2.5 3.5v12c3.5 0 6 .5 7.5 2 1.5-1.5 4-2 7.5-2v-12c-3.5 0-6 .5-7.5 2Z", "M10 5.5v12"]
        }
        "graduation" => &["M10 4 1.5 8 10 12l8.5-4Z", "M5 9.7V14c1.5 1.5 3.3 2 5 2s3.5-.5 5-2V9.7", "M18.5 8v5"],
        "pencil" => &["M13.5 3.5l3 3L7 16l-4 1 1-4Z", "M11.5 5.5l3 3"],
        "camera" => &["M2.5 6.5H6L7.5 4h5L14 6.5h3.5v10h-15z", "M7 11a3 3 0 1 0 6 0a3 3 0 1 0-6 0Z"],
        "photo" => &["M2.5 4h15v12h-15z", "M2.5 13l4-4 3.5 3.5 2.5-2.5 5 5", "M13.5 7h.01"],
        "music" => {
            &["M7.5 15V4.5l9-2V13", "M3.5 15a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z", "M12.5 13a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z"]
        }
        "smile" => &[
            "M2.5 10a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0Z",
            "M7 12c1.5 1.8 4.5 1.8 6 0",
            "M7.5 8h.01",
            "M12.5 8h.01",
        ],
        "moon" => &["M16.5 12.5A7 7 0 1 1 7.5 3.5a5.5 5.5 0 0 0 9 9Z"],
        "tree" => &["M10 17.5v-4", "M10 2.5 4.5 10h3L5 13.5h10L12.5 10h3Z"],
        "car" => &[
            "M3.5 14h-1v-4l2-4.5h11l2 4.5v4h-1",
            "M7.5 14h5",
            "M2.5 10h15",
            "M3.75 14a1.75 1.75 0 1 0 3.5 0a1.75 1.75 0 1 0-3.5 0Z",
            "M12.75 14a1.75 1.75 0 1 0 3.5 0a1.75 1.75 0 1 0-3.5 0Z",
        ],
        "plane" => &[
            "M10 2.5c.8 0 1.2 1 1.2 2.5v3.5l6 3.5v1.5l-6-1.8v3.6l2 1.5v1.2L10 17l-3.2.9v-1.2l2-1.5v-3.6l-6 1.8v-1.5l6-3.5V5c0-1.5.4-2.5 1.2-2.5Z",
        ],
        "truck" => &[
            "M2 5h10v9H2z",
            "M12 8h3.5l2.5 3v3h-6",
            "M3.5 15a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0Z",
            "M13 15a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0Z",
        ],
        _ => &["M3 3h14v14H3z"],
    }
}

/// What each is called in the picker.
pub fn label(name: &str) -> &'static str {
    match name {
        "server" => "Server",
        "database" => "Database",
        "storage" => "Storage",
        "cloud" => "Cloud",
        "globe" => "Internet",
        "user" => "User",
        "users" => "Users",
        "laptop" => "Computer",
        "phone" => "Phone",
        "lock" => "Lock",
        "key" => "Key",
        "shield" => "Security",
        "mail" => "Email",
        "queue" => "Queue",
        "function" => "Function",
        "gear" => "Service",
        "file" => "File",
        "chart" => "Analytics",
        "cart" => "Shop",
        "bell" => "Notifications",
        "bolt" => "Event",
        "cache" => "Cache",
        "api" => "API",
        "container" => "Container",
        "atom" => "Atom",
        "flask" => "Flask",
        "beaker" => "Beaker",
        "test-tube" => "Test tube",
        "microscope" => "Microscope",
        "dna" => "DNA",
        "molecule" => "Molecule",
        "magnet" => "Magnet",
        "telescope" => "Telescope",
        "planet" => "Planet",
        "thermometer" => "Temperature",
        "leaf" => "Leaf",
        "cell" => "Cell",
        "wave" => "Wave",
        "drop" => "Water",
        "sun" => "Sun",
        "wrench" => "Wrench",
        "hammer" => "Hammer",
        "ruler" => "Ruler",
        "compass" => "Drafting",
        "cog" => "Gear",
        "chip" => "Chip",
        "battery" => "Battery",
        "plug" => "Power",
        "circuit" => "Circuit",
        "antenna" => "Signal",
        "valve" => "Valve",
        "factory" => "Factory",
        "robot" => "Robot",
        "hard-hat" => "Safety",
        "beam" => "Beam",
        "spring" => "Spring",
        "briefcase" => "Briefcase",
        "building" => "Office",
        "calendar" => "Calendar",
        "clock" => "Clock",
        "money" => "Money",
        "pie" => "Pie chart",
        "trend" => "Growth",
        "target" => "Goal",
        "presentation" => "Presentation",
        "folder" => "Folder",
        "clipboard" => "Clipboard",
        "lightbulb" => "Idea",
        "trophy" => "Award",
        "megaphone" => "Marketing",
        "receipt" => "Invoice",
        "star" => "Star",
        "heart" => "Heart",
        "home" => "Home",
        "pin" => "Place",
        "flag" => "Flag",
        "check" => "Check",
        "cross" => "Cross",
        "warning" => "Warning",
        "info" => "Info",
        "question" => "Question",
        "chat" => "Message",
        "search" => "Search",
        "link" => "Link",
        "tag" => "Tag",
        "hourglass" => "Waiting",
        "book" => "Book",
        "graduation" => "Education",
        "pencil" => "Pencil",
        "camera" => "Camera",
        "photo" => "Photo",
        "music" => "Music",
        "smile" => "Happy",
        "moon" => "Night",
        "tree" => "Tree",
        "car" => "Car",
        "plane" => "Travel",
        "truck" => "Delivery",
        _ => "Icon",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::diagram::ICONS;

    #[test]
    fn every_icon_has_a_drawing_and_a_name() {
        for name in ICONS {
            assert_ne!(paths(name), paths("not-one"), "{name}");
            assert_ne!(label(name), "Icon", "{name}");
        }
    }

    #[test]
    fn the_groups_hold_every_icon_once() {
        let mut grouped: Vec<&str> = GROUPS.iter().flat_map(|group| group.icons.iter().copied()).collect();
        grouped.sort_unstable();
        let mut all = ICONS.to_vec();
        all.sort_unstable();
        assert_eq!(grouped, all);
        let mut keys: Vec<&str> = GROUPS.iter().map(|group| group.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), GROUPS.len());
    }

    #[test]
    fn a_kept_group_is_found_again() {
        assert_eq!(group_at(Some("science")), 1);
        assert_eq!(group_at(Some("gone")), 0);
        assert_eq!(group_at(None), 0);
    }
}
