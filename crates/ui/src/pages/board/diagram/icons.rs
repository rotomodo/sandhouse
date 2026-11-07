//! The icons a diagram's icon shapes can show (`models::diagram::ICONS`
//! names them): line drawings on a 20×20 grid, like the app's own
//! (`components::icon`), drawn in the shape's line color.

use crate::components::icon;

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
}
