# Voice channels

How a voice call works, end to end, how one person's devices share it, and
how to try one locally. Read this before changing anything about voice.

## How a call works

Audio and screens go through **LiveKit**, an open source media server (an
SFU) in its own container (`livekit/livekit-server`). Each browser sends
its microphone, and its screen if it shares one, to LiveKit once, and
LiveKit passes them on to everyone else in the channel. Nobody's IP
address reaches the others, a call costs each person one upload however
many are in it, and LiveKit's TCP port gets calls through networks that
block UDP.

The app holds no call state. Each voice channel is a LiveKit **room** named
by the channel's id, and each person is in it as their **user id**. The
app decides who gets in, and takes people out:

| | What | Where |
|---|---|---|
| **Being in the channel** | What the board sees: the side panel's list, the tiles, and which of your devices you're in from. Joined with `join_voice`, kept with `voice_heartbeat` every 10s, gone after `VOICE_TIMEOUT_SECS` without one | `voice_presence` table, `db::channels` |
| **Getting into the call** | `join_voice` hands back a `VoiceTicket`: LiveKit's address and a token (a JWT signed with the API key) that lets that user into that channel's room for a few minutes, to talk, listen and share a screen | `backend::voice::Livekit::ticket` |
| **The call** | LiveKit's own websocket and WebRTC connection, from LiveKit's client (`livekit-client`) in the browser. Mute, speaking, screens and connection quality come from it | `js/src/voice/engine.js` |
| **Being taken out** | Leaving, moving to another channel, being taken off the board or the channel being deleted call LiveKit's API (`RemoveParticipant`, `DeleteRoom`). The jobs sweep every room every 10s besides, and take out anyone not in the channel as the board sees it (`jobs::voice_rooms`) | `backend::voice`, `backend::jobs` |

So nobody listens in without showing up on the board for longer than the
sweep and `VOICE_TIMEOUT_SECS`: LiveKit renews a token itself once you're
in, so the token's expiry alone wouldn't stop someone.

In the browser:

- `ui/voice.rs` is held by the shell, so you stay in a call as you move
  around. A coroutine (`run_calls`) drives the engine through one
  `document::eval` (`ToEngine` in, `FromEngine` out) and keeps
  `VoiceState::call` up to date. If the connection drops for good (LiveKit
  retries on its own first), it fetches a new ticket and connects again a
  few times, then gives up and says so.
- `js/src/voice/engine.js` is the engine, bundled with LiveKit's client
  into `assets/voice/engine.js` by `crates/ui/js` (`npm ci && npm run
  build`; commit the output). It's a module, imported the first time you
  join, so there's one per page. It opens the microphone (before joining,
  so saying no to it doesn't put you in), plays everyone's audio, shares
  your screen (with its sound, where the browser offers it), and sends
  Rust a snapshot of who's muted, speaking, sharing and on a weak
  connection whenever any of it changes.
- The channel's page (`pages/board/voice.rs`) draws tiles from the board's
  list, then overlays what the call knows sooner. Once someone shares a
  screen it becomes a spotlight: the screen big, everyone (and any other
  screens) in a strip under it, full screen from its button or a
  double-click. Shared screens get a `<video id="vc-screen-<user>">`, which
  the engine fills (`attach`); LiveKit's adaptive stream sends each at the
  size it's shown.

## One device at a time

You're in voice from one app or tab at a time. Each app or tab makes a
`session` id when it starts, and joins with it and a label ("Mac app",
"Chrome on Windows"; `VoiceDevice`). Only that session checks in or leaves,
so:

- **Opening the app elsewhere changes nothing.** The other device sees
  you're in from the first (`BoardNav::voice` gives your own row's
  `session`; `on_other_device` compares it with its own) and shows "On Mac
  app · Connect from this device" under the channel, and "Connect from
  this device" on its page.
- **Connecting from the second device moves you.** `join_voice` with the
  new session takes over the row, keeping your place if it's the same
  channel. LiveKit drops the first device's connection as its identity is
  taken (`DUPLICATE_IDENTITY`), and it says "You're connected on another
  device now"; its next heartbeat comes back false too. Joining another
  channel from the second device hangs the first up through the API.
- A late leave or heartbeat from the first device does nothing, as its
  session no longer matches.

Reloading the page is a new session: until the old one times out, the
reloaded page offers to connect from this device, which picks the call up
again.

## Setting it up

The app and the worker need:

| Variable | What |
|---|---|
| `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET` | The key LiveKit was started with (`LIVEKIT_KEYS="key: secret"` on its side). Without them nobody can join a voice channel, and `/isalive` says so |
| `LIVEKIT_URL` | Where the app calls LiveKit's API, on the private network. Default `http://livekit:7880` |
| `LIVEKIT_PUBLIC_URL` | Where browsers reach LiveKit's websocket. Default `PUBLIC_URL`'s `/livekit`, as `wss://` (the proxy passes it on) |

The proxy passes `/livekit/` to LiveKit's port 7880, stripping the prefix,
with websocket upgrades and a long read timeout (see
`build/dev/nginx/conf.d/ant.conf`). The audio and screens don't go through
it: LiveKit takes them on **7882/udp** and **7881/tcp**, which must be open
on the host and reachable from the internet. LiveKit has to tell browsers
the address to send them to: `--node-ip` in dev, `rtc.use_external_ip: true`
(it asks a STUN server) or `--node-ip <public IP>` in prod.

For prod (the `containers` repo): a `livekit` service from the same image,
its keys as a secret, the two ports open in the firewall, nginx's
`/livekit/` location, and the three variables on the apps and the worker.
Networks that block even outgoing TCP to 7881 need LiveKit's built-in TURN
on 443 (`turn:` in its config, with a TLS certificate); not set up yet.

One LiveKit node holds every call; more need its Redis (`redis:` in its
config). The apps keep nothing about calls, so any copy serves any voice
request.

## Trying it locally

- `./start.sh` brings up the `livekit` container with the rest
  (`build/dev/livekit.yaml`, dev key in `docker-compose.yml`). It tells
  browsers to send audio to `127.0.0.1`, so calls work from this machine;
  for another on the network, set `LIVEKIT_NODE_IP` to this one's LAN
  address.
- Microphones only work on a secure page: `http://localhost:8035` counts,
  but the stack's address from another machine on your network doesn't,
  so try calls between two windows on one machine, or put https in front.
- You need two accounts: sign one in in a private window. Use headphones,
  or one of them muted, to avoid feedback. Two windows on the same account
  try the one-device-at-a-time handover instead.
- Chromium's fake devices (`--use-fake-device-for-media-stream
  --use-fake-ui-for-media-stream`) give Playwright a microphone; screen
  sharing needs `--auto-select-desktop-capture-source=<window title>`.

## Limits

- **25 people** a channel (`MAX_IN_CALL`), checked when joining, under an
  advisory lock so two can't take the last place.
- **No camera, no recording.**
- The privacy policy says calls pass through our media server and aren't
  stored; keep it true (a recording feature, say, would need it changed).
