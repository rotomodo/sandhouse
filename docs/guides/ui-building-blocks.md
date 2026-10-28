# UI building blocks

What a new page, form or button reaches for in `crates/ui/src/components/`
before writing its own signals and markup. Each keeps the classes the
pages already used, so swapping one in changes nothing on screen.

## Calling the server from a button or form

`use_mutation()` gives a `Copy` `Mutation`: `busy` and `error` signals, and
`run` to send a server function's future.

```rust
let save = use_mutation();
// …in a handler:
save.run_as("save", api::study::update_deck(board, id, title, description), move |()| edited.set(false));
// …in the markup:
button { disabled: save.busy(), if save.busy() { "Saving…" } else { "Save" } }
ErrorLine { error: save.error() }
```

- `run(call, on_ok)` shows the server's message on failure; `run_as(what, …)`
  shows "Couldn't {what}: {message}"; `run_with(call, on_ok, on_err)` lets
  `on_err` decide (return `None` to show nothing, after going to sign in on
  a 401, say). A second `run` while one is out is ignored.
- `fail(message)` shows an error found before calling (a failed check).
- `ErrorLine` is `p.form-error` by default; `class` and `inline` (a `span`)
  for the places that differ.
- Not Dioxus's `use_action`: it drops `HttpError::status`.
- Rows of a list that report to one error line atop it (the trash) each
  make theirs from that signal: `Mutation { busy: use_signal(|| false), error }`.
- Forms that also say "Saved" (the account pages) use `FormStatus`,
  `StatusLine` and `SubmitButton`.

## Asking first

`ConfirmAction` is a button (its children) that turns into the question
(`prompt`), the button that goes ahead (`label`, `busy_label` while its
`mutation` runs) and Cancel (`cancel` renames it). `on_confirm` should start
the run; the question closes once it's done. Pass `open` to open it from a
button elsewhere (a header icon); `before` shows beside the asking button.
`TrashedBanner` is the banner atop a work item or deck opened from the
trash, with Restore and Delete for good.

## Loading, empty, not there

Pages still load with `use_server_future` themselves; these are the arms
of the `match` on it:

- `Loading {}`, `LoadError { what: "load the meetings", err }`.
- `EmptyState { icon, title, action, "the line" }`: `div.wk-empty`, or
  another `class` with its `{class}-icon`.
- `NotHere { icon, noun, hint, back }`: "This {noun} isn't here", for a
  board's page whose thing was deleted. `.map_err(not_found)` on the loader
  gives the `(not found?, message)` it and `LoadError` need. Public pages
  add `Missing` too, for the 404.

## Dialogs

`PopoverDialog { id, class, title, … }` is the `popover` with a heading and
a close button (the contact form, the space and meeting dialogs).
`popover::show(id)` and `popover::hide(id)` open and close it from code.

## Links

`Route::sign_in()` and `Route::discover()` for the two most linked pages.
