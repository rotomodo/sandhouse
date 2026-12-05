# UI building blocks

What a new page, form or button reaches for in `crates/ui/src/components/`
before writing its own signals and markup. Each keeps the classes the
pages already used, so swapping one in changes nothing on screen.

## Calling the server from a button or form

`use_mutation()` gives a `Copy` `Mutation`: `busy` and `error` signals, and
`run` to send a server function's future.

```rust
let restore = use_mutation();
// …in a handler:
restore.run_as("put it back", api::spaces::restore_space(board, id), move |()| ctx.refresh_nav());
// …in the markup:
button { disabled: restore.busy(), if restore.busy() { "Restoring…" } else { "Restore" } }
ErrorLine { error: restore.error() }
```

- `run(call, on_ok)` shows the server's message on failure; `run_as(what, …)`
  shows "Couldn't {what}: {message}"; `run_with(call, on_ok, on_err)` lets
  `on_err` decide (return `None` to show nothing, after going to sign in on
  a 401, say). A second `run` while one is out is ignored.
- `run_then(call, on_ok)` takes an async `on_ok` and stays busy until it's
  done: `move |()| async move { ctx.fetch_nav().await; popover::hide(DIALOG) }`.
- The call may fail with a server function's `HttpError` or a sentence
  already made (`Result<_, String>`: a context method's, `voice.join`,
  local work); both are `MutationError`s, so no hand-rolled `busy` and
  `error` signals for those either.
- `fail(message)` shows an error found before calling (a failed check).
- `ErrorLine` is `p.form-error` by default; `class` and `inline` (a `span`)
  for the places that differ.
- Not Dioxus's `use_action`: it drops `HttpError::status`.
- Rows of a list that report to one error line atop it (the trash) each
  make theirs from that signal: `Mutation { busy: use_signal(|| false), error }`.
