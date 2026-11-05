# App Store checklist

What Apple requires before the iOS app (and the Mac app) can ship, and
where SandHouse stands on each. Building and running the apps is in
[iOS and macOS apps](native-apps.md); this is what review and App Store
Connect will check. Tick items off here as they land.

Rule numbers are from Apple's [App Review Guidelines]; re-read the ones
that apply before each submission, since Apple revises them a few times a
year. Last checked November 2026.

[App Review Guidelines]: https://developer.apple.com/app-store/review/guidelines/

## Accounts and sign-in

- [ ] **Sign in with Apple (4.8).** Required because we offer Google: any
  app with a third-party login must also offer one that limits data to
  name and email, lets people hide their email, and doesn't track. Sign
  in with Apple is the one Apple accepts. Built, app and server
  ([native-apps.md](native-apps.md#google-and-apple-sign-in)); still to
  try in the iOS app. The App Store profile grants the entitlement. The
  Mac app signs in with Apple through the browser (Developer ID apps
  can't have the entitlement), which needs the Services ID set up and
  APPLE_SERVICES_ID on the server.
- [x] **Google sign-in in the app**, through the system's sign-in sheet
  (Google blocks embedded web views; `native::web_auth`). Still to try
  on a device.
- [x] **Delete your account from inside the app (5.1.1(v)).** Settings →
  Account → Delete account (`api::account::delete_account`).
  - [ ] Check it works in the app for accounts with no password (Google,
    Apple only). They need a sign-in in the last 10 minutes instead; the
    page no longer sends Apple-only accounts to Google for it, and says
    how they sign in (`AccountDetails::apple_linked`).
  - [x] Revoke the user's Apple tokens when an Apple-linked account is
    deleted (Sign in with Apple REST API, `/auth/revoke`). Apple requires
    this. `api::account::delete_account` does, in the background.
- [x] **Apple's private relay email.** People who hide their email get a
  `@privaterelay.appleid.com` address. `mail.sandhouse.app` is registered
  under Sign in with Apple → Email Communication, with an SPF record on
  `mail` itself (Resend's is on `send.mail`, which Apple doesn't check).
- [x] **No sign-in wall (5.1.1(v)).** Browsing works signed out.
- [x] **Wrong-password message** names Google or Apple, not Google only
  (the iOS app hides Google until its sign-in lands).

## User-generated content (1.2)

Posts, comments, messages and boards are user content, so review checks
for all four of these:

- [x] A way to report content: the Report button, on a post's page (not
  on feed cards), profiles and messages.
- [x] A way to block abusive users: the Block button.
- [x] Acting on reports: the admin queue ([admin.md](admin.md)).
- [x] Terms that say there's no tolerance for objectionable content or
  abusive users ("Community rules"), agreed to at sign-up: "By
  continuing, you agree to the Terms" is on both `/signin` and
  `/signup`, since Apple and Google make accounts from either.
- [x] A filter for objectionable material: `models::safety::check_text`
  turns away slurs, sexual content and "kill yourself" in posts,
  comments, responses, messages, channel names, board names and
  descriptions, usernames, bios and match cards (see
  [admin.md](admin.md#the-content-filter)). Not in pages, wikis, slides
  and other board documents yet.
- [x] A stated response time on reports: the Terms promise review within
  24 hours. That's a promise to keep: someone has to watch `/admin`.
- [x] Contact info in the app: `/support` (Help in the avatar menu, and
  the footer's only link on phones), with the contact form (sent as the
  signed-in account) and links to Terms and Privacy; wider screens' footers
  also have **Contact**.

## Minimum functionality and design (4.2, 4.0, 2.4)

- [x] **Offline and error states.** Reviewers test in Airplane Mode.
  With no server at launch the app says "Can't reach SandHouse", with a
  retry (`ui::native::gate`).
  - [ ] Losing the connection while the app is open: each page shows
    its own load error; check that reads well on the phone.
- [ ] **Feels native, not a website in a frame.** Push notifications for
  messages and replies, the share sheet for "Copy link", haptics on key
  actions. Without some of these, 4.2 rejections are likely.
  - [x] Push notifications: messages, inbox notices and friend requests,
    with the icon's badge ([notifications.md](notifications.md)). Needs
    an APNs key on the server, and trying on a device.
  - [x] The share sheet: **Share** on a board's overview, and **Share
    public link** for a public space (`components::share`).
  - [x] Haptics (`ui::haptics`): a light tap when a message sends, an
    item moves or you mute; medium on joining a call; success on a work
    item done; error when something you did fails; a tick on swiping
    between screens.
- [ ] **External links** open in Safari (or an in-app Safari sheet), not
  in place of the app. Dioxus hands `http(s)` and `mailto:` links to the
  system's browser on every platform; check it does on iOS.
- [x] **iPad.** iPhone-only for now (`UIDeviceFamily = [1]` under
  `[ios.plist]` in `Dioxus.toml`), so iPads run it as an iPhone app.
  Allowing iPad later means testing the wide layout, and 13" screenshots.
- [x] **Landscape.** Locked to portrait on iPhone, same place. Allowing
  it means handling `safe-area-inset-left/right` (the notch at the side).
  Check both on the first device build: dx 0.7's plist template
  hard-codes iPad and landscape, and ours override it by coming last
  (`plutil -p …/Info.plist` on the built app shows what won).
- [x] Status bar and home indicator strips (safe areas, top and bottom).
- [x] **Voice calls in the background**: the `audio` background mode
  (`UIBackgroundModes` in `Dioxus.toml`). Still to test on a device:
  locking the screen mid-call should keep both directions going, and
  the mic permission prompt should show on first join. If WebKit stops
  the microphone in the background anyway, keeping it would need the
  call's audio to go through the app itself (CallKit), a bigger change.
- [x] **App icon**: `build/ios/Assets.xcassets`, rendered from the brand
  logos (`brand/logo-*.svg`) by `build/ios/icon.sh` and compiled by
  `build/ios/release.sh` with actool (which makes the smaller sizes). The
  default is white on black, with dark and tinted versions; the other
  brand colors are alternates people pick in Preferences → App icon
  (`ui::native::app_icon`, whose list has to match `icon.sh`'s).
  Full-bleed squares (iOS rounds the corners), with no alpha channel,
  which App Store Connect turns down. The desktop apps' icon
  (`build/icons/`) is the same white on black.
- [x] A launch screen: plain, in the system background color
  (`UILaunchScreen`, set by `build/ios/release.sh`, since dx names a
  storyboard it never makes and that shows black). A branded one (the
  logo on the app's color) needs an image in the icon's asset catalog.

## Privacy (5.1)

- [x] Privacy policy, in the app (`/privacy`, from the footer and
  sign-up). Also needs its URL in App Store Connect.
- [ ] **App Privacy answers** in App Store Connect (the "nutrition
  label"): email, name, photos, user content, identifiers; none used for
  tracking.
- [x] **Privacy manifest**: `build/ios/PrivacyInfo.xcprivacy`, put in
  the app by `build/ios/release.sh`. It declares file timestamps (Rust's
  `std::fs` links `stat`, `fstat` and `lstat`) and nothing else, from
  `nm -u` on the release binary; check again after adding dependencies:

  ```sh
  nm -u target/aarch64-apple-ios/release/sandhouse | grep -E '_(f?stat|lstat|getattrlist|statv?fs|mach_absolute_time)'
  strings target/aarch64-apple-ios/release/sandhouse | grep -E '^(NSUserDefaults|systemUptime|NSFileSystemFreeSize)$'
  ```

  Its collected data (email, name, user id, photos, messages, other user
  content; linked, not tracking) has to match the App Privacy answers.
- [x] Microphone usage string (`Dioxus.toml`, `[permissions]`).
- [x] **Camera usage string** (`[permissions]` in `Dioxus.toml`). iOS's
  photo picker offers "Take Photo" on every file input, which crashes
  the app without `NSCameraUsageDescription`.
- [x] No tracking, so no App Tracking Transparency prompt.

## Payments (3.1)

- [x] Nothing for sale. If anything digital is ever sold in the app
  (premium boards, say), it has to go through In-App Purchase.

## Building, signing and submitting

- [x] **Apple Developer Program** membership (team `BS8KWZH3T8`), and the
  App ID `app.sandhouse` with its capabilities: Sign in with Apple, Push
  Notifications, Associated Domains.
- [x] **Built with Xcode 26 and the iOS 26 SDK.** Required for uploads
  since April 28, 2026. We're on Xcode 26.6. Expect the iOS 27 SDK to be
  required in spring 2027.
- [x] Deployment target iOS 17 (Apple's minimum is lower).
- [x] Export compliance: `ITSAppUsesNonExemptEncryption = false`, as we
  only use standard HTTPS.
- [x] Release signing: an **Apple Distribution** certificate in the
  login keychain and an **App Store** provisioning profile for
  `app.sandhouse` (with Sign in with Apple). Then
  [Uploading](#uploading).
- [x] Version and build numbers: the version is the workspace's;
  `build/ios/release.sh` gives each build its own number (the time).
- [ ] **TestFlight** beta before the first review.

### Uploading

`build/ios/release.sh` builds `dist/SandHouse.ipa`: dx's release build
for a device, plus what dx 0.7.10 doesn't do (the privacy manifest, the
launch screen, a fresh build number, distribution signing with the
entitlements the profile grants). Its header lists the variables.

```sh
SANDHOUSE_IOS_PROFILE=path/to/SandHouse_App_Store.mobileprovision build/ios/release.sh
```

Then drag the `.ipa` into Transporter (Mac App Store), or `xcrun altool
--upload-package dist/SandHouse.ipa` with an App Store Connect API key.
App Store Connect checks it within minutes and emails about anything
wrong (a missing icon, privacy declarations); the build then shows under
TestFlight.

### App Store Connect listing

- [ ] Name, subtitle, description, keywords, category (Social Networking
  or Productivity), copyright.
- [ ] Support URL (`https://sandhouse.app/support`, the contact form) and
  privacy policy URL (`https://sandhouse.app/privacy`).
- [ ] **Screenshots**, PNG or JPEG with no alpha, up to 10: 1320×2868
  (6.9", the iPhone 17 Pro Max simulator) and 1206×2622 (6.3", iPhone 17
  Pro). Apple names the 6.3" set as the required one and scales the
  6.9" set down, so both is safest. 13" iPad too if we ship for iPad.
  Apple's rules: the app in use, strongest feature first; no prices,
  URLs, other platforms, or Apple awards; content fit for a 4+ rating
  ([asset best practices](https://developer.apple.com/app-store/asset-best-practices/)).
- [ ] **Age rating questionnaire.** Apple added new questions in 2025, and
  answers became mandatory for submissions from January 31, 2026. User
  content and messaging between users affect the rating.
- [ ] **EU Digital Services Act**: declare trader status, or the app
  can't be offered in the EU.
- [ ] **Review notes and a demo account**: a verified email, a couple of
  boards with content, and what to try (voice needs two accounts, so say
  so or give two).

## The Mac app

The `.dmg` and the Mac App Store have separate requirements:

- [x] **Outside the store (the `.dmg`):** signed with the hardened
  runtime and notarized by the release workflow (`build/macos/release.sh`,
  see [The Mac release](native-apps.md#the-mac-release)), and updating
  itself from then on.
  - [x] The Developer ID certificate, profile and notary key, as the
    workflow's secrets (listed there).
- [ ] **Mac App Store:** built without `SANDHOUSE_UPDATE_KEY`, so it
  never updates itself (Apple's rule); the store does that.
- [ ] **Mac App Store:** the app sandbox with entitlements for network
  (`network.client`), the microphone (`device.audio-input`) and files the
  user picks (`files.user-selected.read-only`, for avatars), plus its own
  screenshots and listing.
