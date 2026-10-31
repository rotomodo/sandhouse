# Links between things

How a page links to a diagram, a work item to a page, and so on: how
links are written, who sees what they point at, and what to do to make a
new kind of thing linkable. Read this before touching `models::item`,
`db::items` or how Markdown renders links.

## How a link is written

In Markdown, as a link to `item:<kind>/<id>`:

- `[](item:page/<id>)` shows the page's title, as it is now;
- `[our plan](item:page/<id>)` shows "our plan".

Kinds: `page` (pages, wiki pages, study notes), `work-item`, `diagram`,
`slides` (presentations), `deck`. Ids, not titles, so renames never break
a link. The ids are written lowercase and hyphenated, exactly as
`ItemRef::markdown` writes them: `ItemRef::parse` and the database's
trigger both read only that form.

Nobody types these. In the editor, `/link` ("Link to a page") puts an `@`
where the command was, and what's typed after it searches the board
(`api::items::find_link_targets`); choosing one writes the link in its
place. Assistants write them by hand (MCP's `create_page` says how;
`item_json` gives work items' ids for it).

## Who sees what a link points at

Visibility comes from the space (`models::item::Audience`): public,
the board's members, or one member's private space. The one rule is
`Audience::can_reference(source, target)`: **a link's target must be at
least as visible as the text it's in.** Private may link to its owner's
private spaces on the board, the board's spaces and anything public; a
board's spaces to that board's and anything public; public only to public.

It's checked every time a link is shown, not when it's written, since a
space can be made private later. A link that fails it, or whose target is
in the trash or deleted, shows as "No longer visible", greyed, without the
target's title. The link's own words (if any) are the writer's, so they
stay.

Since the target is at least as visible as the source, whoever may read
the source can see every target it shows. So the look-up only checks the
reader against the *source* (`api::items::source_on`, as opening it would),
and everything else follows (`db::items::resolve`). A public wiki's page
has its own look-up for anyone (`resolve_public_links`), which only ever
shows what's public.

## Where things are

| What | Where |
|---|---|
| `ItemRef`, `ItemKind`, `Audience`, `refs_in`, wire types | `crates/models/src/item.rs` |
| `items` (a view over every linkable table) and `item_links` (what each text links to, kept by triggers) | `migrations/…_item_links.sql` |
| Finding, resolving, searching | `backend::db::items` |
| Server functions | `api::items` |
| A page's link look-ups, through context | `ui::components::item_links` (`use_link_source`, `use_links_in`) |
| Rendering | `ui::components::markdown` (`item_links`, `ItemLinks`) |
| `/link` | `ui::components::editor` (`MenuKind::Link`, `blocks::ITEM_LINK`) |
| Addresses | `ui::item_route` / `item_path`, passed to the server as `Site::item` |
| PDFs | `PdfRequest::item_links`, filled by `backend::routes::pdf`, written by `crates/pdf/src/markup.rs` |

- **A text shows links only where its page provides a `LinkSource`**:
  the page editor, the wiki reader (board and public), work item
  descriptions. Elsewhere (a page's history, cards for now) links show as
  their words, and `/link` isn't offered.
- **`item_links`** is rebuilt by triggers on every write to a page's body
  or a work item's description, however it's made, and emptied when either
  end is deleted for good. It's what backlinks and "this would hide
  links" warnings read. Its pattern takes a label without brackets; a link
  typed inside a code block counts too, which only makes a backlink too
  many.

## Making a new kind of thing linkable

1. Add it to the `items` view (a migration that replaces the view, with
   one more `UNION ALL` branch) and to the pattern in `relink_item`, and a
   `forget_item_links` trigger on its table. If its text can hold links,
   add a relink trigger like `board_pages_relink`.
2. Add the variant to `ItemKind`, with its slug.
3. The compiler then points at the rest: `api::items::source_on` (the
   `Holder` that checks a reader may see it) and `ui::item_route` (where it
   opens).
4. If its text shows links, provide a `LinkSource` where it renders
   (`use_link_source` with the item, and `use_links_in` with its text).
5. Test it in `tests/db/items.rs`.
