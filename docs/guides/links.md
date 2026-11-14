# Links between things

How a page links to a diagram or embeds one, a work item links to a page,
and so on: how links are written, who sees what they point at, and what
to do to make a new kind of thing linkable. Read this before touching
`models::item`, `db::items` or how Markdown renders links.

## How a link is written

In Markdown, as a link to `item:<kind>/<id>`:

- `[](item:page/<id>)` shows the page's title, as it is now;
- `[our plan](item:page/<id>)` shows "our plan";
- `![](item:diagram/<id>)` on a line of its own, at the top level, is an
  **embed**: it shows the thing in place (`models::item::Preview`). Inside
  a sentence, a list or a quote it's a link.

Kinds: `page` (pages, wiki pages, study notes), `work-item`, `diagram`,
`slides` (presentations), `deck`, `latex` (LaTeX documents). Ids, not titles, so renames never break
a link. The ids are written lowercase and hyphenated, exactly as
`ItemRef::markdown` / `embed_markdown` write them: `ItemRef::parse` and the
database's trigger both read only that form.

Nobody types these. In the editor, `/link` ("Link to a page") and
`/embed` put an `@` where the command was, and what's typed after it
searches (`api::items::find_link_targets`); choosing one writes the link
in its place, or the embed in a block of its own. Assistants write them
by hand (MCP's `create_file` says how; `item_json` gives work items' ids
for it).

## Who sees what a link points at

Visibility comes from the space (`models::item::Audience`): public,
the board's members, some of them (a members-only space's list), or one
member's private space. The one rule is
`Audience::can_reference(source, target)`: **a link's target must be at
least as visible as the text it's in**, so everyone who can see the
source can see the target. Private may link to its owner's private
spaces on the board, members-only spaces with them on the list, the
board's spaces and anything public. Members-only may link to spaces
whose lists include all its members (or the private space of its only
member), the board's spaces and anything public. A board's spaces link
to that board's and anything public; public only to public, on any board.
Queries read a members-only space's list with the database's
`space_member_ids`.

It's checked every time a link is shown, not when it's written, since a
space can be made private later. A link that fails it, or whose target is
in the trash or deleted, shows as "No longer visible", greyed, without the
target's title; an embed, as "This item is no longer visible". The link's
own words (if any) are the writer's, so they stay.

