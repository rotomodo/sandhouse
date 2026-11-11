# Themes, text size and screen sizes

How the site's look is put together, and what to touch to change it.

## Colors: themes

Every color is a token, a CSS variable (`--bg`, `--text`, `--accent`, …).
Stylesheets only ever say `var(--…)`, never a literal color. The tokens
aren't in any stylesheet: they're in Rust, in `crates/models/src/theme.rs`.

- `Palette` has a field per token, each a `Shade` (its light and dark
  value). The field `text_2` is the variable `--text-2`.
- `SANDHOUSE`, `DUNE`, `CONTRAST` are the palettes; `Theme` names them.
- `ui::Themed` writes the chosen palette into the page as a `<style>`
  (`Appearance::css`), each value as `light-dark(light, dark)`. It's
  rendered on the server, so the first paint is already right.

**To add a theme:** add a variant to `Theme` (slug, label, description),
a `Palette` const, and its arm in `Theme::palette`. Start from another with
`..SANDHOUSE` to keep the tokens you don't change. No migration is needed:
the theme is stored as its slug, and one the app doesn't know reads as the
default. Check contrast in both schemes: text on `bg` and `surface` at
4.5:1, `on_accent` on `accent_fill` at 4.5:1, `input_border` on `surface`
at 3:1.

**To add a token:** add it to the `palette!` list; the compiler then asks
every palette for it. Use it in CSS as `var(--name)`.

Not themed, on purpose: sizes, corners, shadows' shape, layers, and the
board tile colors (`base.css`). A board's own accent (`BoardTheme`,
`board_themes.css`) overrides `--accent*` inside that board, whatever the
theme.

## Light or dark

`ColorScheme` (System, Light, Dark). The app sets `data-color-scheme` on
`.app`, and `base.css` pins `color-scheme` from it. A piece of the page
can show the other scheme with `data-scheme="light"|"dark"`: the theme's
tokens are declared again on `[data-scheme]` elements, since browsers
resolve `light-dark()` where the token is declared.

To preview a theme that isn't the page's, set its tokens on the element:
`palette.inline(ColorScheme::Light)` gives a `style` value
(`pages/account/preferences.rs`, `ThemeSwatch`).

## Text size

`TextSize` sets the root's `font-size` as a share of the browser's (100%
is normally 16px). Font sizes and px line heights in the stylesheets are in
`rem` (16px = 1rem: 14px is `0.875rem`), so they all follow it. Write new
ones in `rem` too. Everything else stays in px. Two exceptions keep px:
text on the diagram canvas, which is laid out in canvas units, and icons
sized in Rust (board tiles, space emoji).

A box whose height is set to fit one line of text (a badge) should give
its height in `rem` too, or the text outgrows it at the larger sizes.

## Screen sizes

CSS variables can't be used in `@media` conditions, so the breakpoints are
literal numbers. Use these:

| Width | What changes |
| --- | --- |
| `max-width: 720px` | Phones: one column, the bottom bar, the logo's name gives way to the Discover and boards icons. Most sheets switch here. |
| `min-width: 960px` | The rail down the left (shell.css), and Messages and the inbox as a side panel (panels.css, top_bar.css). |
| `min-width: 1100px` | Laptops: `--doc-width` and `--chat-width` widen. |
| `min-width: 1800px` | Big screens: they widen again. |

What can be a variable is the value picked per size: `--doc-width` (a
page's text column) and `--chat-width` (a channel's messages and box) are
set in `base.css` per size, and sheets use the one in force. Do the same
for a new size-dependent value rather than adding another `@media` to each
sheet. A few sheets have one-off breakpoints for their own layout (a grid
that runs out of room); that's fine when nothing else needs to agree with
them.
