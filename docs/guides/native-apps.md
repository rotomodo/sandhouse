# Native apps (iOS, macOS, Windows, Linux)

The apps are the same Dioxus UI as the website, compiled for iOS (`mobile`
feature) or the desktop (`desktop` feature: macOS, Windows, Linux) instead
of wasm. It runs in a native window with the system's web view drawing the
page: WKWebView on Apple platforms, WebView2 (Chromium) on Windows,
WebKitGTK on Linux. There's no server inside:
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
| Compile check only | `cargo clippy -p ant -p ant-ui -p ant-api -p ant-models --no-default-features --features desktop` |
| Native unit tests | `cargo test -p ant-ui --no-default-features --features desktop,server --lib native` |

The checks name the crates that go into the app (`-p …`): with the whole
workspace, `backend` would build too, and it's server only. (The `server`
feature in the test command is only so the other unit tests in `ui`
compile; it isn't used.)

Output lands in `target/dx/sandhouse/`. The binary is `sandhouse` (the
`[[bin]]` in Cargo.toml; the package is still `ant`), and dx names the
bundle after it (`Sandhouse.app`); the name people see is "SandHouse",
from `Dioxus.toml`.

## Windows and Linux

Only built and checked from Linux so far; neither has been tried by
people, and voice (WebRTC in WebKitGTK) is the part most likely to differ.

**Linux** needs WebKitGTK 4.1, GTK 3, libsoup 3, libxdo and OpenSSL 3 (the
last through Dioxus' devtools websocket), both to build and to run. On
Debian/Ubuntu: `libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
libxdo-dev libssl-dev pkg-config`. On NixOS, wrap each command below in:

```sh
nix-shell -p dioxus-cli pkg-config webkitgtk_4_1 gtk3 libsoup_3 xdotool openssl --run '…'
```

| What | Command |
|---|---|
| Linux window, live | `dx serve --linux --fullstack=false` |
| Linux build | `dx build --linux --fullstack=false` |
| `.deb`, `.rpm`, AppImage | `dx bundle --linux --release --fullstack=false --package-types deb` (or `rpm`, `appimage`) |

On NixOS the built binary can't find its libraries by itself (no
`/usr/lib`); run it with `LD_LIBRARY_PATH` set from `pkg-config
--libs-only-L webkit2gtk-4.1 gtk+-3.0 libsoup-3.0 cairo pango glib-2.0
gdk-pixbuf-2.0 atk openssl`, plus xdotool's `lib`. A distro's own binary
also only runs where glibc is at least as new as the build machine's, so
release builds belong on the oldest distro we support.

**Windows** builds best on Windows: `dx bundle --windows --release
--fullstack=false` makes the `.msi` / NSIS installer. From Linux,
[cargo-xwin](https://github.com/rust-cross/cargo-xwin) cross-compiles
the `.exe` (it downloads Microsoft's CRT and SDK headers, under their
licence). `dx --windows` alone still builds for the host, so give it the
target and xwin's environment:

```sh
rustup target add x86_64-pc-windows-msvc   # once
# needs cargo-xwin, clang and lld (nix: cargo-xwin llvmPackages.clang-unwrapped llvmPackages.bintools-unwrapped)
eval "$(cargo xwin env --target x86_64-pc-windows-msvc)"
dx build --windows --target x86_64-pc-windows-msvc --fullstack=false
```

That gives `target/dx/sandhouse/debug/windows/app/sandhouse.exe` and its
`assets/`. Compile check only: `cargo xwin clippy --target
x86_64-pc-windows-msvc` with the same `-p … --features desktop` as above.

### Packaging

dx names the packages, the Linux command and the Windows install folder
after the binary, hence `sandhouse` (`ant` is Apache Ant in Debian and
Fedora). The rest is in `Dioxus.toml`'s `[bundle]` (dx 0.7 doesn't read
its newer `[linux]` / `[windows]` sections yet):

- **Icons**: `build/icons/`, rendered from `icon.svg` by `render.sh`.
- **The menu entry**: `build/linux/sandhouse.desktop`, so it says
  "SandHouse"; dx would say "Sandhouse".
- **Dependencies** (`[linux.deb] depends`): Debian package names. dx puts
  the same list in the `.rpm`, where they'd mean nothing, so the release
  workflow swaps in library names (`libgtk-3.so.0()(64bit)` and so on)
  before building that one. A new system library goes in both lists.

### Releasing

