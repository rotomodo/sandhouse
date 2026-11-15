// The browser's half of a voice call, built on LiveKit's client: the
// microphone, the connection to the media server (one, however many are
// in the call), everyone's audio, screens, and who's speaking. Rust drives
// it (crates/ui/src/voice.rs): `handle` takes what it says, and `listen`
// passes on what happens. A module, so there's one of it per page, which
// outlasts the page you joined from.
import {
  ConnectionState,
  DisconnectReason,
  Room,
  RoomEvent,
  ScreenSharePresets,
  Track,
  createLocalAudioTrack,
} from "livekit-client";

let mic = null;
let room = null;
let listener = null;
let muted = false;
let deafened = false;
// Everyone's audio (microphones and shared screens' sound), by track sid.
const players = new Map();
// Set once a snapshot is on its way, so a burst of changes sends one.
let queued = false;

const emit = (msg) => {
  if (listener) listener(msg);
};

function micError(err) {
  if (!navigator.mediaDevices) return "Voice needs a secure (https) connection to use your microphone.";
  switch (err && err.name) {
    case "NotAllowedError":
    case "SecurityError":
      return "Your browser didn't let SandHouse use your microphone. Allow it, then try again.";
    case "NotFoundError":
    case "OverconstrainedError":
      return "No microphone found. Plug one in, then try again.";
    case "NotReadableError":
      return "Your microphone is in use by another app, or couldn't be opened.";
    default:
      return "Couldn't open your microphone" + (err && err.message ? ": " + err.message : ".");
  }
}

// What to call this browser to the others: "Chrome on Mac".
export function deviceLabel() {
  const ua = navigator.userAgent || "";
  const browser = /Edg\//.test(ua)
    ? "Edge"
    : /OPR\//.test(ua)
      ? "Opera"
      : /Firefox\//.test(ua)
        ? "Firefox"
        : /Chrome\//.test(ua)
          ? "Chrome"
          : /Safari\//.test(ua)
            ? "Safari"
            : "A browser";
  const os = /iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)
    ? "iPad"
    : /iPhone/.test(ua)
      ? "iPhone"
      : /Android/.test(ua)
        ? "Android"
        : /Mac OS X|Macintosh/.test(ua)
          ? "Mac"
          : /Windows/.test(ua)
            ? "Windows"
            : /CrOS/.test(ua)
              ? "ChromeOS"
              : /Linux/.test(ua)
                ? "Linux"
                : "";
  return os ? `${browser} on ${os}` : browser;
}

export function canShare() {
  return !!(navigator.mediaDevices && navigator.mediaDevices.getDisplayMedia);
}

// Opens the microphone, if it isn't already: before joining, so saying no
// to it doesn't put you in. {} or { error }.
export async function start() {
  if (mic) return {};
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return { error: micError(null) };
  try {
    mic = await createLocalAudioTrack({ echoCancellation: true, noiseSuppression: true, autoGainControl: true });
  } catch (err) {
    return { error: micError(err) };
  }
  return {};
}

export function listen(fn) {
  listener = fn;
}

// What Rust says (`ToEngine`).
export async function handle(msg) {
  switch (msg.t) {
    case "connect":
      await connect(msg.url, msg.token);
      break;
    case "mute":
      muted = !!msg.on;
      if (mic) await (muted ? mic.mute() : mic.unmute()).catch(() => {});
      changed();
      break;
    case "deafen":
      deafened = !!msg.on;
      for (const el of players.values()) el.muted = deafened;
      break;
    case "stop_share":
      if (room) await room.localParticipant.setScreenShareEnabled(false).catch(() => {});
      changed();
      break;
    case "start_audio":
      if (room) await room.startAudio().catch(() => {});
      emit({ t: "audio_blocked", on: !!room && !room.canPlaybackAudio });
      break;
    case "hang_up":
      await hangUp();
      break;
    case "stop":
      await hangUp();
      if (mic) {
        mic.stop();
        mic = null;
      }
      muted = deafened = false;
      break;
  }
}

