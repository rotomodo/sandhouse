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

## Tokens that aren't colors

`base.css` names the other values the sheets share. Use these rather than
the number:

- corners: `--radius-xs` (4px), `--radius-sm` (6px, controls),
  `--radius` (8px, cards and menus), `--radius-lg` (12px),
  `--radius-pill`;
- text: `--fs-2xs` … `--fs-lg` (11-16px). A page's own headings keep
  their sizes. Phones' 16px inputs say `1rem`, not `--fs-lg`: that one
  stops iOS zooming and mustn't move with the scale;
- shadows: `--shadow-raised`, `--shadow-pop` (menus, dialogs),
  `--shadow-overlay` (modals), and `--scrim` behind them;
- focus: `--focus-ring` (a field's box-shadow), `--focus-outline` (a
  control's outline). They're made of the accent, so they're declared
  again on `[data-board-theme]`: a token's `var()`s are worked out where
  it's declared, not where it's used;
- motion: `--dur-fast`, `--dur`, `--ease-out`;
- layers: `--z-bar` … `--z-top`, the order of what sits over the page.
  Small numbers inside one component stay numbers.

**Materials.** What a surface is made of goes through a token too:
`--chrome-*` for bars stuck to the window's edges, `--popover-*` for
menus and dialogs, `--card-*` for cards, `--button-*` for buttons, and
`--sheen` (a rim of light) at the front of their box-shadows. A new bar,
menu or card should read these instead of `--bg` / `--surface`, so it
follows the look it's in.

## Glass

`glass.css` is a look, not a theme: frosted, see-through surfaces after
Apple's Liquid Glass. It only resets the material tokens, so the other
sheets know nothing of it.

- The iOS app gets it for its bars, menus, dialogs and buttons everywhere
  (`.app[data-platform="ios"]`, set in `ui::Themed`).
- On the web, a page opts in with the `look-glass` class on its `main`:
  Discover, your boards, signing in, welcome, a post, a profile,
  download. These get glass cards and a wash of color behind as well.
- Anywhere people work (inside a board: pages, LaTeX, diagrams, ...)
  stays solid. Don't add `look-glass` there.
- Buttons are "frosted soft" everywhere, glass look or not
  (`buttons.css`): a primary one is the accent's pale wash (`--accent-soft`)
  with an accent label, so a board's own accent colors it too; a ghost one
  is the surface. Both have a rim of light and a soft shadow
  (`--button-shadow`). Under glass they also blur what's behind them
  (`--button-filter`), and ghost ones turn to clear glass.

Its colors are the theme's (`glass`, `glass_edge`, `glass_border` in the
palette); the high contrast theme's glass is all but solid. It falls back
to solid where blur isn't drawn and for `prefers-reduced-transparency`.
Blur costs: only bars and menus blur (`--chrome-filter`,
`--popover-filter`); cards are just see-through, which over a smooth wash
looks the same.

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