- A form's Save is a `SaveButton { busy, dirty }`: "Saving…" while
  `busy`, and faint, off and saying "Saved" while `dirty` is false
  (nothing changed since the last save). No "Saved" line beside it;
  failures still go in an `ErrorLine`. `label` ("Save profile", "Add
  card"), `small`, and `onclick` for a plain button instead of submit.
  Forms that make something new leave `dirty` at its default, `true`.
- Forms that say what happened ("Email changed.") use `FormStatus`,
  `StatusLine` and `SubmitButton`, and send with `FormStatus::run(status,
  call, |answer| "Email changed.")`: `Saving` meanwhile, then `Saved` with
  what `on_ok` returns, or `Failed` with why not. With a `SaveButton`
  instead, show only `status().error()` in an `ErrorLine`.
- A password box is a `PasswordField { id, label }`: `new` for one being
  chosen (minimum length, `new-password`), `hint` under it, `name` in a
  form that posts, `value` (a `Signal<String>`) in one that sends from
  here.

## Icon buttons

A button that's only an icon is an `IconButton { label, icon, class,
onclick }`: `type="button"`, with `label` as its hover title and its
`aria-label`, and `icon` (an `icon::` path list) at `size` (16 unless
given). Anything else a button takes (`disabled`, `"aria-pressed"`,
`"popovertarget"`) goes on it as written.

```rust
IconButton { class: "ch-tool", label: "Edit message", icon: icon::PENCIL, onclick: move |_| edit(id) }
```

## Asking first

`ConfirmAction` is a button (its children) that turns into the question
(`prompt`), the button that goes ahead (`label`, `busy_label` while its
`mutation` runs) and Cancel (`cancel` renames it). `on_confirm` should start
the run; the question closes once it's done. Pass `open` to open it from a
button elsewhere (a header icon); `before` shows beside the asking button.
`TrashedBanner` is the banner atop a work item or deck opened from the
trash, with Restore and Delete for good.

## Fields and comment boxes

- Renaming something in place (a card's title, a row's) is a
  `TitleField`: focused with its text selected, Enter or clicking away
  saves, Esc doesn't. `placeholder` for its empty look, `allow_empty`
  where an empty title is fine (a page's).
- A text field or select outside a `.form` (a dialog's, an inline add)
  takes `class: "input"` (forms.css) for the same look as the forms.
- Anything written like a message (a post's comments, a work item's) uses
  the chat's markup and boxes: a `CommentRow { author, created_at, on,
  on_tap, tools }` for each (who, when, the body as its children, and
  `tools`, its `ch-msg-tools` bar of `IconButton`s that stop their click
  going on to the row), `CommentBox` to write one (Enter sends, Shift
  Enter for a new line; `placeholder` for its prompt, "Message {name}")
  and `EditBox` to change one in place.

## Loading, empty, not there

Pages still load with `use_server_future` themselves; these are the arms
of the `match` on it.

A page shows what it can at once and waits only where the data goes. The
page component renders its top bar and its own chrome (heading, search,
back button), and inside them a `LoadingBoundary { Loader {} }`: the
loader is a component of its own that calls `use_server_future(..)?` and
matches on it. While it waits, the boundary shows `Loading` in its place.
A `?` with no boundary below the page goes up to the shell's (the loader
where the page goes) or, outside the shell, to the root's, which blanks
the whole window: in the Linux app, a white flash. Keep the boundary
inside a keyed component, not around one (see `LoadingBoundary`). Board
panes have theirs already (`BoardFrame`); a screen people come back to
can skip the wait altogether (see "Showing what was loaded before").

A loader that loads again while it's on screen (its `use_reactive!`
values change with the address, or it's restarted) uses
`cache::use_reloaded` instead of `use_server_future`: `None` while a new
load is out, for its own loading arm (`let Some(loaded) = use_reloaded(..)?
else { return rsx! { Loading {} } };`). It waits on the boundary only the
first time. A boundary whose content has to wait again takes it off the
page and back, and Dioxus loses nodes on the way if any of them render
meanwhile (`Loading`'s insect does): what should go stays on the page,
like a second top bar after switching boards. `use_cached` does the same.
Something small that loads on a page (a status pill, a count) uses
`use_resource` instead, so the page never waits on it.

- `cache::loaded(resource, "load posts")` is the three arms in one: the
  value (cloned) once it's in, or `Err` with what to show instead
  (`Loading` while it's out, `LoadError` if it failed). It takes a
  `Resource` (`use_server_future`, `use_resource`) or `use_reloaded`'s
  `Option<Resource>`, so no second `None` arm:
  `let posts = match loaded(use_reloaded(..)?, "load posts") { Ok(posts) => posts, Err(shown) => return shown };`
- `Loading {}`, `LoadError { what: "load the meetings", err }`. `Loading`
  is one of the avatar insects, picked at random on the client, walking in
  place on sliding sand over "Loading…" (`size` for other than 56px). In a
  line of text (a hint, a menu row), `LoadingInline {}` instead: a small
  insect beside "Loading…". The walking insects are
  `crates/ui/assets/walkers/`, made from the avatars by
  `build/walkers/rig.py`: change it (which shapes are legs, how fast they
  step) and run it again, rather than editing them.
- `EmptyState { icon, title, action, "the line" }`: `div.wk-empty`, or
  another `class` with its `{class}-icon`.
- Back arrows: `BackButton { fallback }` (a page's "‹ Back"), `ScreenBar`
  (phones' slim bar), or for other markup `BackLink { class, fallback,
  label, children }`. They go Back like a swipe does, or replace the page
  with `fallback` when Back would leave the app. Never a bare `Link` or
  `navigator().push` for a way back: it adds a page, and Back from there
  comes back here (a loop). Leaving a page whose thing is gone (trashed,
  declined) is `history::leave_for(route)`, which replaces it so Back
  skips it.
- `NotHere { icon, noun, hint, back }`: "This {noun} isn't here", for a
  board's page whose thing was deleted. `.map_err(not_found)` on the loader
  gives the `(not found?, message)` it and `LoadError` need. Public pages
  add `Missing` too, for the 404.

## Save status

An editor that saves through the device's copy (`device_docs::use_synced`,
or `DeviceDocs::status` itself) keeps its status line as a `SaveLine`
(the `SaveStatus`, why the last change couldn't be written, and whether
you can edit), and shows it with `SaveStatusBadge { line, class:
"dg-status" }`: "Saving…", "Saved", "Not sent yet" or "Couldn't save: …",
with `{class}-error` on the last. Ask the `SaveLine` (`failed()`), never
the words (`starts_with("Couldn't")`).

## Dialogs

`PopoverDialog { id, class, title, … }` is the `popover` with a heading and
a close button (the contact form, the space and meeting dialogs).
`popover::show(id)` and `popover::hide(id)` open and close it from code.

A dialog there's one of per page or board, opened for one thing at a time
(the space dialog, the meeting dialog), keeps what it's for in a
`DialogSlot<T>` (`use_dialog_slot(DIALOG)`; the board's are on
`BoardCtx`): `slot.open(value)` opens it for `value`, `slot.close()`
closes it, `slot.value()` is what it was last opened for (for its title),
and `slot.render(|value| rsx! { Form { value } })` draws the form keyed by
the opening, so each one starts with fresh signals.

`DialogActions { dialog: DIALOG, label: "Save", busy: saving.busy() }` is
a dialog form's footer: the button that submits it and Cancel, which
closes `dialog`. `busy_label` ("Saving…") while busy, `saved` when
there's nothing to save (it's a `SaveButton`); `onclick` makes it a plain
button that does that instead of submitting, `danger` a red one.

## Spaces of documents

Spaces whose things are documents (diagrams, presentations, LaTeX, study)
draw their list and pages from `pages/board/doc_space.rs`: `use_space_docs`
(what's listed, by folder), `SpaceHead` and `NewButton`, `DocCard`,
`DocMenu` (New tab, Rename, Duplicate, Move to, Trash, plus `extra`),
`DocTitle`, `ErrorBanner`, `DocPageMissing` and `DocTrashed`. A new kind of
document space starts from these, not from a copy of another kind's
`mod.rs`. Whether someone may change a document is
`BoardCtx::can_change(&meta)`.

## Keeping a page up to date

A page that shows what others change (messages, work items, the board's
side panel) fetches it again when the gateway says it's changed, never on a
bare `sleep` loop. Ask for the topic in the component (`use_topic`, from
`crates/ui/src/gateway.rs`), then wait on it in the loop where the `sleep`
would be, with the interval you'd have polled at:

```rust
let news = use_topic(Topic::Channel(id));
use_future(move || async move {
    loop {
        news.changed(POLL_MS).await;
        // fetch again, as on load
    }
});
```

- `changed(poll_ms)` returns when the topic changes, when the gateway says
  to fetch everything (it reconnected, or fell behind), or after a while
  anyway: `poll_ms` while the gateway isn't telling this page about the
  topic (not connected, or outside the shell, where it's just `sleep`),
  `SAFETY_POLL_MS` (a minute) while it is.
- `changed_or_every(ms)` keeps to `ms` even while connected, for a fetch
  that does something on a clock too (the board's nav is what keeps you
  "active").
- The topic is fixed when the component mounts: key the component on what
  it shows, as the pages already are, so another channel gets a new one.
- Events only say *what* changed, so fetch through the same server
  function as on load, and keep the loop's checks (a save in flight, a
  drag) as they were.

Which topic (`models::gateway::Topic`):

| Showing | Topic |
|---|---|
| A text channel's messages | `Channel(channel id)` |
| A direct chat's messages (it's a channel too) | `Channel(chat id)`; `Conversation(chat id)` is announced as well, for apps from before |
| The board's side panel: channels, spaces, unread, who's in voice | `BoardNav(board id)` |
| A space's contents: work items, an app's data | `Space(space id)` |
| Your badge counts, or your list of direct chats | `Inbox(your user id)` |

Something none of them covers needs a new topic, and the server to publish
it, before its page can stop polling.

## Showing what was loaded before

A screen people come back to loads through `use_cached`
(`crates/ui/src/cache.rs`) instead of `use_server_future`, so coming back
shows what it showed last time at once, with no loading screen, and the
fresh copy follows. In the apps it's kept on disk too, so the app opens on
it. The shell, the board's frame, every space and page screen, Discover's
views, posts and profiles do; follow them:

1. **A `cache::Key`** for it, one per screen that loads as a whole. Import
   it as `Key as CacheKey` where Dioxus' keyboard `Key` is in use.
2. **Load with `use_cached(deps, key, keep, fetch)`**: `deps` as you'd give
   `use_reactive!`, `keep` to skip what's not worth keeping (not found,
   signed out), `fetch` the same server functions as before. It's still
   rendered on the server.
3. **When it's `stale`** (shown from the cache), fetch it again at once.
   - A screen drawn straight from what it loaded: wrap it in
     `cache::use_refreshed`, which does that and shows the fresh copy in
     place; its `fresh` says what's shown came from the server this visit
     (Discover reports what it showed only then).
   - A screen that copies what it loaded into signals: pass `stale` to that
     component and run its gateway loop once without waiting first.
4. **Put back what's shown** (`Cache::put`, or `Cache::update` to change
   part of it) in an effect on the screen's signals, so changes made here
   and fetched since are what's shown next time. Keep it bounded (a
   channel keeps its newest page, not the scrollback).
5. **When the fresh copy says it's gone** (404, not a member any more),
   `Cache::forget` it: the loader loads again without the cache, and says
   so. `Cached::restarter` is `restart` for a cached screen.

The cache lasts as long as the session (the shell holds it), and keeps the
`MAX_ENTRIES` most recently used in memory. In the apps each entry is also
a file in the system's cache folder (`cache::disk`, written a second after
it changes), wiped on signing in or out and when the app's version
changes, and trimmed to `MAX_BYTES` at launch.

## Chats

Every chat is the same component, `components::chat`: a board's text
channels and chats (`pages/board/channel.rs`) and direct messages
(`pages/messages/thread.rs`). The page provides a `ChatCtx`, then renders
its own header and `ChatView`:

- `ChatCtx`: the channel, where it is (`ChatPlace`, for its links), you,
  its `people` (names in reactions, pins, who's typing) and `mentionable`
  people, and what you may do: `can_send` (write), `can_act` (react, pin,
  attach files, threads; not in a DM that's still a message request),
  `reportable` (a DM's Report on others' messages). Memos, so they follow
  what the page learns.
- `ChatView`: the messages, the box, threads, pins, search. The page passes its
  `name`, `placeholder`, `start` (what's above the first message),
  `banner` (above the box: a DM's Accept/Decline), and `onitem` where a
  message can become a work item (a board's).
- `SearchButton` and `PinsButton` go in the page's header, under the
  same `ChatCtx`. What they open lists messages with `chat::listed`, so a
  new list of messages looks the same.

Everything goes through `api::chats`, which takes a chat's id wherever it
is. Something new for chats goes in `components/chat/`, not in one page,
and the server half in `backend::actions::chats`.

## Menus

`components::Dropdown` with `DropdownAction`, `DropdownItem`,
`DropdownLink`, `DropdownLabel` and `DropdownSeparator` inside;
`open_menu(id)` opens it from a right-click on the row it belongs to.
`DropdownAction`, `DropdownItem`, `DropdownToggle` and `DropdownLink` take
`icon` and `label`, so most items are one line:
`DropdownAction { icon: icon::PENCIL, label: "Rename", onclick }`. Children
still go between the two (a colored dot, a board's tile) for those that
need more. A
menu on a row or card for something that opens as a page (a space, a
page, a channel, a deck…) starts with `DropdownNewTab { to }` and a
separator: a new browser tab on the web, a tab in the desktop app's strip
(`native::tabs`), nothing in the iOS app or on phone-sized screens. Not in
the menu in the thing's own header, where it's open already.

A document space's list of cards (decks, diagrams, presentations, LaTeX
documents) puts `folders::FolderBar` atop them, shows only those whose
`parent_id` is the open folder (`?folder=`), and gives each card's menu
`folders::MoveTo`; a document made there goes in it (`DeviceDocs::create`
with the folder as its parent; the LaTeX list, not on the device yet,
uses `folders::made_in`).

## Canvases and colors

A canvas you pan and zoom (diagrams, sketches) keeps what's on screen
as `components::canvas::View`, fits a drawing with `canvas::fit`, and
when `wandered_off` says nothing drawn is on screen, shows
`BackToContent` over it, which should fit the drawing again.
`capture_pointer` keeps a drag's moves coming to an element wherever the
pointer goes. Shift, Ctrl, Cmd or Space held while dragging moves the
sketch canvas, whatever the tool.

A free choice of color is `ColorWheel` (hue, strength, brightness and a
`#rrggbb` box), put inside a `Dropdown` opened by a swatch, beside a few
preset swatches; choices from a short list (a paper, a layout) are a
`Dropdown` of `DropdownItem`s, not a `select`.

## Links

`Route::sign_in()` and `Route::discover()` for the two most linked pages.

`share::copy_link(route)` copies a page's link, the website's address in
the apps too. The apps have no tabs, so a `new_tab` link to one of our own
pages does nothing there: copy its link instead, as `PublicButton` (atop a
public wiki's pages) does. `share::copy_text(text)` copies anything else
(a token, a command, a cite key); don't write `navigator.clipboard`
scripts of your own.

## Search data

A public page's schema.org data goes through `JsonLd` and `breadcrumbs`
in `components/seo.rs`, built with `serde_json::json!`: see
[Search engines](search-engines.md).

## Downloads

`components::download`: `download(href, name)` for a file on the server,
`save_text(name, mime, text)` for one made in the page, `DownloadLink` for
a link to a file (or, with `open`, to look at one). Each answers with an
error sentence to show. Never an `a { download }`, a blob link or
`window.open`: the apps' web views don't save files, so these save them
from Rust there (see [Native apps](native-apps.md)).
