# iOS and macOS apps

The apps are the same Dioxus UI as the website, compiled for iOS (`mobile`
feature) or macOS (`desktop` feature) instead of wasm. It runs in a native
window with Apple's web view drawing the page. There's no server inside:
server functions go over the network to a SandHouse server, as they do
from the browser.

## Setup (once)

- Xcode, selected as the developer tools:
  `sudo xcode-select -s /Applications/Xcode.app/Contents/Developer`
  (or prefix the commands below with
  `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`).
- An iOS simulator runtime matching Xcode (Xcode → Settings → Components).
- The dx CLI at the version in `build/dev/Dockerfile.app`:
  `cargo install dioxus-cli --version 0.7.10 --locked`
- Rust's iOS targets: `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`

## Building and running

`dx` turns the default features off and picks `mobile` or `desktop` by
platform. `--fullstack=false` skips building a server we don't run; leave
it off and dx builds one anyway, harmlessly.

| What | Command |
|---|---|
| iOS simulator, live | `dx serve --ios --fullstack=false` |
| macOS window, live | `dx serve --desktop --fullstack=false` |
| macOS `.app` + `.dmg` | `dx bundle --macos --release --fullstack=false` |
| Compile check only | `cargo clippy --no-default-features --features desktop` |
| Native unit tests | `cargo test --no-default-features --features desktop,server --lib native` |

(The `server` feature in the test command is only so the other unit
tests in the crate compile; it isn't used.)

Output lands in `target/dx/ant/`. The bundle is named after the crate
(`Ant.app`); the name people see is "SandHouse", from `Dioxus.toml`.

### Which server

Set at build time by `SANDHOUSE_SERVER_URL`. Without it, debug builds use
the dev stack (`http://localhost:8035`, which the simulator reaches too)
and release builds use `https://sandhouse.app`. To try the app against
production without the dev stack:

```sh
SANDHOUSE_SERVER_URL=https://sandhouse.app dx serve --ios --fullstack=false
```

That's the real site: signing in there signs in to your real account.

## How it differs from the browser

All of it is in `src/ui/native.rs`, behind the `native` feature.

- **Session.** The browser keeps the `ant_session` cookie; the app keeps
  the token in the Keychain and attaches it to every server function call
  as that same cookie. The server can't tell the difference.
- **Plain forms.** Sign in, sign up, sign out, password reset and the
  avatar forms post to `/api/...` and rely on the redirect. They're all
  `components::PostForm`: a plain form on the web, posted from Rust in the
  app, which keeps any new session cookie from the response and follows
  the redirect inside the app. A new form that posts to the server should
  use `PostForm` too.
- **`/api/...` URLs in the page** (avatars, post, card and board images,
  link icons) would resolve inside the app bundle. `use_api_proxy` fetches
  them from the server, signed in.
- **After signing in or out**, everything under `ui::Session` is rebuilt,
  so every page loads again as the new user.
- **"Copy link"** copies the website's address for the page.

## Not done yet

- **Google sign-in** is hidden: Google refuses sign-in in embedded web
  views. It needs the system's sign-in sheet (`ASWebAuthenticationSession`).
  App Review will then also want **Sign in with Apple** (guideline 4.8).
- **No server, no screen.** With the server unreachable the app shows a
  blank page. Reviewers test in Airplane Mode; it needs an offline state.
- **Signing and distribution.** Nothing is signed for the App Store or
  notarized for the `.dmg` yet; that needs the Apple Developer account.
- **App icon**, launch screen, push notifications instead of polling,
  share sheet.
- Links that leave the app (external sites, the OAuth consent page) aren't
  handled specially yet.
