# Voice channels

How a voice call works, end to end, and how to try one locally. Read this
before changing anything about voice.

## How a call works

Audio and screens go **browser to browser** (WebRTC, peer to peer). The
server never sees them; it only introduces the browsers to each other.
Everyone in a channel connects to everyone else, which is why a channel
holds at most `MAX_IN_CALL` (8) people.

Two separate things make up being in a call:

| | What | Where |
|---|---|---|
| **Being in the channel** | What the board sees: the side panel's list, the tiles. Joined with `join_voice`, kept with `voice_heartbeat` every 10s, gone after `VOICE_TIMEOUT_SECS` without one | `voice_presence` table, `db::channels` |
| **The call** | A websocket per browser (`api::channels::voice_call`) that passes WebRTC setup (offers, answers, ICE candidates) between the browsers, and who's muted or sharing | `backend::voice::VoiceHub`, in memory |

The websocket only lets you in if you're in the channel (`db::channels::
in_voice`), and checks again every time the browser pings (every
`PING_SECS`), so nobody can listen in without showing up on the board.
Leaving, being taken off the board, or the channel being deleted hangs up.

In the browser:

- `ui/voice.rs` is held by the shell, so you stay in a call as you move
  around. A coroutine (`run_calls`) owns the websocket and passes messages
  between it and the engine. If the websocket drops, it reconnects a few
  times, then gives up and says so.
- `ui/voice.js` is the engine, on `window.shVoice`: the microphone, a
  `RTCPeerConnection` per person, their `<audio>`, screen sharing and the
  speaking meters. Rust talks to it through `document::eval`
  (`ToEngine` in, `FromEngine` out). Each pair negotiates with the
  [perfect negotiation](https://developer.mozilla.org/en-US/docs/Web/API/WebRTC_API/Perfect_negotiation)
  pattern, so either side can (re)offer, for a screen being added, say.
- The channel's page (`pages/board/voice.rs`) draws tiles from the board's
  list, then overlays what the call knows sooner: speaking, muted,
  connecting. Shared screens get a `<video id="vc-screen-<user>">`, which
  the engine fills (`attach`).

The microphone is asked for before joining, so saying no doesn't put you
in the channel.

## Getting through networks

Browsers find their public address through a STUN server (Google's by
default). That's enough for most home networks. Some office, school and
mobile networks block direct connections; those calls need a TURN relay
(coturn, say), set with `VOICE_TURN_URLS`, `VOICE_TURN_USERNAME` and
`VOICE_TURN_PASSWORD` (see `build/dev/env/.env.example`). Without one, the
tile says "Can't connect" for that person.

A relay sees the (encrypted) audio pass through it, so if you add one,
update the privacy policy's "Who we share it with".

## Trying it locally

- Microphones only work on a secure page: `http://localhost:8035` counts,
  but the stack's address from another machine on your network doesn't,
  so try calls between two windows on one machine, or put https in front.
- You need two accounts: sign one in in a private window. Use headphones,
  or one of them muted, to avoid feedback.
- `voice.js` can be tried on its own with Playwright and Chromium's fake
  devices (`--use-fake-device-for-media-stream
  --use-fake-ui-for-media-stream`), with a script passing each page's
  `signal` messages to the other's `handle` as the server would.

## Limits

- **One server per call.** Calls in progress live in the process's
  memory, so with more than one copy of the app the proxy sends every
  call's requests to the same one (see
  [CI and deploying](ci-and-deploy.md#more-than-one-copy)). Sharing them
  would need the hub's messages to go through something shared (offers are
  too big for Postgres `NOTIFY`'s 8000 bytes). A restart drops every call's
  websocket, and browsers reconnect.
- **Peer to peer**, so people in a call can see each other's IP addresses
  (the page and the privacy policy say so), and bigger calls would need a
  media server (an SFU such as LiveKit) instead.
- **No camera, no recording.** Screens are video only, without their sound.
