# Notifications outside the app

What the apps tell people who aren't looking: new direct messages, inbox
notices (someone joined, asked to join or invited you; a new work item; a
meeting scheduled or about to start), friend requests, and messages in
boards' text channels and chats. iOS gets them as pushes, the desktop apps
as system notifications. The website doesn't. Inbox notices left unopened
for a day are also emailed ([Email](#email-unopened-notices)).

## How much of a board's chat

Each person picks how much of a board's chat reaches them
(`models::notify::NotifyLevel`): **All messages** (the default), **Only
@mentions**, or **Nothing**. They set it for the board (the bell beside
its name in the side panel) and can set any text channel or chat apart
from it (its ⋯ menu); `ui::pages::board::notify_menu` draws both. The
levels are rows in `board_notify_levels` and `channel_notify_levels`;
no row is the default. SQL reads someone's level for a channel with
`chat_notify_level(person, channel)` (the channel's, else the board's,
else 'all'), and the board's side panel brings your own
(`BoardNav::notify`).

The level decides both places a channel shows up:

- **The inbox**: a channel with messages you haven't read, at All
  (`db::inbox::busy_channels`), until you open it.
- **Pushes**: one per message, to everyone who sees the channel at All
  (the `push_channel_message` trigger).

**@mentions** (`@username`, `models::channel::mentions_in`) are noted as
the message is sent (`channel_mentions`): members of the board who see
the channel, not its author. They show in the inbox for 14 days, read
once the channel's read past them, for anyone above Nothing; and are
pushed to those at Only @mentions (the `push_channel_mention` trigger;
those at All were pushed the message already). Editing a message adds
none.

**Threads** (replies under a message, `channel_messages.thread_id`) don't
make the channel unread or push to those at All. Instead, everyone in the
thread (who started it, replied, or was @mentioned in it) gets a
`channel_mentions` row of kind 'reply' for each reply but their own
(`db::channels::follow`). Those show in the inbox until the thread is
opened (`thread_reads`; replying opens it too) and are pushed to anyone
above Nothing, at Only @mentions as well as All. A mention inside a
thread works the same way.

## What gets told

Triggers fill `push_notices`, one row per person to tell, as messages,
notices and friend requests are written (`migrations/*_push.sql`), so no
code path that makes one can forget:

- A channel message: every member of the board who sees the channel, but
  its author, whose level there is All. A direct message is a message in a
  direct chat (a channel on no board, `db::direct`): the other person,
  unless they declined it as a request or muted the chat.
- A channel @mention: whoever's mentioned, if their level there is Only
  @mentions (in a thread, if it's above Nothing).
- A reply in a thread: everyone in the thread but its author, if their
  level there is above Nothing.
- A notice: whoever it's for.
- A friend request: the person asked.

`backend::push::render` says each one the same way everywhere: a title
(the sender, "Message request from …", the board's name, "Friend
request"), a one-line body (the message, cut at 180 characters, "sent a
file", or what happened), the page it's about (`/messages/<id>` for a
direct chat, a reply in one included, `/boards/<id>/items/<n>`, `/boards/<id>/c/<channel>`,
`/boards/<id>/c/<channel>/t/<thread>` for a reply…)
and what to group it under. A row read before it's sent (the conversation
or channel opened, the inbox opened, the friend request answered) isn't
sent (for a reply, the thread opened). Rows go after three days.

Adding a kind of notice to the inbox: give it a line in `render`'s match,
and a test there.

## iOS: pushes through APNs

1. The app asks permission (alerts, badges, sounds) once signed in, and
   registers for pushes (`ui::native::notify::apple`). UIKit hands the
   device token to the app delegate, which is tao's, so the app adds the
   two token methods to tao's `AppDelegate` class at runtime and sets the
   delegate again so UIKit sees them.
2. The app posts the token to `/api/push/devices`
   (`api::push::register_device`). It's kept with the session
   (`push_devices.session_hash`), so signing out or the session running out
   stops the pushes; another account signing in on the phone takes the
   device over. Turned off in Settings → Notifications, the app takes it
   back (`forget_device`) on its next launch.
3. The push job (`backend::push::run`, one of the
   [background jobs](background-jobs.md)) wakes on the triggers' `NOTIFY`
   (and every 30 s anyway), sends each row to the person's devices, sets
   the badge to everything waiting (as the top bar's dots count it,
   `db::inbox::counts`), and forgets tokens APNs says are gone.
4. Tapping one opens the app on its page (`path` in the payload). While
   the app's in front, iOS shows it as a banner unless it's about the page
   on screen.

Development builds (`dx serve`, debug) register with APNs' sandbox; the
App Store and TestFlight builds with production. The token says which, so
`push_devices.sandbox` picks the host.

### Setting up APNs, once

1. In the developer portal, **Keys → +**: one key for the team's Apple
   services, with **Apple Push Notifications service (APNs)**, **Sign in
   with Apple** (primary App ID `app.sandhouse`) and **DeviceCheck**
   ticked. Download the `.p8` (Apple offers it once) and note its key id.
2. On the server, and the worker (prod runs the jobs there):
   `APPLE_KEY_ID`, and `APPLE_PRIVATE_KEY` (the `.p8`, on one line with
   `\n` for its line breaks, or just the base64 between its BEGIN and END
   lines), with `APPLE_TEAM_ID`. Sign in with Apple reads the same three.
   Without them the job still runs and marks rows done; nothing goes to
   phones.
3. The App ID `app.sandhouse` has Push Notifications ticked, and the App
   Store profile grants `aps-environment`, which `build/ios/release.sh`
   signs with.

Pushes can't be tried in the simulator against APNs; use a device.

## The desktop apps: system notifications

The desktop apps show them themselves while running
(`ui::native::notify`):

1. Signed in, the app asks the server where the newest row is
   (`api::push::recent` with no cursor), so nothing from before it opened
   shows.
2. Whenever the gateway says the badge counts changed (`Topic::Inbox`), it
   asks for the rows after that, from the last ten minutes, unread.
3. It shows each, unless the window's in front and on that page already.
   More than three at once shows the first two and one counting the rest
   ("4 more", opening Messages or the inbox), not a stack. Clicking one
   brings the window up on its page.
4. With the window in the background, the Mac's dock icon bounces once
   and the Windows task bar's button flashes until it's in front. Not on
   Linux, where GNOME would answer with a "SandHouse is ready" notice of
   its own.

Per platform:

- **macOS**: UserNotifications, as on iOS (the same delegate). Asks
  permission the first time; needs the app bundle (a bare binary skips
  them). The dock icon's badge counts what's waiting.
- **Windows**: WinRT toasts (`tauri-winrt-notification`), under the app id
  `app.sandhouse`, which the app registers for the user
  (`HKCU\Software\Classes\AppUserModelId\app.sandhouse`) before the
  first. Not yet tried on a real Windows machine: if toasts don't show,
  the installer's Start menu shortcut may need that app id too. What's
  waiting is a red dot on the task bar's button (its overlay icon), as
  an unpackaged app gets no number.
- **Linux**: the desktop's notification service over D-Bus
  (`notify-rust`, on zbus like the keyring). A click on one goes to its
  page where the service sends "default" (GNOME, KDE, mako and dunst do).
  Each waits on a thread for that click, at most eight at once; past
  that they show without one, and a click opens the app from its desktop
  entry instead, which brings the open window forward. What's waiting is
  a count on the icon through Unity's launcher entry signal
  (`application://sandhouse.desktop`), which KDE, Ubuntu's dock and
  Dash to Dock show; plain GNOME shows nothing.

Closed, the desktop apps hear nothing; the Mac could get APNs pushes too
(its Developer ID profile grants `aps-environment`), but doesn't yet.

## The inbox's dot

Opening the inbox marks its notices read and notes when
(`inbox_reads`, `db::inbox::mark_read`). The dot (and the app icon's
badge) counts unread notices, and busy channels and unread mentions only
with something newer than that, so it goes when the inbox opens and comes
back with the next message. The rows themselves stay highlighted until
the channel or thread is opened.

## Email: unopened notices

`backend::inbox_emails`, one of the [background jobs](background-jobs.md),
every 10 minutes: anyone with an inbox notice (`notifications`, not
channel messages or mentions) unread for a day and not emailed about yet
(`emailed_at`) gets one email listing them all, linked to their pages.

- At most one a day each; nothing about notices over a week old; only
  accounts with a confirmed email (`db::inbox_emails::due`).
- Claiming marks the notices and the send in one transaction, so a job
  handover can't send twice; one that fails to send isn't retried.
- **Unsubscribing**: the email links to `/unsubscribe?token=…`
  (`ui::pages::unsubscribe`), a page with a button (mail scanners open
  links, so opening it does nothing), which posts to
  `/api/email/unsubscribe` (`backend::routes::email`). The email's
  `List-Unsubscribe` and `List-Unsubscribe-Post` headers point mail apps'
  own button at the same address (RFC 8058, one click). The token is the
  person's `inbox_emails.token`; no sign-in needed. Preferences → Email
  turns them off and on again.
- Needs `SMTP_*` and `PUBLIC_URL` wherever the jobs run (prod: the
  worker); without email set up the job doesn't start.
