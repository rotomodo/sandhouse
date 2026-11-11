//! How the site looks for someone: its colors (a `Theme`), light or dark
//! (`ColorScheme`), and how big its text is (`TextSize`). Together they're
//! their `Appearance`, kept per account.
//!
//! Every color on the site is a token, a CSS variable (`--bg`, `--accent`,
//! …): the stylesheets only ever say `var(--…)`, never a literal color. A
//! `Palette` gives every token its light and dark value, and a theme is a
//! name for one palette. The app writes the chosen palette into the page
//! (`Appearance::css`, rendered on the server so the first paint is already
//! right); each value goes out as `light-dark(light, dark)`, which the
//! browser picks by the color scheme in effect.
//!
//! To add a theme, add a variant to `Theme` and a `Palette` for it below:
//! the compiler asks for every token, so none can be left out. Start from
//! another with `..SANDHOUSE` to keep the tokens you don't change. See
//! `docs/guides/themes.md`.
//!
//! Only colors and text size change; sizes, corners and layers don't, and
//! stay in `base.css`.

use serde::{Deserialize, Serialize};

use super::slug::slug_enum;

slug_enum! {
    /// Light or dark. `System` follows the OS; the others pin it. The slug
    /// is the app's `data-color-scheme` attribute, which `base.css` reads.
    /// Serde uses the variant names, and Postgres the `theme` enum (its
    /// name from when this was the only choice).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "theme", rename_all = "lowercase")
    )]
    pub enum ColorScheme {
        #[default]
        System = "system" { label: "Match system" },
        Light = "light" { label: "Light" },
        Dark = "dark" { label: "Dark" },
    }
}

slug_enum! {
    #![from_slug_or_default]
    /// The site's colors. Stored as its slug, so one this build doesn't
    /// know (from a newer server, or a theme since removed) is the default.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Theme {
        #[default]
        SandHouse = "sandhouse" { label: "SandHouse", description: "Cool grays and blue." },
        Dune = "dune" { label: "Dune", description: "Warm sand and terracotta." },
        Contrast = "contrast" { label: "High contrast", description: "Stronger text and edges." },
    }
}

impl Theme {
    pub fn palette(self) -> &'static Palette {
        match self {
            Self::SandHouse => &SANDHOUSE,
            Self::Dune => &DUNE,
            Self::Contrast => &CONTRAST,
        }
    }
}

slug_enum! {
    #![from_slug_or_default]
    /// How big the site's text is. Every font size in the stylesheets is in
    /// `rem`, so this, the root's font size, scales them all. It's a share
    /// of the browser's own text size, so a larger one there counts too.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum TextSize {
        Small = "small" { label: "Small" },
        #[default]
        Normal = "normal" { label: "Normal" },
        Large = "large" { label: "Large" },
        Larger = "larger" { label: "Larger" },
    }
}

impl TextSize {
    /// How much bigger than the browser's own text size (16px, unless
    /// someone changed it there) the root's is.
    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.9375,
            Self::Normal => 1.0,
            Self::Large => 1.125,
            Self::Larger => 1.25,
        }
    }

    /// The root's `font-size`, as a share of the browser's.
    pub fn root_size(self) -> String {
        format!("{}%", self.scale() * 100.0)
    }
}

/// Someone's look, as the account page sets it. Each field defaults on its
/// own, for an app or server that doesn't know one yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub scheme: ColorScheme,
    pub theme: Theme,
    pub text_size: TextSize,
}

impl Appearance {
    /// The stylesheet that puts this look on the page: the text size on the
    /// root, and the theme's tokens on the root and again on each
    /// `[data-scheme]` element. Browsers resolve `light-dark()` on the
    /// element that declares the token, so declaring them again there is
    /// what lets a piece of the page (the scheme previews) show the other
    /// scheme.
    pub fn css(&self) -> String {
        format!(
            ":root {{ font-size: {}; }}\n:root, [data-scheme] {{\n{}}}\n",
            self.text_size.root_size(),
            self.theme.palette().declarations(None),
        )
    }
}

