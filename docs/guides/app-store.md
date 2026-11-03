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
  try in the iOS app, and the release build needs the entitlement in its
  distribution profile.
- [ ] **Google sign-in in the app**, through the system's sign-in sheet
  (Google blocks embedded web views). Same plan. The desktop apps have it
  already, through the system's browser.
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

- [x] A way to report content: the Report button.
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
- [ ] Contact info in the app: the Contact page covers it; check it's
  reachable from the app.

## Minimum functionality and design (4.2, 4.0, 2.4)

- [x] **Offline and error states.** Reviewers test in Airplane Mode.
  With no server at launch the app says "Can't reach SandHouse", with a
  retry (`ui::native::gate`).
  - [ ] Losing the connection while the app is open: each page shows
    its own load error; check that reads well on the phone.
- [ ] **Feels native, not a website in a frame.** Push notifications for
  messages and replies, the share sheet for "Copy link", haptics on key
  actions. Without some of these, 4.2 rejections are likely.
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
- [ ] **Voice calls in the background.** If a call should keep going
  with the app in the background, add the `audio` background mode, and
  test the mic permission prompt.
- [ ] App icon (1024×1024 plus the asset catalog sizes) and a branded
  launch screen. Neither exists yet.

## Privacy (5.1)

- [x] Privacy policy, in the app (`/privacy`). Also needs its URL in App
  Store Connect.
- [ ] **App Privacy answers** in App Store Connect (the "nutrition
  label"): email, name, photos, user content, identifiers; none used for
  tracking.
- [ ] **Privacy manifest** (`PrivacyInfo.xcprivacy`) in the bundle,
  declaring any "required reason" APIs the binary uses (file timestamps,
  disk space, system boot time, user defaults). Rust's standard library
  and our crates may touch some; Xcode's privacy report on an archive
  lists them.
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
- [ ] Release signing (distribution certificate and provisioning
  profile), and uploading the build (Xcode Organizer or Transporter).
- [ ] Version and build numbers, bumped on every upload.
- [ ] **TestFlight** beta before the first review.

### App Store Connect listing

- [ ] Name, subtitle, description, keywords, category (Social Networking
  or Productivity), copyright.
- [ ] Support URL and privacy policy URL.
- [ ] Screenshots: 6.9" iPhone, and 13" iPad if we ship for iPad.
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

- [ ] **Outside the store (the `.dmg`):** a Developer ID certificate,
  hardened runtime, and notarization (`xcrun notarytool`), or macOS
  blocks it on first open.
- [ ] **The `.dmg` updating itself** (`ui::native::update`): a Mac job
  in the release workflow that uploads a `.app.tar.gz` and adds it to
  `latest.json` (see `native-apps.md`, "Updating itself").
- [ ] **Mac App Store:** built without `SANDHOUSE_UPDATE_KEY`, so it
  never updates itself (Apple's rule); the store does that.
- [ ] **Mac App Store:** the app sandbox with entitlements for network
  (`network.client`), the microphone (`device.audio-input`) and files the
  user picks (`files.user-selected.read-only`, for avatars), plus its own
  screenshots and listing.