async function connect(url, token) {
  await hangUp();
  const next = new Room({
    // Videos come at the size they're shown, and paused while hidden.
    adaptiveStream: true,
    dynacast: true,
    disconnectOnPageLeave: true,
    publishDefaults: {
      dtx: true,
      red: true,
      screenShareEncoding: ScreenSharePresets.h1080fps15.encoding,
    },
  });
  room = next;
  // Only this room's events: a late one from the last mustn't count.
  const mine = (fn) => (...args) => {
    if (room === next) fn(...args);
  };
  next
    .on(RoomEvent.ConnectionStateChanged, mine((state) => emit({ t: "state", state: stateName(state) })))
    .on(RoomEvent.ParticipantConnected, mine(changed))
    .on(RoomEvent.ParticipantDisconnected, mine(changed))
    .on(RoomEvent.TrackPublished, mine(changed))
    .on(RoomEvent.TrackUnpublished, mine(changed))
    .on(RoomEvent.TrackMuted, mine(changed))
    .on(RoomEvent.TrackUnmuted, mine(changed))
    .on(RoomEvent.ActiveSpeakersChanged, mine(changed))
    .on(RoomEvent.ConnectionQualityChanged, mine(changed))
    .on(RoomEvent.TrackSubscribed, mine(subscribed))
    .on(RoomEvent.TrackUnsubscribed, mine(unsubscribed))
    .on(RoomEvent.LocalTrackUnpublished, mine((publication) => {
      // Stopped from the browser's own "Stop sharing".
      if (publication.source === Track.Source.ScreenShare) emit({ t: "share_ended" });
      changed();
    }))
    .on(RoomEvent.AudioPlaybackStatusChanged, mine(() => emit({ t: "audio_blocked", on: !next.canPlaybackAudio })))
    .on(RoomEvent.Disconnected, mine((reason) => {
      room = null;
      dropPlayers();
      emit({ t: "ended", reason: endReason(reason) });
    }));
  emit({ t: "state", state: "connecting" });
  try {
    await next.connect(url, token);
  } catch (err) {
    if (room === next) {
      room = null;
      emit({ t: "ended", reason: "lost" });
    }
    return;
  }
  if (room !== next) return;
  if (mic) {
    if (muted) await mic.mute().catch(() => {});
    await next.localParticipant.publishTrack(mic, { source: Track.Source.Microphone }).catch(() => {});
  }
  emit({ t: "audio_blocked", on: !next.canPlaybackAudio });
  changed();
}

async function hangUp() {
  const was = room;
  room = null;
  dropPlayers();
  if (was) {
    if (mic) await was.localParticipant.unpublishTrack(mic, false).catch(() => {});
    await was.disconnect().catch(() => {});
  }
}

function stateName(state) {
  switch (state) {
    case ConnectionState.Connected:
      return "connected";
    case ConnectionState.Reconnecting:
    case ConnectionState.SignalReconnecting:
      return "reconnecting";
    case ConnectionState.Disconnected:
      return "disconnected";
    default:
      return "connecting";
  }
}

function endReason(reason) {
  switch (reason) {
    // You joined this channel as yourself from somewhere else.
    case DisconnectReason.DUPLICATE_IDENTITY:
      return "replaced";
    case DisconnectReason.PARTICIPANT_REMOVED:
    case DisconnectReason.ROOM_DELETED:
      return "removed";
    case DisconnectReason.CLIENT_INITIATED:
      return "left";
    default:
      return "lost";
  }
}

function subscribed(track, publication, participant) {
  if (track.kind === Track.Kind.Audio) {
    const el = track.attach();
    el.muted = deafened;
    el.style.display = "none";
    document.body.appendChild(el);
    players.set(publication.trackSid, el);
  } else if (publication.source === Track.Source.ScreenShare) {
    // Its <video> may already be on the page, waiting.
    attach(participant.identity);
  }
  changed();
}

function unsubscribed(track, publication) {
  track.detach();
  const el = players.get(publication.trackSid);
  if (el) {
    el.remove();
    players.delete(publication.trackSid);
  }
  changed();
}

function dropPlayers() {
  for (const el of players.values()) el.remove();
  players.clear();
}

// Tells Rust who's in the call and how they are, once per burst of
// changes.
function changed() {
  if (queued) return;
  queued = true;
  setTimeout(() => {
    queued = false;
    if (!room) return;
    const peers = [];
    for (const p of room.remoteParticipants.values()) {
      const micPub = p.getTrackPublication(Track.Source.Microphone);
      peers.push({
        id: p.identity,
        muted: micPub ? micPub.isMuted : false,
        sharing: !!p.getTrackPublication(Track.Source.ScreenShare),
        speaking: p.isSpeaking,
        weak: p.connectionQuality === "poor" || p.connectionQuality === "lost",
      });
    }
    const me = room.localParticipant;
    emit({
      t: "peers",
      you: me.identity,
      speaking: me.isSpeaking && !muted,
      sharing: !!me.getTrackPublication(Track.Source.ScreenShare),
      peers,
    });
  }, 0);
}

// Shows your screen to the call. { ok }, false when the picker was closed;
// or { error }.
export async function share() {
  if (!room) return { error: "Wait for the call to connect, then try again." };
  try {
    const publication = await room.localParticipant.setScreenShareEnabled(
      true,
      {
        audio: true,
        systemAudio: "include",
        selfBrowserSurface: "exclude",
        surfaceSwitching: "include",
        contentHint: "detail",
        resolution: ScreenSharePresets.h1080fps30.resolution,
      },
      { screenShareEncoding: ScreenSharePresets.h1080fps15.encoding },
    );
    changed();
    return { ok: !!publication };
  } catch (err) {
    if (err && (err.name === "NotAllowedError" || err.name === "AbortError")) return { ok: false };
    return { error: "Couldn't share your screen" + (err && err.message ? ": " + err.message : ".") };
  }
}

// Puts the screen `id` (a user id: yours, or someone else's) is sharing
// into its <video id="vc-screen-<id>">, if both are there yet.
export function attach(id) {
  const el = document.getElementById("vc-screen-" + id);
  if (!el || !room) return;
  const who = room.localParticipant.identity === id ? room.localParticipant : room.remoteParticipants.get(id);
  const track = who && who.getTrackPublication(Track.Source.ScreenShare)?.track;
  if (track && !track.attachedElements.includes(el)) track.attach(el);
}