/// One token's color in each scheme, as CSS colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    pub light: &'static str,
    pub dark: &'static str,
}

/// A token with one color in both schemes.
const fn same(color: &'static str) -> Shade {
    Shade { light: color, dark: color }
}

const fn shade(light: &'static str, dark: &'static str) -> Shade {
    Shade { light, dark }
}

/// `Palette`, a field per token, and `Palette::tokens`. The field's name is
/// the CSS variable's, with dashes for underscores: `text_2` is `--text-2`.
macro_rules! palette {
    ($( $(#[doc = $doc:literal])* $token:ident, )+) => {
        /// A color for every token, light and dark. See the module docs.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Palette {
            $( $(#[doc = $doc])* pub $token: Shade, )+
        }

        impl Palette {
            /// Each token's CSS name (without the `--`) and colors, in the
            /// order they're declared.
            pub fn tokens(&self) -> Vec<(String, Shade)> {
                vec![$( (stringify!($token).replace('_', "-"), self.$token), )+]
            }
        }
    };
}

palette! {
    /// The page.
    bg,
    /// Cards, inputs and anything else sitting on the page.
    surface,
    /// Quiet fills: hovered rows, inactive chips, icon tiles.
    layer,
    layer_hover,
    /// Lines between things.
    border,
    border_strong,
    /// Text: most of it, then quieter, then quieter still, then hints in
    /// empty boxes.
    text,
    text_2,
    muted,
    placeholder,
    /// Links, focus rings, what's selected.
    accent,
    accent_hover,
    /// A pale wash of the accent, behind what's selected.
    accent_soft,
    /// Text and icons on an `accent` or `accent_fill` background.
    on_accent,
    /// Filled controls (primary buttons, your own messages) under
    /// `on_accent` text: at least 4.5:1 against it.
    accent_fill,
    accent_fill_hover,
    /// Input outlines: 3:1 against `surface`, so the box itself can be seen
    /// (`border_strong` is decoration).
    input_border,
    /// Good news and bad.
    ok,
    down,
    /// Code blocks' highlighting, in the editor and on pages being read
    /// (the tok-* classes in markdown.css and editor.css).
    code_keyword,
    code_string,
    code_comment,
    code_number,
    code_function,
    code_type,
    code_tag,
    code_deleted,
    /// Behind other sites' icons: light in both schemes, since most
    /// favicons are drawn for a white page.
    icon_tile,
    /// Shadows' color (`--shadow-raised` in base.css is made of it).
    shadow_tint,
    /// Glass (glass.css), the look of Discover and the other ways in, and
    /// of the iOS app's bars and buttons: its see-through fill, a rim of
    /// light along its top edge, and its outline.
    glass,
    glass_edge,
    glass_border,
}

impl Palette {
    /// Every token as a CSS declaration, a line each: for `scheme` alone,
    /// or as `light-dark()` of both when `None`.
    pub fn declarations(&self, scheme: Option<ColorScheme>) -> String {
        let mut css = String::new();
        for (name, shade) in self.tokens() {
            let value = match scheme {
                Some(ColorScheme::Light) => shade.light.to_owned(),
                Some(ColorScheme::Dark) => shade.dark.to_owned(),
                _ if shade.light == shade.dark => shade.light.to_owned(),
                _ => format!("light-dark({}, {})", shade.light, shade.dark),
            };
            css.push_str(&format!("  --{name}: {value};\n"));
        }
        css
    }

    /// The tokens for one scheme, for a `style` attribute: how a preview
    /// shows a theme other than the page's.
    pub fn inline(&self, scheme: ColorScheme) -> String {
        self.declarations(Some(scheme)).split('\n').map(str::trim).collect::<Vec<_>>().join(" ").trim().to_owned()
    }
}

/// The default: Plane's colors (@makeplane/propel's variables.css), cool
/// neutrals and its blue. Plane's names are in the comments, for when we
/// port more of its UI.
pub const SANDHOUSE: Palette = Palette {
    bg: shade("oklch(1 0 0)", "oklch(0.1917 0.002 286.21)"), // surface-1
    surface: shade("oklch(1 0 0)", "oklch(0.2378 0.0029 230.83)"), // layer-2
    layer: shade("oklch(0.9821 0 0)", "oklch(0.2158 0.0025 230.82)"), // layer-1
    layer_hover: shade("oklch(0.9614 0.0013 286.38)", "oklch(0.2593 0.0033 230.84)"),
    border: shade("oklch(0.9396 0.0017 247.84)", "oklch(0.2593 0.0033 230.84)"), // border-subtle
    border_strong: shade("oklch(0.8782 0.0035 247.86)", "oklch(0.3415 0.0049 230.86)"),
    text: shade("oklch(0.1689 0.0021 286.18)", "oklch(0.9235 0.0017 230.69)"), // txt-primary
    text_2: shade("oklch(0.3225 0.0045 219.62)", "oklch(0.8455 0.0035 230.72)"), // txt-secondary
    muted: shade("oklch(0.4176 0.0072 239.98)", "oklch(0.7655 0.0054 230.76)"), // txt-tertiary
    placeholder: shade("oklch(0.4928 0.0079 233.77)", "oklch(0.6835 0.0074 230.81)"),
    accent: shade("oklch(0.4799 0.1158 242.91)", "oklch(0.6311 0.1263 238.01)"), // brand-default
    accent_hover: shade("oklch(0.4347 0.1041 242.48)", "oklch(0.7008 0.1145 235.29)"),
    accent_soft: shade("oklch(0.9715 0.0167 230.9)", "oklch(0.2513 0.0418 234.6)"), // brand-200
    on_accent: shade("oklch(1 0 0)", "oklch(0.9851 0 0)"), // txt-on-color
    // Darker than `accent` in dark mode, where the link blue under white
    // text is only 3.3:1.
    accent_fill: shade("oklch(0.4799 0.1158 242.91)", "oklch(0.5 0.115 241)"),
    accent_fill_hover: shade("oklch(0.4347 0.1041 242.48)", "oklch(0.46 0.105 241)"),
    input_border: shade("oklch(0.62 0.006 247)", "oklch(0.54 0.006 231)"),
    ok: shade("oklch(0.4965 0.1172 149.18)", "oklch(0.7785 0.1398 151.07)"),
    down: shade("oklch(0.4754 0.1647 28.98)", "oklch(0.791 0.0874 23.59)"),
    // GitHub's.
    code_keyword: shade("oklch(0.5517 0.2051 24.53)", "oklch(0.7345 0.1626 25.78)"),
    code_string: shade("oklch(0.321 0.1084 259.11)", "oklch(0.856 0.0768 244.09)"),
    code_comment: shade("oklch(0.5651 0.0189 250.97)", "oklch(0.6625 0.0181 250.92)"),
    code_number: shade("oklch(0.4509 0.1641 258.18)", "oklch(0.7857 0.1153 246.66)"),
    code_function: shade("oklch(0.5631 0.2069 294.97)", "oklch(0.8005 0.1275 305.86)"),
    code_type: shade("oklch(0.4657 0.1371 43.35)", "oklch(0.7991 0.1412 60.1)"),
    code_tag: shade("oklch(0.4391 0.1179 148.07)", "oklch(0.8416 0.1641 145.75)"),
    code_deleted: shade("oklch(0.387 0.1507 20.77)", "oklch(0.8014 0.1134 25.81)"),
    icon_tile: shade("oklch(1 0 0)", "oklch(0.9235 0.0017 230.69)"),
    shadow_tint: shade("rgb(41 47 61 / 0.07)", "rgb(0 0 0 / 0.35)"),
    glass: shade("oklch(1 0 0 / 0.6)", "oklch(0.2378 0.0029 230.83 / 0.55)"),
    glass_edge: shade("oklch(1 0 0 / 0.8)", "oklch(1 0 0 / 0.12)"),
    glass_border: shade("oklch(0.3 0.01 250 / 0.1)", "oklch(1 0 0 / 0.1)"),
};

/// Warm: sandy neutrals and a terracotta accent.
pub const DUNE: Palette = Palette {
    bg: shade("oklch(0.985 0.006 85)", "oklch(0.2 0.007 70)"),
    surface: shade("oklch(0.995 0.003 85)", "oklch(0.245 0.008 70)"),
    layer: shade("oklch(0.97 0.009 82)", "oklch(0.225 0.008 70)"),
    layer_hover: shade("oklch(0.945 0.012 80)", "oklch(0.27 0.009 70)"),
    border: shade("oklch(0.925 0.012 80)", "oklch(0.27 0.009 70)"),
    border_strong: shade("oklch(0.86 0.016 78)", "oklch(0.35 0.011 70)"),
    text: shade("oklch(0.2 0.012 60)", "oklch(0.93 0.009 85)"),
    text_2: shade("oklch(0.33 0.014 60)", "oklch(0.85 0.011 80)"),
    muted: shade("oklch(0.43 0.016 62)", "oklch(0.77 0.013 78)"),
    placeholder: shade("oklch(0.5 0.016 64)", "oklch(0.69 0.013 75)"),
    accent: shade("oklch(0.5 0.13 42)", "oklch(0.72 0.12 52)"),
    accent_hover: shade("oklch(0.45 0.12 42)", "oklch(0.77 0.11 52)"),
    accent_soft: shade("oklch(0.96 0.022 55)", "oklch(0.28 0.04 50)"),
    on_accent: same("oklch(0.99 0.004 85)"),
    accent_fill: shade("oklch(0.5 0.13 42)", "oklch(0.5 0.12 42)"),
    accent_fill_hover: shade("oklch(0.45 0.12 42)", "oklch(0.46 0.11 42)"),
    input_border: shade("oklch(0.62 0.014 75)", "oklch(0.55 0.012 70)"),
    shadow_tint: shade("rgb(66 48 30 / 0.08)", "rgb(0 0 0 / 0.38)"),
    glass: shade("oklch(0.995 0.003 85 / 0.6)", "oklch(0.245 0.008 70 / 0.55)"),
    glass_border: shade("oklch(0.35 0.03 60 / 0.12)", "oklch(1 0 0 / 0.1)"),
    ..SANDHOUSE
};

/// For those who find the default too faint: near-black on white (and the
/// reverse), edges that show, and a deeper accent. In dark mode the accent
/// is pale, so text on it is dark.
pub const CONTRAST: Palette = Palette {
    bg: shade("oklch(1 0 0)", "oklch(0.13 0 0)"),
    surface: shade("oklch(1 0 0)", "oklch(0.17 0 0)"),
    layer: shade("oklch(0.96 0 0)", "oklch(0.2 0 0)"),
    layer_hover: shade("oklch(0.92 0 0)", "oklch(0.26 0 0)"),
    border: shade("oklch(0.72 0 0)", "oklch(0.48 0 0)"),
    border_strong: shade("oklch(0.5 0 0)", "oklch(0.68 0 0)"),
    text: shade("oklch(0.1 0 0)", "oklch(0.99 0 0)"),
    text_2: shade("oklch(0.18 0 0)", "oklch(0.94 0 0)"),
    muted: shade("oklch(0.3 0 0)", "oklch(0.87 0 0)"),
    placeholder: shade("oklch(0.4 0 0)", "oklch(0.78 0 0)"),
    accent: shade("oklch(0.42 0.16 262)", "oklch(0.82 0.11 240)"),
    accent_hover: shade("oklch(0.36 0.15 262)", "oklch(0.88 0.09 240)"),
    accent_soft: shade("oklch(0.93 0.035 262)", "oklch(0.3 0.07 248)"),
    on_accent: shade("oklch(1 0 0)", "oklch(0.13 0 0)"),
    accent_fill: shade("oklch(0.42 0.16 262)", "oklch(0.82 0.11 240)"),
    accent_fill_hover: shade("oklch(0.36 0.15 262)", "oklch(0.88 0.09 240)"),
    input_border: shade("oklch(0.4 0 0)", "oklch(0.75 0 0)"),
    ok: shade("oklch(0.42 0.12 150)", "oklch(0.84 0.15 150)"),
    down: shade("oklch(0.45 0.18 28)", "oklch(0.83 0.1 24)"),
    icon_tile: same("oklch(1 0 0)"),
    shadow_tint: shade("rgb(0 0 0 / 0.14)", "rgb(0 0 0 / 0.5)"),
    // Barely see-through, with edges that show: glass that keeps its text
    // and outlines as strong as the rest of this theme's.
    glass: shade("oklch(1 0 0 / 0.95)", "oklch(0.17 0 0 / 0.95)"),
    glass_edge: same("oklch(1 0 0 / 0)"),
    glass_border: shade("oklch(0.5 0 0)", "oklch(0.68 0 0)"),
    ..SANDHOUSE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs() {
        round_trips::<ColorScheme>();
        round_trips::<Theme>();
        round_trips::<TextSize>();
        serde_is_slug::<Theme>();
        serde_is_slug::<TextSize>();
        // As it was when it was `account::Theme`, for older apps.
        serializes_as(ColorScheme::System, "\"System\"");
        serializes_as(ColorScheme::Dark, "\"Dark\"");
    }

    #[test]
    fn unknown_names_are_the_default() {
        assert_eq!(Theme::from_slug("neon"), Theme::SandHouse);
        assert_eq!(TextSize::from_slug("huge"), TextSize::Normal);
    }

    #[test]
    fn appearance_fills_in_what_it_is_missing() {
        let read: Appearance = serde_json::from_str(r#"{"scheme":"Dark"}"#).unwrap();
        assert_eq!(read, Appearance { scheme: ColorScheme::Dark, ..Appearance::default() });
    }

    /// The values go into a stylesheet and `style` attributes as they are,
    /// so none may end a declaration or a rule, or an attribute.
    #[test]
    fn colors_are_plain_values() {
        for theme in Theme::ALL {
            for (name, shade) in theme.palette().tokens() {
                for value in [shade.light, shade.dark] {
                    assert!(!value.trim().is_empty(), "{theme}: --{name} is empty");
                    assert!(
                        !value.contains([';', '{', '}', '<', '>', '"', '\'', '&', '\n']),
                        "{theme}: --{name} is {value:?}",
                    );
                }
            }
        }
    }

    #[test]
    fn css_declares_every_token() {
        let css = Appearance { theme: Theme::Dune, text_size: TextSize::Large, ..Appearance::default() }.css();
        assert!(css.starts_with(":root { font-size: 112.5%; }"));
        assert!(css.contains("  --text-2: light-dark(oklch(0.33 0.014 60), oklch(0.85 0.011 80));\n"));
        assert!(css.contains("  --icon-tile: light-dark("));
        assert_eq!(css.matches(": ").count() - 1, DUNE.tokens().len());
        // One value in both schemes isn't wrapped.
        assert!(css.contains("  --on-accent: oklch(0.99 0.004 85);\n"));
    }

    #[test]
    fn inline_picks_one_scheme() {
        let style = CONTRAST.inline(ColorScheme::Dark);
        assert!(style.starts_with("--bg: oklch(0.13 0 0); --surface: oklch(0.17 0 0);"));
        assert!(!style.contains("light-dark"));
    }
}
