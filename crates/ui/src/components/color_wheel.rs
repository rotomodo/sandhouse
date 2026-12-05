//! A color wheel: any color, picked by hue (around) and how strong it is
//! (out from the middle), with a slider for how bright, and its `#rrggbb`
//! to type or paste. Sketches' pens use it; anything else picking a free
//! color should too.

use dioxus::prelude::*;

use super::canvas::capture_pointer;

/// A color as hue (degrees, 0 to 360), saturation and value (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub h: f64,
    pub s: f64,
    pub v: f64,
}

impl Hsv {
    /// `#rrggbb`, or `None` if it isn't one.
    pub fn from_hex(hex: &str) -> Option<Hsv> {
        let hex = hex.trim().strip_prefix('#')?;
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok().map(|c| f64::from(c) / 255.0);
        let (r, g, b) = (channel(0)?, channel(2)?, channel(4)?);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let s = if max == 0.0 { 0.0 } else { delta / max };
        Some(Hsv { h, s, v: max })
    }

    /// As `#rrggbb`.
    pub fn to_hex(self) -> String {
        let (h, s, v) = (self.h.rem_euclid(360.0), self.s.clamp(0.0, 1.0), self.v.clamp(0.0, 1.0));
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match (h / 60.0) as u8 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
    }
}

/// The wheel's size on screen, in pixels.
const SIZE: f64 = 176.0;

/// The hue and saturation at `(x, y)` on the wheel (pixels from its top
/// left): hue clockwise from the top, as the wheel's `conic-gradient`
/// draws it, saturation out from the middle.
fn at_point((x, y): (f64, f64)) -> (f64, f64) {
    let r = SIZE / 2.0;
    let (dx, dy) = (x - r, y - r);
    let h = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    let s = ((dx * dx + dy * dy).sqrt() / r).min(1.0);
    (h, s)
}

/// Where hue `h` and saturation `s` are on the wheel, in pixels from its
/// top left.
fn point_of(h: f64, s: f64) -> (f64, f64) {
    let r = SIZE / 2.0;
    let angle = h.to_radians();
    (r + s * r * angle.sin(), r - s * r * angle.cos())
}

/// The wheel, for `color` (`#rrggbb`); every change goes to `onchange` as
/// it's made, as `#rrggbb`. `id` keeps its parts apart from another's.
#[component]
pub fn ColorWheel(id: String, color: String, onchange: EventHandler<String>) -> Element {
    let mut hsv = use_signal(|| Hsv::from_hex(&color).unwrap_or(Hsv { h: 0.0, s: 0.0, v: 0.0 }));
    let mut dragging = use_signal(|| false);
    // A color picked elsewhere (a swatch) moves the wheel; the hue stays
    // put for greys, which have none.
    use_effect(use_reactive!(|color| {
        // Copied out first: a read held while writing the same signal
        // panics.
        let shown = *hsv.peek();
        if shown.to_hex() != color
            && let Some(next) = Hsv::from_hex(&color)
        {
            let h = if next.s == 0.0 { shown.h } else { next.h };
            hsv.set(Hsv { h, ..next });
        }
    }));
    let mut pick = move |next: Hsv| {
        hsv.set(next);
        onchange.call(next.to_hex());
    };
    // The color now, copied out of the signal, so `pick` can write it (a
    // read still held while writing panics).
    let current = move || *hsv.peek();

    let now = hsv();
    let (mx, my) = point_of(now.h, now.s);
    let hex = now.to_hex();
    let pure = Hsv { v: 1.0, ..now }.to_hex();
    let shade = 1.0 - now.v;
    let value = (now.v * 100.0).round();
    let disk = format!("{id}-disk");
    let captured = disk.clone();
    rsx! {
        div { class: "color-wheel",
            div {
                id: "{disk}",
                class: "color-wheel-disk",
                style: "width: {SIZE}px; height: {SIZE}px;",
                role: "slider",
                "aria-label": "Hue and strength",
                "aria-valuetext": "{hex}",
                onpointerdown: move |event| {
                    event.prevent_default();
                    capture_pointer(&captured, event.pointer_id());
                    dragging.set(true);
                    let at = event.element_coordinates();
                    let (h, s) = at_point((at.x, at.y));
                    pick(Hsv { h, s, ..current() });
                },
                onpointermove: move |event| {
                    if *dragging.peek() {
                        let at = event.element_coordinates();
                        let (h, s) = at_point((at.x, at.y));
                        pick(Hsv { h, s, ..current() });
                    }
                },
                onpointerup: move |_| dragging.set(false),
                onpointercancel: move |_| dragging.set(false),
                div { class: "color-wheel-shade", style: "opacity: {shade}" }
                span { class: "color-wheel-mark", style: "left: {mx}px; top: {my}px; background: {hex};" }
            }
            input {
                class: "color-wheel-value",
                r#type: "range",
                min: "0",
                max: "100",
                step: "1",
                value: "{value}",
                "aria-label": "Brightness",
                style: "--pure: {pure}",
                oninput: move |event| {
                    if let Ok(v) = event.value().parse::<f64>() {
                        pick(Hsv { v: v / 100.0, ..current() });
                    }
                },
            }
            div { class: "color-wheel-row",
                span { class: "color-wheel-chip", style: "background: {hex}" }
                input {
                    class: "input color-wheel-hex",
                    r#type: "text",
                    value: "{hex}",
                    maxlength: "7",
                    spellcheck: "false",
                    "aria-label": "Hex color",
                    onchange: move |event| {
                        let typed = event.value();
                        let typed = if typed.starts_with('#') { typed } else { format!("#{typed}") };
                        if let Some(next) = Hsv::from_hex(&typed) {
                            pick(next);
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        for hex in ["#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#2f6fde", "#e67e22", "#808080"] {
            assert_eq!(Hsv::from_hex(hex).unwrap().to_hex(), hex);
        }
        assert_eq!(Hsv::from_hex("#FF8800").unwrap().to_hex(), "#ff8800");
        assert_eq!(Hsv::from_hex("red"), None);
        assert_eq!(Hsv::from_hex("#12345"), None);
    }

    #[test]
    fn primaries_sit_where_the_wheel_draws_them() {
        assert_eq!(Hsv::from_hex("#ff0000").unwrap().h, 0.0);
        assert_eq!(Hsv::from_hex("#00ff00").unwrap().h, 120.0);
        assert_eq!(Hsv::from_hex("#0000ff").unwrap().h, 240.0);
    }

    #[test]
    fn points_and_colors_agree() {
        let r = SIZE / 2.0;
        assert_eq!(at_point((r, 0.0)), (0.0, 1.0), "top is red, full strength");
        assert_eq!(at_point((r, r)).1, 0.0, "the middle is grey");
        let (h, s) = at_point((SIZE, r));
        assert!((h - 90.0).abs() < 1e-9 && (s - 1.0).abs() < 1e-9, "right is a quarter round");
        let (x, y) = point_of(200.0, 0.5);
        let (h, s) = at_point((x, y));
        assert!((h - 200.0).abs() < 1e-9 && (s - 0.5).abs() < 1e-9);
        // Off the edge counts as the edge.
        assert_eq!(at_point((r, -50.0)).1, 1.0);
    }
}
