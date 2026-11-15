# Leaving Dioxus: SolidJS, SwiftUI and GPUI clients (plan)

A plan, not built yet. It replaces the Dioxus UI (`crates/ui`, `crates/api`
and the root `ant` package's `dx` builds) with three clients:

| Client | Platforms | Language |
|--------|-----------|----------|
| `clients/web` | browsers | SolidJS + TypeScript (Vite) |
| `clients/apple` | iOS, iPadOS, macOS | SwiftUI (one multiplatform target) |
| `clients/desktop` | Windows, Linux | GPUI (Rust) |

The Rust server stays (`backend`, `models`, `worker`, `pdf`, `latex`).

This doc covers how the code is shared so that a change is made once
([Shared definitions](#shared-definitions-one-file-three-clients) and
[Shared logic](#shared-logic-a-rust-core-without-io)), what the server
needs ([The server](#the-server-from-server-functions-to-a-described-http-api)),
each client, the order of the work, how to run it so agents spend as few
tokens as possible ([Running the migration cheaply](#running-the-migration-cheaply)),
and where structure can be cleaner than now
([Cleaner code](#cleaner-code-objects-with-one-job)).

## Where we start

Mapped 2026-11-14:

- **UI**: `crates/ui` is about 70k lines: 63.6k Rust (588 components, 68
  routes), 8.6k CSS, 4.7k JS (CodeMirror Markdown and LaTeX editors,
  pdf.js, Mermaid, KaTeX). Of the Rust, 7.5k is `native/` (webview glue
  for the apps) and 2.5k is `device_docs/` (the Loro store and sync loop).
- **Dioxus**: a fork of 0.8.0-alpha.3 (`Rotomodo/dioxus`). Workarounds
  for it are spread through the UI. Suspense loses nodes, so we have
  `use_cached` / `use_reloaded` and one `BoardLoader`. `key` is ignored on
  component roots, so we have `keyed()`. `use_action` drops the status,
  so we have `use_mutation`. Hydration needs `use_hydrated()`. There are
  106 `document::eval` calls, because there's no DOM API.
- **Server functions**: `crates/api` holds 271 of them (174 POST, 92 GET,
  4 DELETE, 1 PUT) and 4 websockets (gateway, voice, presenting,
  following). They are declared with `#[get("/api/...")]` /
  `#[post(...)]`. Each body is a JSON object keyed by argument name and
  each answer is JSON. Errors come back as `{message, code, data?}` with
  the status. Uploads are a raw body (`FileStream`). Nothing describes
  this API outside Rust.
- **Auth**: the `ant_session` cookie, for the web and the apps alike.
  The apps keep the token in the keychain and send it as a cookie. There
  is no bearer auth for the apps, and no CSRF token (only
  `SameSite=Lax`).
- **Already free of Dioxus**: `models` (17.7k lines, serde, 49
  `validate`s, Loro schemas, `collab`, `space_doc`, `sync`, `gateway`,
  diagram geometry, study scheduling, theme palettes). `backend` builds
  without Dioxus too (only `server_fns.rs` sits behind its `dioxus`
  feature). `text_sync.rs` and most of `device_docs` are plain Rust.
- **Tokens**: 32 color tokens across 3 palettes are in Rust
  (`models::theme`). There are 71 other tokens in `base.css`, 6 board
  accents and 6 backgrounds in `board_themes.css`, breakpoints as literal
  720/960/1100/1800, and about 126 stray literal colors in CSS.
- **Constants**: input limits are already consts in `models` (all 69
  `maxlength`s use them). About 187 timing and UI consts are local to
  `ui`, and several `*_POLL_MS` are defined more than once.

## Decisions

Each comes with what it rules out. Revisit one only with a reason.

1. **Rust stays the source of truth for data.** Wire types live in
   `models`. TypeScript and Swift types are generated from them, never
   written by hand.
2. **The API gets a description.** `crates/http` holds plain axum
   handlers annotated with `utoipa`. They produce `openapi.json`, which is
   committed and checked for drift in CI, like `.sqlx/`. The TS and Swift
   clients are generated from it. The GPUI client uses `models` directly.
3. **Hard logic is written once in Rust, without I/O.** That covers the
   Loro document engine, Markdown parsing, the diagram editor's maths and
   validation, in `crates/core`. Each client gets it its own way: wasm on
   the web, UniFFI on Apple, a plain dependency in GPUI. Views, I/O and
   navigation are written per platform.
4. **Constants, tokens, routes, strings and icons live in `shared/`** as
   TOML and SVG. `cargo xtask gen` turns them into CSS, TS, Swift and
   Rust, and the generated files are committed.
5. **The web is a single-page app served by the Rust server.** There's
   no Node in production. Public pages that need SEO are rendered by
   Rust as plain HTML, without hydration
   ([Public pages](#public-pages-and-seo)).
6. **Two editors stay web, everywhere: "islands".** The Markdown editor
   (CodeMirror, with its marks hidden as you type) and the diagram editor
   are written once, for the web, and the Apple and GPUI apps host them in
   one shared, reused webview ([Islands](#islands-the-only-webview)). The
   LaTeX editor rides along in the same webview, since it's CodeMirror too
   and costs no extra process. Everything else, reading pages included, is
   native. Following Notion, which made its mobile app native screen by
   screen and its editor last, a native editor can replace an island
   later.
7. **Order: web, Apple, then desktop.** After the web cutover, the
   existing Dioxus app shells are swapped for thin webview shells that
   load the Solid build ([Retiring Dioxus early](#retiring-dioxus-early)),
   so Dioxus can be deleted long before SwiftUI and GPUI reach parity.
8. **GPUI only after a spike passes**
   ([Spike: GPUI](#spike-gpui-go-or-no-go)). The fallback for
   Windows/Linux is the webview shell from decision 7, which already
   works.

### Why so much codegen

Today one change often touches Rust and CSS (a token), or `models` and
`ui` (a limit). With three clients, every hand-copied value becomes three
copies that drift. The rule is: **a value that more than one client reads
is declared once and generated everywhere.** The generator is plain Rust
(`xtask`), so there's one toolchain to learn, and its output is committed
so agents and reviewers can grep it without running anything.

## Shared definitions: one file, three clients

```
shared/
  tokens.toml        colors (per palette, light/dark), radii, text sizes,
                     shadows, motion, z-layers, widths, breakpoints
  board_themes.toml  board accents and backgrounds
  constants.toml     timings, cache sizes, zoom limits, page sizes
  limits.toml        input limits (MAX_TITLE, ...), read by models too
  routes.toml        every screen's path and params
  strings/en.toml    shared copy: empty states, confirms, helper text
  icons/*.svg        the 89 icons in components/icon.rs, one file each
xtask/               `cargo xtask gen` and `cargo xtask gen --check`
```

TOML rather than YAML: it's Rust's own format, it allows comments,
indentation can't change its meaning, and serde reads it with no extra
dependency. These files are read at build time, never at run time.
Generated code is type-checked: a typo is a compile error on every
platform, not a missing value on one. Nothing needs parsing at startup,
and editors autocomplete it.

### tokens.toml

```toml
# Colors: one entry per token, a light and a dark value, in oklch.
[palette.sandhouse.bg]
light = "oklch(0.985 0.006 85)"
dark  = "oklch(0.205 0.008 85)"

[palette.dune]
inherit = "sandhouse"          # what models::theme does with ..SANDHOUSE
[palette.dune.accent]
light = "oklch(0.62 0.13 55)"
dark  = "oklch(0.74 0.12 60)"

[radius]                       # px
xs = 4
sm = 6
md = 8
lg = 12

[text]                         # rem, 1rem = 16px at text size "normal"
xs = 0.75
sm = 0.875
md = 1.0

[breakpoint]                   # px
phone = 720
tablet = 960
wide = 1100
huge = 1800

[motion]                       # ms
fast = 120
normal = 200
```

What `xtask gen` writes:

| Target | File | Shape |
|--------|------|-------|
| Web | `clients/web/src/gen/tokens.css` | `:root` vars with `light-dark()`, one `[data-theme=…]` block per palette, `@custom-media --phone (width < 720px)` (Vite's PostCSS expands these, since `var()` can't appear in media queries) |
| Web | `clients/web/src/gen/tokens.ts` | the same numbers for JS (canvas drawing, breakpoints in code) |
| Apple | `clients/apple/SandKit/Sources/Gen/Tokens.swift` | `enum Tokens { enum Radius { static let md: CGFloat = 8 } }`, plus `Color` built from Display P3 values for each palette and scheme |
| Rust | `crates/tokens/src/gen.rs` | consts and `gpui::Hsla` / `[f32;4]` values for GPUI, plus `Palette` for the server's public pages |

- **Converting colors:** Swift and GPUI can't read oklch, so the
  generator converts each value to Display P3 for Swift and to sRGB
  (then HSLA) for GPUI. The `palette` crate can do this, or about 40
  lines of maths. The web keeps oklch.
- **Contrast:** the generator checks the contrast rules in
  `docs/guides/themes.md` (text on `bg` and `surface` at 4.5:1, and so
  on) and fails when a palette breaks them. Today that check is done by
  hand.
- **Afterwards:** `models::theme` keeps `Theme`, `Scheme` and
  `TextSize`, the enums people pick from and that are stored, but its
  palettes come from `crates/tokens`. The 126 stray colors are moved into
  tokens during the web port. A stylesheet that writes a literal color
  fails `stylelint` (`color-no-hex` and a custom rule for `oklch(`).

### constants.toml and limits.toml

```toml
# constants.toml
[gateway]
ping_ms = 25_000
timeout_ms = 60_000
safety_poll_ms = 60_000
max_topics = 64

[sync]
push_debounce_ms = 300
pull_ms = 90_000
pull_offline_ms = 15_000

[cache]
max_entries = 100
flush_ms = 1_000

[poll]                 # one per purpose, not one per page
counts_ms = 30_000
typing_ms = 3_000
```

```toml
# limits.toml
[board]
max_name = 80
[page]
max_title = 200
max_body = 200_000
```

- **Constants** become `constants.ts`, `Constants.swift` and
  `crates/tokens::constants`. The server reads the gateway section too,
  so client and server can't disagree about the ping interval.
- **Limits:** `models` includes `limits` through
  `include!(concat!(env!("OUT_DIR"), "/limits.rs"))` from a `build.rs`
  that runs the same generator. The `validate` functions don't change.
  Clients get the numbers for `maxlength` and counters. The server is
  still the authority: validation runs in `models` on the server, and
  through `core` on clients that want it before sending.

### routes.toml

```toml
[board_page]
path = "/boards/{board}/pages/{page}"
board = "uuid"
page = "uuid"

[board_space]
path = "/boards/{board}/s/{space}"
board = "uuid"
space = "uuid"
query = { folder = "uuid?", layout = "string?" }

[public_wiki_page]
path = "/w/{space}/{page}"
space = "uuid"
page = "slug"
public = true            # in the sitemap, rendered by the server
```

- **Generated for each client:**
  - TS: `routes.boardPage({board, page})` and a matcher table for
    `@solidjs/router`.
  - Swift: `enum Route: Hashable` with `init?(url:)`, for universal
    links, push taps and `NavigationStack` paths.
  - Rust: `enum Route` with `Display` and `FromStr`.
- **What the Rust enum replaces:**
  - `backend::state::Site`, the callbacks `src/main.rs` passes in from
    the UI router (`board_place`, `wiki_page`, ...).
  - `ui::public_paths`, used for the sitemap.
  - The `path` in pushes.
- **One place for a URL:** the web, the apps' deep links, pushes, MCP's
  `url` fields and the sitemap then all agree, because they all read
  this file.

### strings/en.toml

Only copy that more than one client shows: empty states, confirm prompts,
helper text, and the words for error codes. Strings used once stay inline
in their view. The generator writes `strings.ts`, a String Catalog
(`Localizable.xcstrings`) and Rust consts. It's also where a second
language would start. Keep helper text as short as `AGENTS.md` asks.

### icons/

`components/icon.rs`'s 89 path consts are written out once as SVG files:

- **Web:** a sprite plus an `<Icon name>` component.
- **Apple:** an asset catalog of symbol images (`xtask` writes the
  `Contents.json`), with SF Symbols where Apple has the same icon.
- **GPUI:** `gpui::svg()` assets.

`xtask gen` also writes an `IconName` enum for each client, so an icon
that doesn't exist is a compile error.

### Keeping it honest

- **CI:** runs `cargo xtask gen --check`, which fails when generated
  files differ from what's committed.
- **Edits:** generated files start with `// @generated by cargo xtask
  gen from shared/<file>; do not edit`.
- **`AGENTS.md`:** tells agents to edit `shared/` and never read
  `*/gen/`.

## Shared logic: a Rust core without I/O

`crates/core` is pure Rust with no network, disk, clock or threads. Each
client does the I/O and calls in with what happened, and the core answers
with new state and what to do next (the "sans-I/O" style). That keeps one
implementation testable with plain unit tests. It also stays easy to bind,
because no async runtime crosses the boundary.

| Module | From | What it does |
|--------|------|--------------|
| `core::docs` | `ui/src/device_docs/{mod (non-hook parts),pending,index}.rs`, `pages/board/text_sync.rs` | The device's Loro documents per board, unsent edits (beyond the server's version vector), pending moves and trash. It decides what to push, applies pulls and gateway `Edits`, and resolves forks. The client owns timers, fetch and storage. |
| `core::text` | `models::collab` (stays), `shared_text.rs` logic | Text to Loro edits and back (`edit_text`), cursor mapping, UTF-16 offsets (`editor/format.rs`) |
| `core::markdown` | `components/markdown.rs`, `markdown/math.rs` | Markdown to a **block tree** (`Vec<Block>` with `Inline`s): `item:` links, embeds, `[[wiki]]` links, mentions, math (MathML string), code (lang + text). Also `to_html` for the web and the server's public pages. |
| `core::diagram` | `pages/board/diagram/editor/{gesture,guides,ed}.rs` | The diagram editor as a state machine. Pointer and key events go in; the new `DiagramDoc`, a selection, handles and guides to draw, and undo entries come out. The web's diagram editor (and so the island) only draws. |
| `core::study` | `models::study` (stays), `study/quiz.rs` key mapping | A study session's state: next card, grading, keys |
| `core::filters` | `work_items/filters.rs`, `cycles.rs` | Work item filtering, sorting and cycle counts |
| `core::cache` | `ui/src/cache.rs` (the LRU and keys only) | Which cached screens to keep and evict. Native clients only; the web uses TanStack Query. |

**How each client gets it:**

- **GPUI:** `core` is a normal dependency.
- **Apple:** `crates/core-ffi` wraps the parts Swift needs with UniFFI
  proc-macros: `#[uniffi::export]` on objects such as `DeviceBoard` and
  `DiagramEditor`, and `#[derive(uniffi::Record)]` on the types they pass.
  `xtask apple` builds `SandCore.xcframework` (iOS device, iOS simulator,
  macOS arm64) and its Swift bindings into `clients/apple/SandCore`. Keep
  that boundary coarse: a few objects with methods that take and return
  records, not one call per field. Wire types that cross it get a
  `uniffi` feature in `models`, the way `server` gates sqlx today.
- **Web:** `crates/core-wasm` uses wasm-bindgen with `serde-wasm-bindgen`
  for records. It's loaded lazily on board routes only, since Loro makes
  it about 1–2 MB. Public pages and the feed never load it. Markdown on
  the web is the exception to "lazy": the editor preview needs it, and it
  already ships in today's wasm, so nothing gets worse.

**What stays out of the core:** view state (which panel is open),
navigation, networking and anything to do with how things look. A shared
view-model layer (the Crux pattern) was considered and rejected. It would
put every screen's state behind FFI, slow down the simple screens that are
most of the app, and make SwiftUI and Solid feel foreign. The core is only
for logic that is hard and must agree on every platform.

**First step, while still on Dioxus:** move `device_docs`' plain parts and
`text_sync` into `core` and have the Dioxus UI use them. The current app
then proves the extraction before any new client depends on it, and the
255 existing UI tests move with the code.

## The server: from server functions to a described HTTP API

### `crates/http`

This crate is new and server only. It holds plain axum handlers, one
module per resource, each `fn router() -> OpenApiRouter<AppState>`
(`utoipa_axum`):

```rust
#[utoipa::path(post, path = "/api/v2/boards/{board}/spaces/{space}/trash",
    responses((status = 204), (status = 403, body = ApiError)))]
async fn trash(actor: AppActor, Path((board, space)): Path<(Uuid, Uuid)>)
    -> ApiResult<NoContent> {
    actions::spaces::trash(&actor, board, space).await?;
    Ok(NoContent)
}
```

- **One extractor:** `AppActor` builds the `Actor` from a cookie
  (web) or `Authorization: Bearer sh_app_…` (apps). That removes
  `MaybeUser` / `CurrentUser` / `BoardUser` plus `Actor::app(...)` from
  every handler.
- **One error type:** `ApiError` is `{code, message, field?}` with stable,
  snake-case `code`s (`not_found`, `forbidden`, `invalid`,
  `email_unverified`, `rate_limited`, ...). Clients switch on `code` and
  show `message`. `ActionError` maps into it in one place.
- **Wire types:** handlers take and return `models` types deriving
  `utoipa::ToSchema` (behind a `schema` feature in `models`, like
  `server`).
- **Version prefix:** new routes live under **`/api/v2`**. The `/api/…`
  server functions keep running unchanged for the Dioxus UI and the apps
  already installed, until [Retiring Dioxus early](#retiring-dioxus-early)
  deletes them. Two adapters over the same actions are cheap, because
  both are thin. Keeping v1's shape (arguments as a keyed JSON object,
  `{message, code}` errors) would carry the Dioxus wire format into three
  new clients.
- **Uploads:** `multipart/form-data` or a raw body with the arguments in
  the query, as today. Downloads stay as they are: they're already plain
  axum routes.
- **Websockets:** the four are rewritten as plain `axum::extract::ws`
  handlers at v2 paths, with the same `models::gateway` messages.
  `FromGateway` / `ToGateway` and the voice and presenting messages are
  added to the OpenAPI document as extra schemas so they get generated
  too.

**Before porting, audit.** Many per-kind endpoints (pages, slides,
diagrams, study, LaTeX file contents) may already be covered by document
sync (`sync/push`, `sync/pull`, `sync/open`) now that spaces are Loro
documents. List each v1 function with its callers in
`docs/plans/client-migration/endpoints.md` and mark it **port**,
**merge** (into another endpoint) or **drop** (replaced by sync or
unused). Only port what the new clients need. That list is also the
checklist for deleting `crates/api`.

**Wire format cleanups, made in v2 only:**

- **Enum tagging:** tag every wire enum internally
  (`#[serde(tag = "type")]`). Externally tagged enums (serde's default,
  which `FromGateway` uses) become awkward `oneOf`s in
  swift-openapi-generator and TS. Internal tags become discriminated
  unions in both.
- **Binary data:** Loro bytes stay base64 in JSON for now. Moving
  gateway `Edits` to binary websocket frames is a later optimisation,
  measured first.
- **Formats:** times are RFC 3339 and ids are UUID strings, as serde
  already does.

### Auth for apps

- **App tokens:** add `sh_app_…` bearer tokens. A sign-in from an app
  (the loopback, `ASWebAuthenticationSession` and Apple-native flows
  that already exist) ends by handing the app a token instead of a
  cookie. They are stored like sessions (SHA-256 in `sessions`, with a
  `kind` column), with refresh by sliding expiry as today. The apps stop
  faking a browser cookie, and the server can tell an app from a browser
  (for push, version gating, logs).
- **CSRF on the web:** v2 non-GET routes require
  `Content-Type: application/json` (or multipart, for uploads), plus
  `Sec-Fetch-Site: same-origin` or a matching `Origin`, as `/api/webmcp`
  already does. That's a middleware in `crates/http`, not a check per
  handler.

### Generated clients

- **TS:** `openapi-typescript` writes the types and `openapi-fetch` (a
  few kB) is the fetch client. Generated into `clients/web/src/gen/api.ts`.
- **Swift:** Apple's `swift-openapi-generator`, as a SwiftPM build plugin
  in `SandKit`, reading the committed `openapi.json`.
- **GPUI:** a small `crates/client` crate, reqwest plus `models`, written
  by hand. It's typed by the same Rust types, so it can't drift.
  (`progenitor` could generate it, but `models` already has the exact
  types.)
- **CI:** generates `openapi.json` from a test
  (`cargo test -p http openapi_is_current`) and fails when it differs
  from the committed copy.

### Contract fixtures

A Rust test writes one JSON example per response type into
`shared/fixtures/` (from builders that already exist in tests, or
`Default` plus a few fields). The TS and Swift test suites decode every
fixture with their generated types. If serde and a generated decoder
disagree about a shape, CI finds it, not a user. Previews (SwiftUI
`#Preview`, a Solid story page) use the same fixtures, so building a
screen doesn't need a running server.

### Public pages and SEO

These are the pages with `PageMeta` today: about, privacy, terms,
support, download, blog, help centre, public wiki, public
diagrams/slides/decks, `/p/:id`, `/u/:handle`, Discover, board overview.

- **Rendering:** `crates/http::site` renders them with `maud` templates
  and `core::markdown::to_html`, the same renderer as the clients. They
  get the same CSS (`tokens.css` plus the reader styles).
- **Content moves to the server:** the help centre articles
  (`ui/src/pages/docs/*.md`) and about, privacy and terms move to
  `content/`, as the blog already did, so the apps don't carry them.
- **Signed-in users:** a page that's both public and an app screen
  (Discover, `/p/:id`, `/u/:handle`, board overview) is served as the
  server's HTML plus the SPA's script. The SPA mounts over it and takes
  over (render, not hydrate). Crawlers and link previews get full HTML,
  and people get the app. No hydration mismatches are possible, because
  nothing is hydrated.
- **Every other path** returns the SPA's `index.html`, with the title
  and Open Graph tags filled in by the server where a route has them (a
  shared board link should still preview).
- **Already plain axum:** `robots.txt`, `sitemap.xml` and the feed stay
  as they are, now reading `Route` from `crates/tokens` (the generated
  routes) instead of `ui::public_paths`.

## Client: web (SolidJS)

```
clients/web/
  src/gen/            generated: api.ts, tokens.css/ts, routes.ts, strings.ts, icons
  src/lib/            api client, gateway, query client, stored, shortcuts
  src/ui/             shared components (the ui-building-blocks list)
  src/areas/<area>/   one folder per area: routes, stores, views
  src/styles/         today's CSS, moved over
clients/editors/      the CodeMirror/pdf.js bundles (today's crates/ui/js)
```

**Stack:**

- **Building and routing:** Vite with `vite-plugin-solid`, TypeScript
  strict, and `@solidjs/router`, with routes from `gen/routes.ts`.
- **Data:** TanStack Query for Solid. It replaces `cache.rs` and
  `use_cached` (stale-while-revalidate, keyed, an LRU with gcTime). The
  gateway's `Changed{topic}` maps to
  `queryClient.invalidateQueries({queryKey: topicKey(topic)})`. That's the
  whole bridge between the gateway and the screens, because events are
  only hints (`docs/guides/gateway.md`).
- **Mutations:** `createMutation` replaces `use_mutation` and keeps
  `busy`, `error` (an `ApiError`) and "ignore a second run".
- **Primitives:** the native `<dialog>` and `popover`, as today, plus
  Kobalte only where we'd otherwise hand-roll keyboard handling (menus,
  combobox, tabs).
- **CSS:** today's 8.6k lines move over almost unchanged. They're already
  plain CSS on `var(--…)`. Class names are kept as they are in the RSX,
  so a ported view can be checked against the old one side by side.
- **Editors:** `clients/editors` exports `createMarkdownEditor(el, opts)`
  and `createLatexEditor(...)`, called directly. `cm_bridge.js`' `{t: …}`
  messages become method calls on the web. The native apps reach the
  same editors through the island's messages
  ([Islands](#islands-the-only-webview)), and `clients/web` builds
  `island.html` for them alongside the app.
- **Voice:** `voice.js` moves in as a module, with no eval.
- **Code that goes away:** `use_hydrated`, `keyed()`, the Suspense rules,
  `LoadingBoundary` gymnastics, the 106 evals, `native/links.rs`,
  `page_files.rs`, `dropped_files.rs`' workarounds and `PostForm`.
  Don't port them; the [spec](#1-spec-first-one-pass-over-the-old-code)
  lists what each one was for, so the behaviour is kept, not the
  mechanism.

**Building and serving:** `pnpm build` writes `clients/web/dist`, and the
server serves it from disk (`tower_http::services::ServeDir`, with the
SPA fallback). The Docker image copies `dist` in, which needs a Node
stage in the Dockerfile. That's the maintainer's change, listed in
[What the maintainer does](#what-the-maintainer-does). In development,
Vite's dev server proxies `/api` to the Rust server on :8035.

## Client: Apple (SwiftUI)

```
clients/apple/
  SandHouse.xcodeproj   one multiplatform app target (iOS 17+, macOS 14+)
  SandKit/              SwiftPM package: generated API, tokens, routes, strings,
                        stores, shared views
  SandCore/             UniFFI xcframework + Swift bindings (from crates/core-ffi)
  Editors/              the clients/editors bundle, as an app resource
```

- **Targets:** iOS 17 and macOS 14 give `@Observable`, `NavigationStack`
  and SwiftData-free persistence. iPad comes free with the iOS target.
- **State:** stores are `@Observable final class`es, injected with
  `.environment`. The gateway is an `actor Gateway` over
  `URLSessionWebSocketTask` and posts topic changes, which stores observe
  to refetch.
- **Native pieces that replace today's objc2 code:** `AuthenticationServices`
  for Google and Apple sign-in, `UserNotifications` and APNs (the Mac too,
  which it can't do today), `ShareLink`, `sensoryFeedback`, `PDFKit` for
  LaTeX output (no pdf.js), and `Keychain` for the `sh_app_` token.
- **Tabs on the Mac:** native window tabbing (`WindowGroup`). That
  replaces the 1.3k-line custom tab strip.
- **Updates on the Mac:** Sparkle for the direct DMG (its appcast is
  generated in `release-apps.yml`), or the Mac App Store and nothing.
  Decide before the Mac release.
- **Islands:** the Markdown, LaTeX and diagram editors, in the one
  shared `WKWebView` described in [Islands](#islands-the-only-webview).
- **Markdown on screen:** a native renderer of `core::markdown`'s block
  tree. `Text` with `AttributedString` handles inlines; tables, code,
  embeds and item links are views of their own. Mermaid and math are
  drawn by the warm island as pictures
  ([Islands](#the-island-as-a-renderer)); SwiftMath could take math over
  later.
- **Diagrams:** the editor is an island. Viewing a diagram without
  editing it (a public diagram, an embed in a page) is a picture the
  island draws, or the server's SVG, not a live webview.
- **Voice:** last. It needs WebRTC (Google's framework or LiveKit's
  client SDK without LiveKit's server) to speak our signalling. It can
  ship without voice at first.
- **Offline:** `core::docs` via UniFFI, with the app writing its files
  where `device_docs/disk.rs` does today, so an app update keeps the
  boards it already pulled.
- **MCP relay:** `crates/mcp-relay`, a small Rust binary (from
  `native/agents/`), is bundled inside the Mac app. The "Connect an
  assistant" screen writes configs that point at it.

## Client: desktop (GPUI)

```
clients/desktop/        a workspace crate, bin `sandhouse`
  src/app.rs            window, menus, root view
  src/stores/           Entity<…> per store
  src/views/<area>/
crates/desktop-platform/  from ui/src/native: updater, keyring, single instance,
                          notifications, browser sign-in, downloads, window state
```

- **Dependencies:** `gpui` pinned to a Zed git revision (crates.io's
  `gpui` lags far behind Zed) and `gpui-component` (Apache-2.0) for
  inputs, lists, tables, dialogs, menus and its `wry` webview, used for
  the editor islands.
- **Licence:** never depend on Zed's `editor`, `ui` or other app crates.
  They're GPL-3.0; only `gpui` and its own dependencies are Apache-2.0.
- **State:** stores are `Entity<T>`. The gateway is a background task
  that updates them through `cx.update`. `core` and `crates/client` are
  plain dependencies, so this is the client with the least glue.
- **Kept from today:** everything platform-specific in `ui/src/native`
  moves into `crates/desktop-platform` early, while Dioxus still uses it.
  That covers `cargo-packager-updater` with minisign, the keyring stores,
  the Unix socket or named pipe, `tauri-winrt-notification` /
  `notify-rust`, and loopback PKCE sign-in.

### Spike: GPUI, go or no-go

GPUI is pre-1.0. Its docs are thin and its API changes often. One report
says Discord is moving its desktop client to it, but that's a single
secondary source, not something to plan on. Before committing, spend one
bounded spike (one or two sessions) building, on Windows and Linux:

1. A window with a sidebar list and a scrolled chat view of 2,000
   messages from fixtures. Check that scrolling is smooth.
2. A `gpui-component` text input with IME (Japanese or Chinese) and
   paste working on both platforms.
3. The editor island: the `clients/editors` bundle in a `wry` webview
   inside a GPUI window, with focus moving in and out correctly.
4. A screen reader reading the list (Narrator, Orca). Check what GPUI's
   AccessKit support actually covers at the pinned revision.
5. Packaging: an AppImage, a deb and an NSIS installer in CI, with the
   existing updater working.

If 1, 2, 3 and 5 pass, go. A weak 4 is a known gap, written down. If
something fails, Windows/Linux keep the webview shell
([below](#retiring-dioxus-early)). That costs nothing extra: it's the
web client, which is already built.

## Islands: the only webview

The Apple and GPUI apps are native, except for three editors: Markdown,
diagrams and LaTeX. They're written once, in `clients/web`, and the
native apps host them in a webview. Making the Markdown editor native
means building a text view that hides `**` and `## ` everywhere except
where the cursor is, with IME, undo and co-editing working through it.
That's the hardest code in the app, written twice more. Making the
diagram editor native means a canvas editor written twice more. Islands
keep both written once, at the cost of one webview.

### What's in it

- **One page, built by `clients/web`:** `island.html`, with one entry per
  editor (`markdown`, `latex`, `diagram`), each loaded on demand. The
  diagram editor is the same Solid component the web app uses. The
  Markdown and LaTeX editors are `clients/editors`.
- **Self-contained:** the page bundles a small `core-wasm` with no Loro:
  Markdown rendering, `/` commands, formatting, tables, lists, the diff,
  and `core::diagram`. Everything today's `cm_bridge.js` asks Rust for is
  answered inside the island. The host only does what needs the app:

  | Island → host | Host → island |
  |---------------|---------------|
  | `ready`, `changes` (edits as `{from, to, insert}`), `cursor` | `open` (kind, document, text or diagram JSON, theme) |
  | `link` (open this in the app), `picture` (upload this) | `remote` (others' edits, as changes), `cursors` (others') |
  | `lookup` (titles for these links), `height` (inline use) | `titles`, `uploaded`, `theme`, `close` |
  | `rendered` (a picture of Mermaid or math, see below) | `render` (draw this Mermaid or math) |

  The protocol is written down once in `clients/web/src/islands/PROTOCOL.md`
  with a TS type, and the Swift and Rust message enums are generated from
  it like the API's. The web app calls the same editors directly, without
  messages.
- **The native app owns the document.** The Loro document stays in
  `core::docs` on the native side; the island only holds what's on
  screen. Edits cross as small changes, batched per frame, never the
  whole text. (Today's `cm_bridge.js` sends the whole text on every
  keystroke; fix that in the Dioxus app too, since it's the same cost
  there.) If the island dies, nothing is lost.

### Its lifecycle: one, kept warm, never per page

Don't close it when leaving an editor and open a new one on the next.
Starting a webview's process and loading the scripts costs roughly
100–300 ms each time. Kept, it costs memory but no work: an off-screen
`WKWebView` has its timers and animation frames throttled.

1. **Not at launch.** Startup stays native-only and fast.
2. **Prewarmed when it's likely needed:** after the first screen settles
   on a board (idle), or when a page, diagram or LaTeX list appears. On
   the phone, prewarm only on Wi-Fi or a charger if measuring shows it
   matters.
3. **One per window, moved, not recreated.** The editor screen takes the
   webview into its view tree; leaving gives it back to a hidden holder.
   A second document is an `open` message, not a page load: the editor
   swaps its state and clears undo history.
4. **Reading never needs it.** A page opens natively rendered from
   `core::markdown`. The island goes behind it, and the switch happens
   when the person starts editing (a tap in the text, or "Edit"). If it's
   already warm the switch is a crossfade, with the scroll position
   carried over by block. If it isn't, the native view stays until
   `ready`. Many visits to a page never touch the webview at all.
5. **Released only under pressure.** On iOS, on a memory warning, or
   after the app has been in the background for a while (say 10
   minutes). Desktop keeps it while the window lives. If the system kills
   its process (`webViewWebContentProcessDidTerminate` on Apple), the
   holder recreates it on next need and reopens the document from the
   native copy.

### Making it feel native

- **Loaded from the app, not the network:** a custom scheme
  (`WKURLSchemeHandler` for `app://island/`, `wry`'s custom protocol on
  desktop) serving the bundle from the app's resources. It works offline,
  needs no server and avoids `file://`'s restrictions.
- **No white flash:** transparent background (`isOpaque = false` on iOS,
  `drawsBackground` off on the Mac, WebView2's `DefaultBackgroundColor`),
  and the theme's tokens sent with `open`. `island.html` loads the
  generated `tokens.css`.
- **Locked down:** navigation refused (links go to the host), no
  zooming, no default context menu, no data detectors or link previews,
  `limitsNavigationsToAppBoundDomains` on iOS. The island can't reach
  the network: uploads and lookups go through the host.
- **Inline use** (a work item's description, a card's back): on the
  phone, editing opens the island as a full-screen sheet over the native
  view. On wide screens it can sit inline, with its own scrolling turned
  off and its `height` messages sizing it inside the native scroll view.
- **Small:** code-split so the Markdown editor loads first, and Mermaid,
  KaTeX, LaTeX and the diagram editor only when first used. Measure the
  island's memory and its time to the first keystroke, cold and warm, in
  Phase 0. Pass if warm open is under 50 ms and the island costs under
  60 MB on iOS.

### The island as a renderer

Native screens also need Mermaid diagrams and math, whose only good
renderers are JS. The warm island draws them on request (`render` →
`rendered`) as an SVG string, or a PNG on Apple (`takeSnapshot`), and the
native view caches and shows it. A diagram viewed without editing (an
embed, a public diagram) comes the same way. If it isn't warm, the native
view shows the source as code until the picture comes. So there's still
only one webview, and it's never on screen just to show something.

## Retiring Dioxus early

Three native UIs reaching parity takes a long time. Keeping Dioxus, its
fork and v1 server functions alive until then would mean maintaining
four clients. Instead:

1. **The web cuts over first.** The Solid app is served at the real
   URLs, and the Dioxus web build is deleted.
2. **A webview shell is shipped** (`clients/shell`, from
   `desktop-platform` plus `tao`/`wry`, a few hundred lines). It replaces
   the Dioxus apps on all platforms. It loads the Solid build bundled in
   the app (offline-capable, with `core-wasm` for documents) and adds the
   native pieces through a small JS bridge: keychain token, notifications,
   updater, share, haptics. iOS gets the same shell with `WKWebView`.
3. **Old apps are forced to update:** bump `MIN_APP_VERSION` past the
   last Dioxus build, wait out the notice period, then delete
   `crates/api`, `crates/ui`, `Dioxus.toml`, the `dx` builds, `backend`'s
   `dioxus` feature and the fork.
4. **The native apps replace the shell** per platform as they reach
   parity: SwiftUI first, GPUI if its spike passed.

Risk: on iOS, App Review can refuse an app that's mostly a website
(guideline 4.2). Today's app is already a webview, so the shell isn't
worse, but don't submit the iOS shell for review if the SwiftUI app is
close. Plan for the App Store debut to be SwiftUI (see
`docs/guides/app-store.md`).

## The order of the work

Each phase ends with something working and committed. Phases 1 and 2
don't change what users see.

**Phase 0: decisions and spikes**

- [ ] The [open questions](#open-questions) answered.
- [ ] Spike: `core-wasm` with Loro in a Solid page, opening one real board's
  documents from fixtures. Measure the wasm size.
- [ ] Spike: `core-ffi` in a SwiftUI preview, a `DeviceBoard` applying
  fixture edits.
- [ ] Spike: the island in `WKWebView`: the Markdown editor opened from
  a native page, moved between two screens, a second document opened by
  message. Measure memory and time to first keystroke, cold and warm,
  against [the targets](#making-it-feel-native).
- [ ] Spike: [GPUI](#spike-gpui-go-or-no-go). This can wait until phase 5,
  since nothing before then depends on it.

**Phase 1: shared definitions** (while still on Dioxus)

- [ ] `shared/` and `xtask gen`: tokens first. `models::theme` palettes
  and `base.css` vars now come from `tokens.toml`. Dioxus keeps working
  on the generated CSS.
- [ ] Constants, limits and routes. `backend::state::Site` and
  `ui::public_paths` are replaced by the generated `Route`.
- [ ] Icons written out as SVGs.
- [ ] CI: `xtask gen --check`.

**Phase 2: the core and the API** (still on Dioxus)

- [ ] `crates/core`: `docs` and `text` extracted, with Dioxus using
  them. Then `markdown` (Dioxus renders from it too), `diagram`, `filters`
  and `study`.
- [ ] `crates/http` skeleton: `AppActor`, `ApiError`, the CSRF
  middleware, `/api/v2` mounted, `openapi.json` and its drift test,
  app tokens.
- [ ] `endpoints.md` audit.
- [ ] Generated TS and Swift clients, contract fixtures.
- [ ] Handlers ported **per area as each client area needs them**, not
  all at once.

**Phase 3: web** (area by area, in this order; each area is spec, then
v2 handlers, then the Solid screens, then a check against the old one)

1. Shell: top bar, sidebar, panels, auth screens, account, the gateway
   client, query client.
2. Boards list, board frame (overview, settings, members, trash,
   folders, space dialog).
3. Pages and wiki (the Markdown editor island, the reader, history).
4. Chat, channels and messages (and inbox).
5. Todo boards and work items (fields, labels, cycles, subitems).
6. Study (decks, quizzes, progress).
7. Diagrams (on `core::diagram`).
8. Slides (editor, presenting, following).
9. LaTeX (editor island, pdf.js, library).
10. Meetings, custom apps (iframe bridge), voice.
11. Feed, Discover, posts, profiles, friends, matching, admin.
12. Public pages in `crates/http::site`; help-centre content moved.

Then a beta at `next.sandhouse.app` (the same server, routed by host),
then the flip, then the Dioxus web build is deleted.

**Phase 4: shell and retiring Dioxus**
([Retiring Dioxus early](#retiring-dioxus-early)).

**Phase 5: Apple**, in the same area order. Each area is ported from its
spec and the **Solid** code, never the Dioxus code (by then it's
deleted).

**Phase 6: desktop GPUI**, if the spike went well, in the same order.

**Parity:** `docs/plans/client-migration/parity.md` is one table
(feature × web/apple/desktop), started from the route list (68 routes)
plus the native features listed in `docs/guides/native-apps.md`. A
platform may skip something on purpose (admin on the phone); the table
says so.

## Running the migration cheaply

Reading the code costs more tokens than writing it. 63k lines of RSX read
three times, once per client, is the waste to avoid. Every rule here is
about reading less.

### 1. Spec first: one pass over the old code

For each area, one session reads the Dioxus code **once** and writes
`docs/plans/client-migration/screens/<area>.md`, of at most about 150
lines:

```markdown
---
area: work-items
routes: [board_items, work_item]
endpoints: [list_work_items, get_work_item, update_work_item, ...]   # operationIds
topics: [WorkItem, Space]
stores: [WorkItemsStore, WorkItemStore]
---
## Screens
- Board view (columns by status; list layout at < tablet): ...
## Behaviour worth keeping
- Dragging a card between columns sends one move; on failure it snaps back with the error line.
## Workarounds not to port
- `keyed()` around the column list (Dioxus key bug).
## Copy
- Empty column: strings.empty_column
## Known bugs to fix while here
- ...
```

After that, the Dioxus code for the area is never read again. The Solid
port reads the spec and the generated types; the Swift and GPUI ports
read the spec and the Solid store. The spec stays as the area's doc for
all three clients, so it's not throwaway work.

### 2. One exemplar per client, then copy the pattern

The first area on each client (the shell, then boards) is written
carefully and reviewed by hand. It's the reference. Each client's
`AGENTS.md` names the exemplar files (one store, one list screen, one
form, one mutation, one gateway topic) and its conventions, so a later
session reads about five files, not the tree. Patterns that drift get
fixed in the exemplar first.

### 3. Small, closed tasks

One area (or one screen of a big area) on one client per session. The
task is "implement `screens/<area>.md` on web", with the endpoints
already ported. The session needs the spec, the exemplar, the generated
types and the area's CSS, and nothing else.

### 4. Never read generated files

`*/gen/`, `openapi.json`, `SandCore/` and `clients/editors/dist` are
listed in each `AGENTS.md` as "don't open; the source is
`shared/` / `models`". To know a type, read its Rust definition, which
is shorter and documented.

### 5. Fixtures instead of a running stack

Screens are built and checked against `shared/fixtures/` in previews and
component tests. The dev stack is only needed for the end-to-end check of
each area. That's fewer container restarts and fewer log reads, and it
follows the "don't rebuild the containers" rule in `AGENTS.md`.

### 6. Match the model to the task

Mechanical work goes to a cheaper model: porting a v1 handler to v2 next
to its exemplar, moving CSS, writing icons out, filling fixtures. The
core, the exemplars, the specs of the big editors (diagram, LaTeX, Markdown)
and reviews stay on the strongest model.

### 7. Don't port what's gone

The endpoint audit drops what sync replaced. The specs' "Workarounds not
to port" sections stop Dioxus habits from being copied into new code.
Legacy routes (`/friends`, `/items?:layout`, `/pages`) become redirects.

### 8. Generate the boring code

From `routes.toml` plus the spec front matter, `xtask` can also write each
area's route registration and empty store skeletons with the right query
keys and topics. Only do this once three areas have been written by hand
and the pattern has settled.

## Cleaner code: objects with one job

"Better OOP" in Rust means objects that own their state and keep their
invariants, and types that make wrong calls impossible. It doesn't mean
class hierarchies or interfaces with one implementation. In Swift and TS
it means one store class per thing, with the same name and methods on
every platform.

### Server

- **Proof of access as a type.** Today an action calls
  `actor.within(...)`, and a `db` write trusts that it did. Make the check
  return a value:

  ```rust
  let board = actor.board(board_id, Need::Write(Permission::Spaces)).await?; // BoardAccess<'_>
  let space = board.space(space_id, Need::Write(Permission::Delete)).await?; // SpaceAccess<'_>
  space.trash().await?;
  ```

  `db` writes scoped to a board take `&BoardAccess` / `&SpaceAccess`
  (from which they read the ids), so a write without a check doesn't
  compile. The caching the actor does today (`reached`, `sights`) moves
  into these values. The actions guide's "check first" rule becomes a
  compile error instead of a reviewer's job.
- **Resource handles instead of loose functions.** Group the actions
  per aggregate as methods on those handles: `SpaceAccess::trash`,
  `PageAccess::rename`, `ChannelAccess::post`. Each takes
  `&mut Transaction` where it writes more than once, as
  `actions::space_docs::create` does now. Keep `db::*` as functions over
  `impl PgExecutor`: the sqlx macros already are the repository, and
  wrapping them in traits only to mock them would undo the database
  tests.
- **Thin adapters, three of them.** v2 HTTP handlers, MCP tools and the
  site renderer all do the same three steps: extract → handle → call one
  method → map. With `AppActor` and `ApiError` the handler is about 5
  lines; anything longer is logic that belongs in the action.
- **State split by job.** `AppState` becomes a set of small services
  (`Db`, `Objects` (R2), `Bus`, `Mail`, `Push`, `Renderer`). Handlers and
  actions take the ones they use through axum's `FromRef`. Tests build
  only what they touch, and a function's signature says what it can
  reach.
- **One error per layer.** `db` returns `sqlx::Error`; actions return
  `ActionError` (with `code`); HTTP returns `ApiError`. Each is converted
  once with `From`, in one file. The `server_fns.rs` helpers
  (`OrInternal`, `Found`) go away with Dioxus.
- **Validated inputs.** Server functions sometimes pass `&str` to actions
  that then validate. Use input types whose only constructor validates
  (`PageTitle::new(s) -> Result<PageTitle, Invalid>`, deserialized with
  `#[serde(try_from = "String")]`). An action that receives a
  `PageTitle` doesn't validate again, and the limits come from
  `limits.toml`.

### Clients

The same names and the same shape on all three clients, so a person or
an agent who knows one can find their way in the others:

| Concept | Solid | Swift | GPUI |
|---------|-------|-------|------|
| API | `api` (generated `openapi-fetch` client) | generated `Client` | `crates/client::Client` |
| Gateway | `Gateway` class: `watch(topic) → unsubscribe` | `actor Gateway`, `AsyncStream<Topic>` | `Entity<Gateway>`, `cx.subscribe` |
| A thing's data | `createWorkItemStore(id)`: query, mutations, topic | `@Observable final class WorkItemStore` | `Entity<WorkItemStore>` |
| A change | `createMutation` (`busy`, `error`, `run`) | `Mutation<T>` (`isBusy`, `error`, `run`) | `Mutation<T>` in `desktop` |
| A screen | component reading a store | `View` with `@State var store` | `impl Render` reading `Entity` |
| Shared deps | context provider | `.environment` | `cx.set_global` |

- **Stores:** one store per thing on screen. It owns that thing's data,
  its gateway topic and its mutations; views don't call the API. The
  store's name and methods come from the spec's front matter, so a
  `WorkItemStore` has the same methods on every platform.
- **Views and components:** components take data and callbacks, not
  stores, below the screen level. That's what makes them previewable from
  fixtures.

## What the maintainer does

These change containers or deployment, so they're left to you:

- **Docker image:** the Dockerfile gets a Node stage
  (`pnpm --dir clients/web build`) and copies `clients/web/dist` in; the
  `dx` build stage goes when Dioxus does.
- **Beta host:** `next.sandhouse.app` (DNS, TLS) for the beta.
- **CI:**
  - `ci.yml` gains `pnpm lint && pnpm test` (web), `xtask gen --check`
    and the `openapi.json` drift test.
  - `release-apps.yml` is rewritten per client: the shell, then Xcode
    builds for Apple, then GPUI.
- **Apple:** the Developer account pieces for Sparkle or the Mac App
  Store, and associated domains for universal links (the App ID already
  has them).

## Open questions

- **Mac distribution:** a direct DMG with Sparkle, the Mac App Store, or
  both?
- **Voice on desktop GPUI:** `webrtc-rs`, or keep calls web-only on
  Windows/Linux?
- **Offline on the web:** keep IndexedDB storage of documents
  (`device_docs/browser.rs`) in the Solid app, or make the web online-only
  and keep offline for the apps?