Since the target is at least as visible as the source, whoever may read
the source can see every target it shows. So the look-up only checks the
reader against the *source* (`api::items::source_on`, as opening it would),
and everything else follows (`db::items::resolve`). A public source (a
public wiki's page, deck or presentation) has its own look-up for anyone
(`resolve_public_links`), which only ever shows what's public.

Before who sees a space changes, its settings ask
`api::items::hidden_links` what that would hide: the texts outside the
space whose links into it work now and wouldn't after
(`Audience::loses`), counted on the board and off it. Counts only, since
some of those texts are where the person changing it can't look.

## Across boards

Public things can be linked and embedded from any board. The picker finds
them on the other boards you're on (`db::items::search`, with their
board's name in `LinkTarget::board_name`), and a link to something on
another board goes to its public page (`LinkSource::href`), since the
reader may not be on that board.

## Embeds

`Linked::preview` is what an embed shows: a page's opening words, a work
item's state, the whole diagram, a presentation's first slide, a deck's
description and size, a LaTeX document's abstract (or opening words) and
whether it's been compiled (`models::latex::excerpt`). `db::items::resolve` fills it in for the refs it's
told are embeds (`models::item::embeds_in`), at most `MAX_EMBEDS`.

Rendering (`ui::components::markdown`): `embed_marks` turns each top-level
paragraph that's just an embed into an `EMBED_MARK` comment, and
`MarkdownHtml` cuts the HTML there and draws an `Embed` component
(`components::embed`) between the pieces. Only top-level ones, so every
piece of HTML still closes what it opens; raw HTML in the text is
escaped, so nothing else can write the mark.

Embeds go one deep: what's inside one (a slide's text) renders its links
as words (`InEmbed`), so an embed can't loop back on itself. They're
fetched when the page opens and don't follow later changes to what they
show yet (they could read them from the device's documents,
`ui::device_docs`, which follow others' edits over the gateway).
PDFs print an embed as a link.

## Where things are

| What | Where |
|---|---|
| `ItemRef`, `ItemKind`, `Audience`, `Preview`, `refs_in`, `embeds_in`, wire types | `crates/models/src/item.rs` |
| `items` (a view over every linkable table) and `item_links` (what each text links to, kept by triggers) | `migrations/…_item_links.sql`, `…_public_spaces_and_embeds.sql` |
| Finding, resolving, previews, searching, what a change hides, public items | `backend::db::items` |
| Server functions | `api::items` |
| A page's link look-ups, through context | `ui::components::item_links` (`use_link_source`, `use_links_in`, `use_deck_links`, `use_slides_links`) |
| Rendering | `ui::components::markdown` (`item_links`, `embed_marks`, `MarkdownHtml`), `ui::components::embed` |
| `/link`, `/embed` | `ui::components::editor` (`commands::ITEM_LINK`, `ITEM_EMBED`; the picker in `code::menus::link_menu`, `link_edit`) |
| Addresses | `ui::item_route` / `item_path`, passed to the server as `Site::item` |
| Public pages | `ui::pages::public_items`, `ui::pages::public_wiki` |
| PDFs | `PdfRequest::item_links`, filled by `backend::routes::pdf`, written by `crates/pdf/src/markup.rs` |

- **A text shows links only where its page provides a `LinkSource`**:
  the page editor, the wiki reader (board and public), work item
  descriptions, a deck's page, study and quiz (its cards), a
  presentation's page and presenting (its slides), and the public deck
  and slides pages. Elsewhere (a page's history) links show as their
  words, and `/link` and `/embed` aren't offered.
- **`item_links`** is rebuilt by triggers on every write to a work
  item's description (the row's copy of its document's,
  `work_items_relink`) or a page, deck, diagram or presentation (its
  document's text, `space_docs.plain_text`, by `space_docs_relink`: a
  page's title and body; a deck's title, description and every card's
  sides; a presentation's slides; a diagram's shapes' links, below),
  however it's made, and emptied
  when either end is deleted for good. It's what backlinks and the
  warnings above read. Its pattern takes a label without brackets; a
  link typed inside a code block counts too, which only makes a backlink
  too many.
- Slides are written in plain text boxes, not the live editor, so links
  in them come from assistants for now.
- **A diagram's shapes** can each have a link (`Shape::link`): an
  `item:` address or a web address, checked by `models::diagram::check_link`.
  The diagram's kind writes the `item:` ones into its plain text as
  `[](…)` lines (`DiagramKind::plain_text`), which `relink_space_doc`
  hands to `relink_item`, so diagrams show in backlinks; the editor looks
  them up with `resolve_links` to show and follow them
  (`diagram/editor/overlays.rs`), and chooses them with
  `find_link_targets`, as `/link` does.

## Making a new kind of thing linkable

1. Add it to the `items` view (a migration that replaces the view, with
   one more `UNION ALL` branch) and to the pattern in `relink_item`, and a
   `forget_item_links` trigger on its table. If its text can hold links,
   add a relink trigger like `work_items_relink`. A kind of space
   document has the table's triggers already: add its kind to
   `relink_space_doc` and a `space_docs WHERE kind = …` branch to the view.
2. Add the variant to `ItemKind`, with its slug.
3. The compiler then points at the rest: `api::items::source_on` (the
   `Holder` that checks a reader may see it), `ui::item_route` (where it
   opens), `components::embed::kind_icon`.
4. Give it a `Preview` variant, filled in by `db::items::previews` and
   drawn by `components::embed`.
5. If its space can be public, give it a public page (`pages::public_items`,
   `db::items::public_*`, a route and `public_paths::item`) and list it in
   the sitemap (`db::sitemap`).
6. If its text shows links, provide a `LinkSource` where it renders
   (`use_links` with the item and its text).
7. Test it in `tests/db/items.rs`.