`.github/workflows/release-apps.yml` builds the Windows installers (on
Windows) and the `.deb`, `.rpm` and AppImage (on Ubuntu 22.04, for an old
enough glibc) and publishes them as a release of the public
[Retomodo/sandhouse-releases](https://github.com/Retomodo/sandhouse-releases)
repo, with a `SHA256SUMS`. To release:

1. Bump `version` in the root `Cargo.toml` (the packages carry it).
2. Tag and push: `git tag app-v0.2.0 && git push origin app-v0.2.0`. The
   tag has to match the version.

`/download` (`crates/ui/src/pages/download.rs`) links to
`releases/latest/download/<file>`, so the file names never change between
releases; a test checks the page and workflow agree on them. The Nix
flake ([Retomodo/sandhouse-nix-flake](https://github.com/Retomodo/sandhouse-nix-flake))
picks up a new release on its own within a day.

The workflow needs a `SANDHOUSE_RELEASES_TOKEN` secret: a fine-grained
token with "Contents: read and write" on sandhouse-releases only.

Not done yet: code signing on Windows (SmartScreen warns until then; the
page says how to get past it), Flathub, the AUR, and an ARM build.

### Which server

Set at build time by `SANDHOUSE_SERVER_URL`. Without it, debug builds use
the dev stack (`http://localhost:8035`, which the simulator reaches too)
and release builds use `https://sandhouse.app`. To try the app against
production without the dev stack:

```sh
SANDHOUSE_SERVER_URL=https://sandhouse.app dx serve --ios --fullstack=false
```

That's the real site: signing in there signs in to your real account.

## Usage tests

Maestro drives the iOS app in the simulator: taps, typing, scrolling and
a screenshot at each step. The flows are in `tests/e2e/ios/flows/`.

```sh
brew install mobile-dev-inc/tap/maestro   # once
tests/e2e/ios/run.sh                      # every flow
tests/e2e/ios/run.sh 2-auth.yaml          # one
```

It only ever runs against the dev stack. It builds the app itself with
`SANDHOUSE_SERVER_URL` pinned to `http://localhost:8035`, refuses to run if
that variable points anywhere else, and stops if the dev stack isn't up.
Each run makes a fresh `@ios-e2e.test` account and deletes it through the
dev database container afterwards. Screenshots and a JUnit report land in
`target/ios-e2e/`.

## How it differs from the browser

All of it is in `crates/ui/src/native.rs`, behind the `native` feature.

- **Session.** The browser keeps the `ant_session` cookie; the app keeps
  the token in the OS's credential store (the Keychain on Apple platforms,
  Credential Manager on Windows, the Secret Service on Linux; a Linux
  desktop without one signs in on every launch) and attaches it to every server function call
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

## Google and Apple sign-in

Not built yet. The plan:

Both end the same way as password sign-in: the server makes a normal
session and the app keeps its token in the Keychain (see above). What's
new is how the app proves who the person is. Both use Apple's
AuthenticationServices framework, called from Rust through the
`objc2-authentication-services` crate, so no Swift is needed.

### Google: the system sign-in sheet

Google refuses sign-in inside an app's web view, so the app opens
Google's page in `ASWebAuthenticationSession`, the system sheet that
shares Safari's cookies and that Google allows.

1. The app makes a random secret (a PKCE verifier) and opens
   `/api/auth/google/login?app=<challenge>` in the sheet. The existing
   route runs as now; the flow cookie also records `app` and the
   challenge.
2. Google redirects back to `/api/auth/google/callback` as now. For an app
   sign-in, the server doesn't set a cookie. It stores a one-time code
   (good for a minute, tied to the user and the challenge) and redirects
   to `https://sandhouse.app/app/signed-in?code=…`.
3. That URL is an Associated Domain (an https callback, iOS 17.4+), so
   iOS hands it straight back to our app and not to a web page or another
   app.
4. The app posts the code and its verifier to a new
   `/api/auth/app/exchange` and gets the session token back. A stolen
   code is useless without the verifier, which never left the app.

Server work: the `app` flag in the flow cookie, a short-lived codes table
(a migration), the exchange route, and the `apple-app-site-association`
file at `/.well-known/` (nginx already passes that path through).

### Apple: the native Sign in with Apple sheet

1. The app shows `ASAuthorizationAppleIDProvider`'s sheet (Face ID, no
   web page), with a nonce. Apple returns an identity token (a signed
   JWT) and a one-time authorization code; the name and email come only
   the first time.
2. The app posts both, plus the name if any, to a new
   `/api/auth/apple/native`. The server checks the token's signature
   against Apple's keys, the issuer (`https://appleid.apple.com`), the
   audience (`app.sandhouse`) and the nonce. It then reuses
   `db::users::find_or_create_from_identity` with provider `"apple"`,
   exactly as Google does.
3. The server trades the authorization code for Apple's refresh token and
   stores it, because deleting the account must revoke it (see the
   [App Store checklist](app-store.md)). That trade needs a client secret:
   a JWT the server signs with a key from the developer portal (a `.p8`
   file, a new production secret).

Apple's emails may be private relay addresses, and Apple vouches for
them, so they count as verified, like Google's.

Sign in with Apple on the *website* is optional (Apple only requires it in
the app). It would need a Services ID and the web redirect flow; leave it
until someone asks.

### Before any of it

An Apple Developer Program membership, the App ID with the Sign in with
Apple and Associated Domains capabilities, and the `.p8` key. On Google's
side, the existing web client works for the system-sheet flow.

## Not done yet

Everything App Review needs, ticked off as it lands, is in the
[App Store checklist](app-store.md). On the app's own side:

- Google and Apple sign-in (above).
- **No server, no screen.** With the server unreachable the app shows a
  blank page.
- Links that leave the app (external sites, the OAuth consent page) aren't
  handled specially yet.
