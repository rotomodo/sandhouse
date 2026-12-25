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
  `cargo install dioxus-cli --version 0.8.0-alpha.4 --locked`
- Rust's iOS targets: `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`

## Building and running

`dx` turns the default features off and picks `mobile` or `desktop` by
platform. It builds a server alongside only for `web`, the one root
feature that turns on `dioxus/fullstack` (see `docs/guides/workspace.md`),
so native builds don't make a server they'd never run. `--fullstack=false`
below changes nothing by itself: in dx 0.7 it doesn't stop that server
build, so a native build would make one again if `fullstack` came back on
the root's `dioxus` dependency (and on Ubuntu 22.04, where the Linux
release is built, the server doesn't link: onnxruntime needs glibc 2.38).

| What | Command |
|---|---|
| iOS simulator, live | `dx serve --ios --fullstack=false` |
| macOS window, live | `dx serve --desktop --fullstack=false` |
| macOS `.app` + `.dmg` | `dx bundle --macos --release --fullstack=false` (for trying; releases use `build/macos/release.sh`, see [The Mac release](#the-mac-release)) |
| Compile check only | `cargo clippy -p ant -p ant-ui -p ant-api -p ant-models --no-default-features --features desktop` |
| Native unit tests | `cargo test -p ant-ui --no-default-features --features desktop,server --lib native` |

The iOS simulator build gets its entitlements (Sign in with Apple, the
Keychain) from `build/ios/simulator.entitlements`, which the
root `build.rs` links into the binary, as Xcode does. dx alone signs
it with none: Sign in with Apple fails at once (error 1000) and the
Keychain won't keep the session (-34018). Not dx's `--apple-entitlements`:
that puts them in an ad-hoc signature, and macOS won't launch the app
("Code has restricted entitlements").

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
nix-shell -p dioxus-cli pkg-config webkitgtk_4_1 gtk3 libsoup_3 xdotool openssl dbus --run '…'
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

- **Icons**: `build/icons/`, rendered from `icon.svg` by `render.sh`. The
  Mac app's `.icns` is made from `1024x1024.png` by `build/macos/release.sh`,
  not by dx (whose `.icns` is upscaled from the 32px PNG).
- **The menu entry**: `build/linux/sandhouse.desktop`, so it says
  "SandHouse"; dx would say "Sandhouse".
- **Dependencies** (`[linux.deb] depends`): Debian package names. dx puts
  the same list in the `.rpm`, where they'd mean nothing, so the release
  workflow swaps in library names (`libgtk-3.so.0()(64bit)` and so on)
  before building that one. A new system library goes in both lists.
- **WebView2** (`[bundle.windows] webview_install_mode`): the NSIS
  installer runs Microsoft's bootstrapper on every install without
  checking first, so it's silent; otherwise it shows "already installed"
  as an error on nearly every machine. The `.msi` doesn't install
  WebView2 at all.
- **Signing**: both installers, with Azure Artifact Signing; see
  [Signing the Windows app](#signing-the-windows-app).

### Releasing

`.github/workflows/release-apps.yml` first runs the desktop clippy (on
Linux; CI doesn't, and a warning stops the run before any platform
builds), then builds the Windows installers (on
Windows), the `.deb`, `.rpm` and AppImage (on Ubuntu 22.04, for an old
enough glibc; dx is built from source there, since Dioxus's prebuilt one
needs a newer glibc, and cached by version) and the Mac's `.dmg` (on
macOS, signed and notarized: [The Mac release](#the-mac-release)) and
publishes them as a release
of the public
[Rotomodo/sandhouse-releases](https://github.com/Rotomodo/sandhouse-releases)
repo, with a `SHA256SUMS`. To release:

1. Bump `version` under `[workspace.package]` in the root `Cargo.toml`
   (every crate and package carries it). Do it in the commit you tag:
   the server deploys from `main` and tells the apps that version is out
   (see below), so bumping early shows "update available" for a download
   that isn't there yet.
2. Tag and push: `git tag app-v0.2.0 && git push origin app-v0.2.0`. The
   tag has to match the version.

`/download` (`crates/ui/src/pages/download/`) links to
`releases/latest/download/<file>`, so the file names never change between
releases; a test checks the page and workflow agree on them. The Nix
flake ([Rotomodo/sandhouse-nix-flake](https://github.com/Rotomodo/sandhouse-nix-flake))
picks up a new release on its own within a day.

The workflow needs a `SANDHOUSE_RELEASES_TOKEN` secret: a fine-grained
token with "Contents: read and write" on sandhouse-releases only, and the
release key (see [Updating itself](#updating-itself)): a tagged release
stops without it.

Not done yet: an Intel Mac build, Flathub, the AUR, and an ARM Linux
build.

### Signing the Windows app

Both installers (the NSIS setup `.exe` and the `.msi`) are signed with
Azure Artifact Signing, so Windows names the publisher instead of
"Unknown publisher". dx runs `[bundle.windows] sign_command` on each
installer it makes, which is `build/windows/sign.ps1`: signtool with
Microsoft's plugin (the `Microsoft.ArtifactSigning.Client` NuGet package's
`Azure.CodeSigning.Dlib.dll`, on .NET 10), a `metadata.json` naming the
account, and Microsoft's timestamp (the certificates last three days; the
timestamp keeps the signature good after). Without its variables the
script leaves the file unsigned, so a local `dx bundle --windows` still
works; a tagged release fails instead.

The app's own `.exe` inside isn't signed: dx 0.7.10 only signs what it
bundles, and copies the `.exe` in fresh on every build. Windows only checks
the installer people download (and the one the app updates itself with).

SmartScreen still warns about a signed installer until the certificate
has built up reputation over many downloads, so `/download` keeps its
"More info → Run anyway" note.

The workflow's `windows` job logs in to Azure without a password: GitHub
gives the job an OIDC token, which Azure accepts because the app
registration has a federated credential for this repo's `release`
environment. Set up once:

1. **Azure**: an Artifact Signing account (`sandhouse-artifacts`, East US,
   so `https://eus.codesigning.azure.net`), a validated identity, and a
   Public Trust certificate profile (`rotomodo-public-signing`).
2. **Azure**: an app registration with a federated credential: GitHub
   Actions, organization `Rotomodo`, repository `sandhouse`, entity
   **Environment**, name `release` (subject
   `repo:Rotomodo/sandhouse:environment:release`).
3. **Azure**: on the signing account's Access control (IAM), the role
   **Artifact Signing Certificate Profile Signer** for that app
   registration.
4. **GitHub**: an environment named `release`
   (`gh api -X PUT repos/Rotomodo/sandhouse/environments/release`) with
   the secrets `AZURE_CLIENT_ID` and `AZURE_TENANT_ID` (the app
   registration's overview) and `AZURE_SUBSCRIPTION_ID` (the signing
   account's): `gh secret set AZURE_CLIENT_ID --env release`, and so on.

The account, profile and endpoint are in the job's `env`. A `403` while
signing usually means the endpoint's region doesn't match the account's,
or the role isn't assigned. GitHub's OIDC token lasts five minutes and
the compile before signing takes far longer, so `sign.ps1` asks for a
fresh one and runs `az login` again before each file; without that,
signing fails with `AADSTS700024: Client assertion is not within its
valid time range`.

### The Mac release

`build/macos/release.sh` makes `SandHouse-macos-arm64.dmg` (what
`/download` links to) and `SandHouse-macos-arm64.app.tar.gz` (what the app
updates itself from). The release workflow's `macos` job runs it; it runs
the same on any Mac with Xcode and dx, unsigned unless it's given the
signing variables its header lists. It works around dx 0.7.10's bundler,
which writes an Info.plist of its own without `Dioxus.toml`'s
`[permissions]` and `[macos]` (no microphone string, so voice would get
silence): it keeps the bundle and puts the build's Info.plist back. Then
`build/macos/sign.sh`, in its release mode (the hardened runtime and a
secure timestamp, which notarization needs), and Apple's notary service,
for the app and then the disk image.

Apple silicon only: browsers on every Mac say "Intel", so `/download`
says so on the card. An Intel or universal build would need a second
target and `lipo`.

What it needs from the developer portal, once (Xcode → Settings →
Accounts can make the certificate too):

1. A **Developer ID Application** certificate. Export it with its key
   from Keychain Access as a `.p12`, with a password: in "My
   Certificates", the one named "Developer ID Application: …" (not
   "Apple Development" or "Apple Distribution"). If the job says
   `APPLE_CERTIFICATE has no valid Developer ID Application certificate`,
   the identities it lists above that show which one was exported.
2. A **Developer ID provisioning profile** for `app.sandhouse` with that
   certificate (Profiles → + → Developer ID), which grants the app id the
   entitlements claim. It has no Sign in with Apple: Apple doesn't give
   that to Developer ID apps, so the Mac app signs in with Apple through
   the browser (see [Apple in the Mac app](#apple-in-the-mac-app-the-browser)).
3. An **App Store Connect API key** for notarization (Users and Access →
   Integrations → App Store Connect API, "Developer" access): the `.p8`,
   its key id and the issuer id.

Then, as the repository's Actions secrets (this repo's, where the
workflow runs):

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | `base64 < developer-id.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12`'s password |
| `APPLE_PROVISIONING_PROFILE` | `base64 < SandHouse_Developer_ID.provisionprofile` |
| `APPLE_NOTARY_KEY` | the `.p8` file as it is |
| `APPLE_NOTARY_KEY_ID` | its key id |
| `APPLE_NOTARY_ISSUER` | the issuer id |

A tagged release stops without them; a run by hand from the Actions tab
builds unsigned, to try the build. A run by hand asks which platforms to
build: untick the ones you aren't trying, as macOS runners bill 10x Linux's
minutes and Windows 2x. A run by hand on `main` also saves the Rust caches
the next tag's run starts from (a tag's own caches can't be reused).

When a tag's run fails on Linux only, fix it on `main`, then run by hand
with only Linux ticked and `publish_with` set to the tag run's id (from its
URL): that publishes the release with the tag run's signed Windows and Mac
builds, so they aren't built again. To try a signed one locally:

```sh
SANDHOUSE_SIGN_IDENTITY="Developer ID Application: …" \
SANDHOUSE_PROFILE=path/to/developer-id.provisionprofile \
build/macos/release.sh
```

(plus `SANDHOUSE_NOTARY_KEY`, `_KEY_ID` and `_ISSUER` to notarize too).

### Versions and updates

The server says which versions it works with: `api::app_version` returns the newest (the server's own
version) and the oldest it still works with
(`models::app_version::MIN_APP_VERSION`). The app asks before showing
anything, and every six hours after (`ui::native::gate`):

- **Older than the minimum:** "Time to update", with an update button,
  in place of the app.
- **Older than the newest:** a small "SandHouse 0.2.0 is out" card in the
  corner with an "Update" button, until it's dismissed. A copy that
  updates itself (below) shows "Restart to update" instead, once the new
  version is downloaded.
- **No answer:** "Can't reach SandHouse", trying again every few
  seconds, with a button to try now. With screens kept from last time
  (`ui::cache`), the app instead opens on them straight away, with
  "Connecting…" and then, if no answer comes, an "Offline" line with the
  same button. The app stays in one place in the tree whatever the check
  says, so the answer coming in doesn't rebuild it.
- **A 404** (a server from before this check, like a dev stack that
  hasn't been rebuilt): nothing to compare, so the app carries on.

Raise `MIN_APP_VERSION` when a server change breaks apps already out
there: a server function removed, renamed or given different arguments,
or a wire type changed in a way they can't read. Set it to the first
version with the matching change, and release that version before the
server change deploys, or everyone on an older app is cut off with
nothing to update to. Never change `app_version` itself: every app
ever released calls it.

To see each screen without a real release, point a debug build at a
server that answers `/api/app/version` with the versions you want
(`SANDHOUSE_SERVER_URL`, below), or at nothing at all for the offline
screen.

### Updating itself

On Windows, the Mac and the AppImage the app updates itself, as Discord
does (`ui::native::update`, through
[cargo-packager-updater](https://docs.rs/cargo-packager-updater)):

1. **At launch**, before the app shows (the gate holds it back), it reads
   `latest.json`, waiting 4 seconds at most. If there's a newer version
   it shows "Updating SandHouse…" with the download's progress, checks
   the signature, puts the new version in place, starts it and quits.
   Offline, too slow, or any error: the app starts as it is. "Not now"
   opens the app and keeps downloading, for a restart later.
2. **While it's open**, every six hours (the gate's `RECHECK`), and when
   the server says a newer version is out, it reads `latest.json` again
   and downloads in the background. Then the corner card says "SandHouse
   0.2.0 is ready" with "Restart to update", which puts in the downloaded
   file at once.
3. **"Time to update"** (older than the minimum) uses the same code: the
   downloaded file if there is one, or else it downloads now.

| Install | Found by | Replaced with |
|---|---|---|
| AppImage | `$APPIMAGE` is set | the new AppImage, then started |
| Windows, NSIS | `uninstall.exe` next to the `.exe` | the setup run silently (`/S`) into the same folder by a helper, which then starts the app |
| Windows, `.msi` | under `%ProgramFiles%` | msiexec `/passive /norestart` by the same helper (per machine, so Windows asks for an admin's consent) |
| Mac `.app` | in a `.app` this user can replace, not on the disk image or translocated | the new `.app`, then opened |

Windows won't replace a running `.exe`, so there the app starts a hidden
PowerShell helper and quits. The helper waits for the app's process to
exit (by its id; after a minute it stops it), runs the installer, logs its
exit code, deletes it, and starts the app again, new version or not.

The NSIS installer is per user (`install_mode = "CurrentUser"` in
`Dioxus.toml`, dx's default too): it installs to
`%LOCALAPPDATA%\Programs\Sandhouse` without asking for an admin, so
updating never does either. The `.msi` is per machine (dx's WiX template
hard-codes it), so an update there shows a UAC prompt.

A Mac app this user can't replace (a standard account's
`/Applications`), or one run from the disk image or translocated, gets
the download page with a line saying why, in place of an admin password
prompt. The `.deb` and `.rpm` belong to the package manager, and Nix
updates on its own, so they get the link; so does iOS (later, the App
Store).

**When an update doesn't take.** Every step goes to `update.log` in the
app's data folder: the check, the download, the signature, the handover
to the installer, and on Windows the helper's own lines (prefixed
`helper:`) with the installer's exit code. msiexec also writes a verbose
`update-msi.log` beside it.

| | Data folder |
|---|---|
| Windows | `%LOCALAPPDATA%\sandhouse\` |
| Mac | `~/Library/Application Support/sandhouse/` |
| Linux | `~/.local/share/sandhouse/` |

Before handing over, the app notes the update in `update.json` there. The
copy that starts next compares its own version: if it's still the old
one, the corner card says "Couldn't update to 0.2.0" with a Download
link (hover it for the log's last error), and that version isn't
installed again by itself, at launch or in the background, so a broken
update can't loop. A newer release, or installing it by hand, clears it.
Downloads go in `updates/` there, emptied at each launch.

The app reads `latest.json` from the newest release
(`releases/latest/download/latest.json`), which the release workflow
writes: each update file with its minisign signature, keyed
`os-arch-kind` (`windows-x86_64-nsis`). So an app only finds a version
that's really out, even when the server already says a newer one is.
Adding a platform means a file for it in the release and an `add …`
line in the workflow's "Sign the updates" step, as the Mac's
`add macos-aarch64-app …` is.

Every update is checked against the release key's public half, built
into the app at release time. A build without it (any build but the
release workflow's) never updates itself.

**The release key.** Made once, with
[minisign](https://jedisct1.github.io/minisign/), and without a password
(`-W`), as the workflow can't type one:

```sh
minisign -G -W -p sandhouse-update.pub -s sandhouse-update.key
base64 < sandhouse-update.pub | tr -d '\n'   # the variable's value
```

- **`SANDHOUSE_UPDATE_KEY`**, a repository *variable*: that base64 of the
  `.pub` file. Not a secret; it's in every app.
- **`SANDHOUSE_UPDATE_SECRET_KEY`**, a *secret*: the `.key` file as it
  is, both lines (`gh secret set SANDHOUSE_UPDATE_SECRET_KEY <
  sandhouse-update.key`). minisign can't read it as one line ("Error while
  loading the secret key file"), so the workflow puts a one-line paste
  (the file base64'd, or just its key line) back into two first.

Keep a copy of the `.key` somewhere safe. If it's lost, apps already out
there refuse anything signed with a new one, and everyone has to download
the next version by hand once. Replacing it on purpose takes one release
built with the new public key but signed with the old secret key, which
the workflow's check that the two halves match would have to skip for
that release; after it, switch the secret.

**Trying an update without a release.** Build and install a release
build with `SANDHOUSE_UPDATE_KEY` set to a key of your own and
`SANDHOUSE_UPDATE_URL` pointing at a `latest.json` you serve yourself
(both are read at build time):

1. Make a key pair as above (`minisign -G -W …`), and export the public
   half's base64 as `SANDHOUSE_UPDATE_KEY`.
2. Bundle the version to update *from*, with
   `SANDHOUSE_UPDATE_URL=http://<host>:8000/latest.json`, and install it.
3. Bump the version in `Cargo.toml`, bundle again (same variables), sign
   the update file (`minisign -S -s key -m <file>`), and write a
   `latest.json` like the workflow's: `version`, and under `platforms` the
   install's key (`windows-x86_64-nsis`, `macos-aarch64-app`, …) with the
   file's `url`, `format` and `signature` (`base64 -w0 <file>.minisig`).
4. Serve the folder (`python3 -m http.server 8000`) and start the old
   copy: it should update at launch. To see "Restart to update" instead,
   press "Not now" while it downloads.
5. To see a failure, serve a `latest.json` naming a higher version whose
   file is the *old* build (signed): the app restarts as the old version
   and says it couldn't update. `update.log` shows each step.



A Mac App Store build, when there is one, must be built without the key:
Apple doesn't allow apps that update themselves, and the sandbox couldn't
replace the app anyway.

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

All of it is in `crates/ui/src/native/`, behind the `native` feature.

- **Session.** The browser keeps the `ant_session` cookie; the app keeps
  the token in the OS's credential store (the Keychain on Apple platforms,
  Credential Manager on Windows, the Secret Service on Linux; a Linux
  desktop without one signs in on every launch) and attaches it to every server function call
  as that same cookie. The server can't tell the difference.
- **Plain forms.** Sign in, sign up, sign out, password reset and the
  avatar forms post to `/api/...` and rely on the redirect. They're all
  `components::PostForm`: a plain form on the web, posted from Rust in the
  app, which keeps any new session cookie from the response and follows
  the redirect inside the app. With no redirect to follow (offline, a
  server error) it says why under the form, where the browser would have
  shown a page of its own; the submit button waits meanwhile
  (`form[aria-busy]` in `native.css`). A new form that posts to the
  server should use `PostForm` too.
- **`/api/...` URLs in the page** (avatars, post, card and board images,
  link icons, the LaTeX PDF pane and its pictures) would resolve inside
  the app bundle. `use_api_proxy` fetches them from the server, signed
  in. So the page asks for a path (`/api/...`), never the server's full
  address, which the web view would fetch without the session. Uploaded
  pictures (cards, pages, slides) and LaTeX files are kept as they come,
  in the open board's folder on the device (`device_docs::keep_file`), and
  served from there when the server can't be reached.
- **After signing in or out**, everything under `ui::Session` is rebuilt,
  so every page loads again as the new user.
- **Downloads** (`components::download`, `native::download`): the web
  views won't save a file (WKWebView cancels downloads unless the app takes
  them, Dioxus has no way to, and its navigation guard turns away links to
  `/api/...`), so the app fetches it from Rust, signed in, and keeps it in
  the Downloads folder under a free name ("notes (1).pdf"), then shows it
  in Finder, Explorer or the file manager (`ShowItems` over D-Bus, else
  the folder). iOS offers it in the share sheet instead. A channel's
  picture opens at full size in the system's viewer. A new download goes
  through `download`, `save_text` or `DownloadLink`, never a link with
  `download`, a blob link or `window.open`.
- **Share** (`components::share`) shares the website's address for the
  page: the system's share sheet on iOS, its share menu on the Mac
  (`native::share`), the Web Share API or the clipboard elsewhere.
- **The website's pages for newcomers and search engines** (About, the
  help centre, Download, the blog) aren't in the apps
  (`pages::website`). Links to them (`components::WebsiteLink`: the
  footer, the account menu's Help) open them on the website in the
  system's browser; their addresses in the app show a button that does
  the same. Support, Terms and Privacy stay in the apps: App Review looks
  for them there, and the contact form sends as the signed-in account.
- **Checking the server first** (`gate`): see
  [Versions and updates](#versions-and-updates).
- **The window** (desktop, `window`): opens where it was left, kept in
  `window.json` in the data folder (`~/.local/share/sandhouse` on Linux;
  on Wayland only the size, as windows can't see where they are). The
  first launch opens at 1280×840. On the Mac, closing it (its button,
  Cmd+W) only hides it, so the app keeps running and notifications still
  come; the Dock icon brings it back and Cmd+Q quits. Elsewhere closing
  quits.
- **What desktop apps do with their page** (desktop, `webview`), all in
  one script put in once, at the root:
  - the right-click menu in text fields and on selected text (cut, copy,
    paste, spelling). Release builds of Dioxus block it everywhere, for
    its Reload and Inspect items; elsewhere it stays blocked, for the
    board's own menus;
  - zoom with Ctrl (Cmd) and +, - and 0, kept in `view.json` beside
    `window.json`, unless the page took the key itself (the diagram
    editor zooms its canvas with the same keys);
  - back and forward from the mouse's side buttons and Alt+Left / Right
    (Cmd+[ / ] on the Mac), outside text fields;
  - the window opening in the page's background color from last time
    (also in `view.json`), so a dark theme doesn't flash white.
- **Files dropped from outside.** A web view opens a file dropped where
  nothing takes it in place of the app, with no way back: the page
  (`webview`) and the navigation handler (`window::config`, which turns
  away `file:`) both stop that. On Windows, wry's drop handler replaces
  WebView2's own, which stops the page's drag and drop (cards, the page
  tree, spaces), so it's off there, and Dioxus can't see dropped files:
  the page reads them instead. A place that takes dropped files uses
  `components::take_dropped_files`, never `event.files()` alone.
- **Files picked in a file input.** Dioxus stops every tap on a file
  input and shows a file dialog from Rust (rfd), which it has on the Mac,
  Windows and Linux only: on iOS nothing opened. There the page lets the
  tap through, so WKWebView's own picker opens (photos, the camera,
  Files), and the files are read in the page, as Dioxus knows only their
  names (`page_files`). An input's `onchange` uses
  `components::take_picked_files`, never `event.files()` alone; a plain
  form (`use_form_submit`) swaps them in itself. Open the picker with the
  tap itself (a `label` around or for the input), not a script's
  `click()`, which iOS ignores once it's out of the tap.
- **One copy at a time** (Windows and Linux, `instance`): the first copy
  listens on a local socket (`$XDG_RUNTIME_DIR/sandhouse-<server>.sock`)
  or named pipe (`\\.\pipe\app.sandhouse.<user>.<server>`); a second
  launch tells it to bring its window forward, and quits. Named for the
  server, so a dev build runs beside the installed app. Anything that
  starts a new copy before this one quits (the AppImage's update) calls
  `instance::release` first. The Mac's system does this itself.
- **An MCP server for assistants on the computer** (desktop, `agents`):
  started as `SandHouse --mcp <assistant>`, the program opens no window
  and passes an assistant's messages to the server's `/mcp`, with a token
  the app made when the assistant was connected under Account → Access
  tokens. See [MCP](mcp.md#assistants-on-this-computer). To try it from a
  dev build: `printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
  | target/debug/sandhouse --mcp claude-code`.
- **Kept on the device** (`ui::stored`): small things remembered between
  launches, like which side panel rows are open, are files in the same
  data folder's `stored/` (on iOS, the app's own `Application Support`),
  not the web view's `localStorage`, which isn't sure to outlast the app.
  The website keeps them in `localStorage`. New things like that should
  go through `stored` too.
- **The documents of the boards you've opened** (`ui::device_docs`):
  pages, folders, LaTeX documents, work items' bodies, decks, quizzes,
  diagrams and slides, kept whole in the data folder's
  `docs/<server>/<board>/`, so they open and change offline as they
  were when last open. Only the board open is kept in step; one you've
  left with changes not sent yet (listed in `unsent.json`) sends them
  from the shell (`BoardSyncs`) until they're gone. The rest of your
  boards are checked every 5 to 10 minutes, like a file sync
  (`BackgroundBoards`): one small request says where each stands
  (`api::sync::board_marks`: how often its list changed, and its
  documents' edit numbers summed), and only those that moved since their
  mark in `marks.json` are pulled, one at a time, then let go of from
  memory. Those, and any never opened here, also get the board and its
  side panel cached (`api::boards::kept_board`, which unlike `/nav`
  doesn't count you as active), so they open offline.
  Changes go up once there's a connection
  (see [Editing together](co-editing.md) and
  [the plan](../plans/document-store.md)). Preferences → "On this
  device" lists each board with its size, to remove it from the device
  until it's opened again. Signing out wipes them.
- **What it showed last time** (`ui::cache`): the screens you've opened
  are kept in the system's cache folder, so the app opens on them before
  the server answers, then fetches each again. `Gate` lets the app
  through at once when there's something kept, with "Connecting…" or,
  if the server can't be reached, "Offline". Signing in or out wipes it,
  and so does a new version of the app. See
  [UI building blocks](ui-building-blocks.md#showing-what-was-loaded-before).
- **Links out of the app** (`http(s)`, `mailto:`) open in the system's
  browser: Dioxus does that itself. It does the same with links to the
  app's own paths, which the browser can't open, so `links::ServerLinks`
  takes those first: a plain link (rendered Markdown, or any `a` Dioxus
  made without a click handler) to a page goes through the router, and
  one to `/api/...` (or the same on the server's address) is downloaded,
  with any error in the corner. Links to the rest of the website still
  open in the browser (`WebsiteLink`).
- **Other windows** (desktop, `window::open_window`): where the website
  uses `window.open` (the slides' presenter view), which the web views
  don't do, the app opens a window of its own: the app again, on that
  page, named so a second click brings it forward. It leaves the main
  window's jobs to it (`in_second_window`): remembering its place, the
  version check, being the one copy, the Linux window buttons and
  notifications. On Windows and Linux they close with the main window
  (`close_others`), or the app would run on without it. Its windows can't share a `BroadcastChannel`, so the
  presenter view and the room's keep to the same slide through Rust
  (`slides::present`). iOS has no presenter view.
- **Tabs** (desktop, `tabs`): a strip down the main window's right edge,
  for whoever's signed in, to keep several pages open and flip between
  them. The router's history is `tabs::TabbedHistory`, one Back / Forward
  stack per tab, so Back and the back arrows stay inside a tab;
  switching points the router at another tab's page, which is drawn
  afresh (from `ui::cache`, so at once) and scrolled back to where it
  was. Only one page is ever in the document: pages look things up in
  the whole document and listen for keys on the window, so a hidden copy
  would answer too. Ctrl+Tab goes back to the last tab (held, further
  back), Ctrl+1–9, Ctrl+T and Ctrl+W, and Ctrl+click or a middle click
  on a link opens it in a new tab (Cmd on the Mac, except Ctrl+Tab).
  Names show beside the icons on wide windows if you ask; narrower ones
  get icons only, and phone-sized ones no strip (`tabs.css`). Kept in
  `tabs.json` beside `window.json`, with whose they are: the app opens
  on the tab that was open. Things pinned to the window's right edge
  make room with `--tabs-w` (the side panel, the update banner).
- **No menu in the window** (Windows, Linux): Dioxus's default Window and
  Edit menu is turned off (`window::config`); the web view handles copy,
  paste and undo itself. The Mac keeps it, as the system's menu bar (Quit,
  Copy, Paste).
- **No title bar on Linux** (`chrome`): on Wayland tao would add a GTK
  header bar above the app, so the window has no decorations and the
  app's top bar stands in. Dragging it (anywhere but its buttons and
  links) moves the window, and so does the empty
  page on screens with no bar (sign-in, the gate's); double-clicking
  maximizes. The window buttons sit in the top right corner, the ones
  GTK's `gtk-decoration-layout` names (GNOME: just close), and the bars
  at the window's top leave room for them (`--window-controls-w` in
  `native.css`). A new bar that can sit at the very top of the window
  needs adding to both: the drag selectors in `chrome.rs` and the padding
  rule in `native.css`. tao resizes the window from its edges.
- **Turning the phone** (iOS: portrait and both landscapes, in
  `Dioxus.toml`; iPhone only, not upside down). Sideways, a phone keeps
  the phone layout: every stylesheet's phone rule is
  `(max-width: 720px), (max-height: 500px) and (pointer: coarse)`, not the
  width alone (see "Phones" in `base.css`; `swipes.js` has it too). The
  notch is then on a side, and iOS keeps the same strip clear on the
  other: `--gutter` is at least `--safe-left` / `--safe-right`, so
  anything padded with it is clear. Something pinned to the screen's edges
  some other way (`position: fixed`, a negative margin that bleeds past
  the gutter) pads its contents with `--safe-left` / `--safe-right`, as the
  board's pane and drawer and Messages do, and puts `--gutter` back to
  `--gutter-base` inside, or what's in it is inset twice. Rotating doesn't
  reload the page, so a script that places something from a measurement
  re-measures on `resize`, or closes it (the Markdown editor's menus).
- **The window can go while the app stays** (iOS: `scenes`,
  `page_process`). iOS takes back the memory of an app in the background
  two ways without ending it: it disconnects the window's scene, or kills
  WebKit's page process. Either left a blank screen until a force quit.
  The app now opens a new window, at its first screen. So `App` can mount
  more than once in a process, one window after another: keep nothing of a
  window (its web view, say) in a static without replacing it when the
  next one starts, as `keyboard` does. The page can't be reloaded instead:
  Dioxus sends a page its DOM once, at the first `initialize`, so don't
  call the web view's `reload` (or load another URL into it).
- **`document::eval` can run before the page has what was just rendered.**
  The desktop and phone apps send the page's changes over a websocket,
  and scripts by another way, so a script started while rendering (a
  `use_hook`, a `use_effect`) can look for an element that's only there
  a moment later, or find the one it replaces still there. In the browser
  the changes always land first. A script that needs its element waits
  for it, and an element that's made again gets an id of its own: see
  the Markdown editor's `cm_bridge.js` and `CodeEditor`'s mount id.

## Google and Apple sign-in

All end the same way as password sign-in: the server makes a normal
session and the app keeps its token in the credential store (see above).
What differs is how the app proves who the person is.

### Google on the desktop, Apple on the Mac: the system's browser

Built (`ui::native::browser_sign_in`, `backend::auth::app_sign_in`, whose
module comment has the whole flow). Google refuses sign-in in a web view, so
"Continue with Google" opens the system's browser, RFC 8252 style:

1. The app listens on a free port on 127.0.0.1, makes a PKCE verifier and
   a state, and opens `/api/auth/google/app?port=…&state=…&challenge=…`.
   That starts the usual Google flow; the flow cookie also carries the
   port, state and challenge.
2. Back at `/api/auth/google/callback`, the browser isn't signed in.
   It's redirected to `http://127.0.0.1:<port>/?state=…&code=…`, where
   the app answers with a "you can close this tab" page. Cancelling on
   Google's page, or a suspended account, sends `error=…` instead, so the
   app stops waiting.
3. The app posts the code and its verifier to
   `/api/auth/google/app/finish`, a form like the others (`PostForm`'s
   path), which sets the session cookie and redirects.

The code isn't stored: it's sealed with the cookie key (`COOKIE_KEY`):
who, the challenge, and two minutes. So it could be traded twice in that
time, but only with the verifier, which never leaves the app. Google sees
the server's existing web client, so nothing changes in Google's console.

The app waits ten minutes; clicking again starts over. Leaving the sign-in
page stops it.

### Apple in the Mac app: the browser

Apple doesn't grant Sign in with Apple to Developer ID apps, which is how
the Mac app ships (a `.dmg`, not the Mac App Store), so it can't show
Apple's sheet. "Continue with Apple" there runs the Google flow above
with Apple's web sign-in in the middle (`routes::apple`):

1. The app opens `/api/auth/apple/app?port=…&state=…&challenge=…`, which
   redirects to Apple's page as the **Services ID** (APPLE_SERVICES_ID),
   asking for the email and with a nonce's hash.
2. Apple posts the result (an identity token and a one-time code) to
   `/api/auth/apple/callback`. That's a cross-site POST, so no cookie of
   ours comes with it: what the callback needs (the app's port, state and
   challenge, and the nonce) rides in Apple's `state`, sealed with the
   cookie key. The token is checked as the sheet's is, with the Services
   ID as its audience; the code is traded for a refresh token the same
   way. Then the browser goes to `http://127.0.0.1:<port>/` with a code,
   as Google's does.
3. The app trades it at `/api/auth/apple/app/finish`.

The Services ID is grouped with the App ID, so Apple gives a person the
same id (`sub`) in both, and their iPhone and Mac sign-ins are one
account. Revoking a refresh token has to name the client it was issued
to, so `user_identities.refresh_token_client` records which.

Set up once, in the developer portal: Identifiers → + → **Services IDs**,
e.g. `app.sandhouse.signin`; tick Sign in with Apple → Configure: primary
App ID `app.sandhouse`, domain `sandhouse.app`, return URL
`https://sandhouse.app/api/auth/apple/callback`. Then APPLE_SERVICES_ID
on the server; the same `.p8` key signs for both. Without it, the Mac
app's Apple button lands on a 503. Apple only sends the browser back to
an https address it was given, so this can't be tried against the local
dev stack; the dev server's own address isn't one.

### Apple platforms

Apple's AuthenticationServices framework, called from Rust through the
`objc2-authentication-services` crate, so no Swift is needed. Sign in
with Apple and Google's sheet are built (below).

### Google on iOS: the system sign-in sheet

Google refuses sign-in inside an app's web view, so the app opens
Google's page in `ASWebAuthenticationSession`, the system sheet that
shares Safari's cookies and that Google allows.

Built (`ui::native::web_auth`, with `browser_sign_in`'s flow). The
desktop's, with a different way back:

1. The app opens `/api/auth/google/app` in the sheet, as the desktop
   does, but with no port.
2. The callback redirects to `app.sandhouse://signed-in?state=…&code=…`
   (`app_sign_in::APP_CALLBACK`) instead of the loopback address.
3. The sheet was started for that scheme, so it closes on that redirect
   and hands the address to the app. Only the session the app started
   gets it: another app claiming the scheme can't. (An https callback
   through Associated Domains needs iOS 17.4; the app supports 17.0.)
4. The app posts the code and its verifier to
   `/api/auth/google/app/finish`, as the desktop does.

The sheet isn't ephemeral, so someone signed in to Google in Safari is
signed in there too. Nothing changes in Google's console: Google only ever
sees the server's web client.

### Apple: the native Sign in with Apple sheet

Built on both sides: the app's button and sheet (`ui::native::apple`,
"Continue with Apple" on `/signin` and `/signup` in the iOS app; the Mac
app uses the browser, above), and the server (`backend::auth::apple`,
`routes::apple`).

1. The app makes a random nonce and shows
   `ASAuthorizationAppleIDProvider`'s sheet (Face ID, no web page),
   asking for the `email` scope and passing the nonce's SHA-256 in hex.
   Apple returns an identity token (a signed JWT) and a one-time
   authorization code. We don't keep the name Apple offers.
2. The app posts `identity_token`, `authorization_code` and the raw
   `nonce` as a form (`PostForm`, like password sign-in) to
   `/api/auth/apple/native`. The server checks the token's signature
   against Apple's keys, the issuer (`https://appleid.apple.com`), the
   audience (APPLE_CLIENT_ID, `app.sandhouse`) and the nonce, then reuses
   `db::users::find_or_create_from_identity` with provider `"apple"`,
   exactly as Google does. Success redirects like any sign-in; failures go
   to `/signin?error=apple` (or `apple-email`).
3. The server trades the authorization code for Apple's refresh token and
   keeps it (`user_identities.refresh_token`); deleting the account
   revokes it (see the [App Store checklist](app-store.md)). Both calls
   authenticate with a client secret the server signs with the `.p8` key
   (APPLE_TEAM_ID, APPLE_KEY_ID, APPLE_PRIVATE_KEY).

Apple's server-to-server notifications (a person deleting their Apple
account, or stopping their relay email) aren't handled yet; the App ID's
endpoint is left blank until they are.

Apple's emails may be private relay addresses, and Apple vouches for
them, so they count as verified, like Google's.

Closing the sheet does nothing; any other failure (including a build
without the entitlement, where Apple answers at once with error 1000)
goes to `/signin?error=apple`, and the app logs Apple's reason to stderr.

#### Signing the Mac app

The Mac app claims no restricted entitlement any more (its Apple sign-in
is the browser's), so a plain `dx serve --desktop` does everything. Only
release builds are signed, by `build/macos/release.sh` with
`build/macos/sign.sh` (see [the Mac release](#the-mac-release)): the
Developer ID certificate, the Developer ID profile (which grants the app
id in `build/macos/sandhouse.entitlements`), the hardened runtime, and
the microphone entitlement, without which the hardened runtime gives
voice silence.

`sign.sh` also still signs a debug build with an Apple Development
certificate and `build/macos/dev.provisionprofile` (gitignored), to try
the microphone under a signed build:

```sh
dx build --desktop --fullstack=false
build/macos/sign.sh target/dx/sandhouse/debug/macos/Sandhouse.app
open target/dx/sandhouse/debug/macos/Sandhouse.app
```

Re-signing changes the app's signature, so macOS asks once to let it read
its Keychain session again.

The iOS app's sheet needs the entitlement in its own profile; for the App
Store, `build/ios/release.sh` signs with it (see
[the App Store checklist](app-store.md#uploading)). Trying it in the
simulator needs its entitlements (see
[Building and running](#building-and-running)) and an Apple Account
signed in to the simulator (its Settings app). In the simulator or on a
device, it also needs the server's **APPLE_\* variables** (see
`build/dev/env/.env.example`) in `build/dev/env/.env.local`, and the
stack restarted, or the server answers 503.

Sign in with Apple on the *website* is optional (Apple only requires it in
the app). The Mac app's browser flow is most of it; the callback would
need to sign the browser in instead of handing a code to an app. Leave it
until someone asks.

### Before any of it

Done: the Apple Developer Program membership (team `BS8KWZH3T8`), the App
ID `app.sandhouse` with Sign in with Apple, Associated Domains and Push
Notifications, the `.p8` key, and `mail.sandhouse.app` registered for
private relay email. On Google's side, the existing web client works for
the system-sheet flow.

## Not done yet

Everything App Review needs, ticked off as it lands, is in the
[App Store checklist](app-store.md). On the app's own side:

- Google and Apple sign-in in the iOS app, tried on a device or
  simulator.
- **Notifications** are built ([Notifications](notifications.md)); still
  to try: pushes on a device (with APNs set up), toasts, the task bar's
  dot and its flashing on Windows, and the icon's count in a Linux dock.
- Signing in to another app from SandHouse (the OAuth consent page)
  isn't handled yet.
- **Tabs**: built and tried only as far as compiling and the model's
  tests. On the Mac, Cmd+W is still the menu's Close Window (it hides
  the window) rather than closing the tab: that needs a menu of our own
  in place of Dioxus's. Ctrl+Tab under GTK and WebView2 to try.
- **Drag and drop on Windows**, with Dioxus's drop handler off: the
  page's own (cards, the page tree) and files dropped from Explorer on
  the chat composer. Built from the code alone; not tried on Windows yet.
