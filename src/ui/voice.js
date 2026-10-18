// The browser's half of a voice call: the microphone, a WebRTC connection
// to each other person in the channel, their audio, screens, and who's
// speaking. Rust drives it (src/ui/voice.rs) and passes its WebRTC setup to
// and from the server; it lives on `window.shVoice` so it outlasts the page
// you joined from.
//
// Each pair of browsers negotiates with the "perfect negotiation" pattern
// (https://developer.mozilla.org/en-US/docs/Web/API/WebRTC_API/Perfect_negotiation):
// either side may send an offer, and when both do at once the polite one
// (the larger id) gives way. That also covers a screen being added or
// taken away mid-call.
if (!window.shVoice) window.shVoice = (() => {
  // Louder than this (RMS, 0 to 1) is speaking; it stays on for HOLD_MS
  // after, so the ring doesn't flicker between words.
  const THRESHOLD = 0.03;
  const HOLD_MS = 350;
  // Each look takes in the last ~43ms (WINDOW samples at 48kHz). Not a
  // round number of milliseconds apart, so a regular sound can't keep
  // falling between looks.
  const WINDOW = 2048;
  const TICK_MS = 70;

  const peers = new Map();
  let me = null;
  let ice = [];
  let mic = null;
  let screen = null;
  let muted = false;
  let deafened = false;
  let audio = null;
  let timer = null;
  let listener = null;
  // Who's speaking: key ("me" or a peer's id) -> { analyser, buffer, on, last }.
  const meters = new Map();

  const emit = (msg) => { if (listener) listener(msg); };

  function micError(err) {
    if (!navigator.mediaDevices) return "Voice needs a secure (https) connection to use your microphone.";
    switch (err && err.name) {
      case "NotAllowedError":
      case "SecurityError":
        return "Your browser didn't let SandHouse use your microphone. Allow it in the address bar, then try again.";
      case "NotFoundError":
      case "OverconstrainedError":
        return "No microphone found. Plug one in, then try again.";
      case "NotReadableError":
        return "Your microphone is in use by another app, or couldn't be opened.";
      default:
        return "Couldn't open your microphone" + (err && err.message ? ": " + err.message : ".");
    }
  }

  // Opens the microphone, if it isn't already. { ok } or { error }.
  async function start(startMuted) {
    muted = !!startMuted;
    if (!mic) {
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return { error: micError(null) };
      try {
        mic = await navigator.mediaDevices.getUserMedia({
          audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
          video: false,
        });
      } catch (err) {
        return { error: micError(err) };
      }
    }
    for (const track of mic.getAudioTracks()) track.enabled = !muted;
    try {
      audio = audio || new AudioContext();
      if (audio.state === "suspended") await audio.resume();
    } catch (_) {
      // No speaking rings, but the call still works.
    }
    meter("me", mic);
    if (!timer) timer = setInterval(tick, TICK_MS);
    return { ok: true };
  }

  function meter(key, stream) {
    unmeter(key);
    if (!audio || !stream.getAudioTracks().length) return;
    try {
      const source = audio.createMediaStreamSource(stream);
      const analyser = audio.createAnalyser();
      analyser.fftSize = WINDOW;
      source.connect(analyser);
      meters.set(key, { source, analyser, buffer: new Uint8Array(analyser.fftSize), on: false, last: 0 });
    } catch (_) {}
  }

  function unmeter(key) {
    const m = meters.get(key);
    if (!m) return;
    try { m.source.disconnect(); } catch (_) {}
    meters.delete(key);
    if (m.on) emit({ t: "speaking", peer: key === "me" ? null : key, on: false });
  }

  function tick() {
    const now = performance.now();
    for (const [key, m] of meters) {
      m.analyser.getByteTimeDomainData(m.buffer);
      let sum = 0;
      for (const v of m.buffer) sum += ((v - 128) / 128) ** 2;
      const loud = Math.sqrt(sum / m.buffer.length) > THRESHOLD && !(key === "me" && muted);
      if (loud) m.last = now;
      const on = loud || (m.on && now - m.last < HOLD_MS);
      if (on !== m.on) {
        m.on = on;
        emit({ t: "speaking", peer: key === "me" ? null : key, on });
      }
    }
  }

  function connect(id) {
    if (peers.has(id)) return peers.get(id);
    const pc = new RTCPeerConnection({ iceServers: ice });
    const sound = document.createElement("audio");
    sound.autoplay = true;
    sound.muted = deafened;
    sound.dataset.voicePeer = id;
    sound.style.display = "none";
    document.body.appendChild(sound);
    const peer = {
      pc, sound, polite: me > id, makingOffer: false, ignoreOffer: false,
      chain: Promise.resolve(), screen: null, screenSender: null,
    };
    peers.set(id, peer);

    if (mic) for (const track of mic.getAudioTracks()) pc.addTrack(track, mic);
    if (screen) peer.screenSender = pc.addTrack(screen.getVideoTracks()[0], screen);

    pc.onnegotiationneeded = async () => {
      try {
        peer.makingOffer = true;
        await pc.setLocalDescription();
        emit({ t: "signal", to: id, data: JSON.stringify({ description: pc.localDescription }) });
      } catch (err) {
        console.warn("voice: offer", err);
      } finally {
        peer.makingOffer = false;
      }
    };
    pc.onicecandidate = ({ candidate }) => {
      if (candidate) emit({ t: "signal", to: id, data: JSON.stringify({ candidate }) });
    };
    pc.ontrack = ({ track, streams }) => {
      const stream = streams[0] || new MediaStream([track]);
      if (track.kind === "audio") {
        sound.srcObject = stream;
        sound.play().catch(() => {});
        meter(id, stream);
      } else if (track.kind === "video") {
        peer.screen = new MediaStream([track]);
        const clear = () => {
          if (peer.screen && peer.screen.getVideoTracks()[0] === track) {
            peer.screen = null;
            attach(id);
          }
        };
        track.addEventListener("ended", clear);
        stream.addEventListener("removetrack", clear);
        attach(id);
      }
    };
    pc.onconnectionstatechange = () => {
      emit({ t: "link", peer: id, state: pc.connectionState });
      if (pc.connectionState === "failed") pc.restartIce();
    };
    emit({ t: "link", peer: id, state: "new" });
    return peer;
  }

  function disconnect(id) {
    const peer = peers.get(id);
    if (!peer) return;
    peers.delete(id);
    unmeter(id);
    peer.pc.close();
    peer.sound.srcObject = null;
    peer.sound.remove();
    peer.screen = null;
    attach(id);
  }

  function signal(from, data) {
    const peer = connect(from);
    // One at a time per peer, in the order they came.
    peer.chain = peer.chain.then(async () => {
      const { description, candidate } = JSON.parse(data);
      const pc = peer.pc;
      if (description) {
        const collision = description.type === "offer" && (peer.makingOffer || pc.signalingState !== "stable");
        peer.ignoreOffer = !peer.polite && collision;
        if (peer.ignoreOffer) return;
        await pc.setRemoteDescription(description);
        if (description.type === "offer") {
          await pc.setLocalDescription();
          emit({ t: "signal", to: from, data: JSON.stringify({ description: pc.localDescription }) });
        }
      } else if (candidate) {
        try {
          await pc.addIceCandidate(candidate);
        } catch (err) {
          if (!peer.ignoreOffer) throw err;
        }
      }
    }).catch((err) => console.warn("voice: signal", err));
  }

  function hangUp() {
    for (const id of [...peers.keys()]) disconnect(id);
  }

  function stopShare() {
    if (!screen) return;
    for (const peer of peers.values()) {
      if (peer.screenSender) {
        try { peer.pc.removeTrack(peer.screenSender); } catch (_) {}
        peer.screenSender = null;
      }
    }
    for (const track of screen.getTracks()) track.stop();
    screen = null;
    attach(me);
  }

  // Shows your screen to everyone in the call. { ok }, { cancelled } (the
  // picker was closed) or { error }.
  async function share() {
    if (screen) return { ok: true };
    if (!navigator.mediaDevices || !navigator.mediaDevices.getDisplayMedia) {
      return { error: "This browser can't share its screen." };
    }
    try {
      screen = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: 15, max: 30 } }, audio: false });
    } catch (err) {
      if (err && err.name === "NotAllowedError") return { cancelled: true };
      return { error: "Couldn't share your screen" + (err && err.message ? ": " + err.message : ".") };
    }
    const track = screen.getVideoTracks()[0];
    if (!track) {
      stopShare();
      return { error: "Couldn't share your screen." };
    }
    track.contentHint = "detail";
    // Stopped from the browser's own "Stop sharing" bar.
    track.addEventListener("ended", () => {
      if (screen && screen.getVideoTracks()[0] === track) {
        stopShare();
        emit({ t: "share_ended" });
      }
    });
    for (const peer of peers.values()) peer.screenSender = peer.pc.addTrack(track, screen);
    attach(me);
    return { ok: true };
  }

  // Puts the screen `id` is sharing (yours too) in its <video>, if the
  // voice channel's page is showing one for them.
  function attach(id) {
    if (!id) return;
    const el = document.getElementById("vc-screen-" + id);
    if (!el) return;
    const stream = id === me ? screen : (peers.get(id) || {}).screen || null;
    if (el.srcObject !== stream) el.srcObject = stream;
    if (stream) el.play().catch(() => {});
  }

  function stop() {
    hangUp();
    stopShare();
    for (const key of [...meters.keys()]) unmeter(key);
    if (mic) for (const track of mic.getTracks()) track.stop();
    mic = null;
    if (timer) clearInterval(timer);
    timer = null;
    me = null;
    listener = null;
  }

  // What Rust sends (`ToEngine`).
  function handle(msg) {
    switch (msg.t) {
      case "welcome":
        hangUp();
        me = msg.me;
        ice = msg.ice;
        for (const id of msg.peers) connect(id);
        break;
      case "joined": connect(msg.peer); break;
      case "left": disconnect(msg.peer); break;
      case "signal": signal(msg.from, msg.data); break;
      case "mute":
        muted = msg.on;
        if (mic) for (const track of mic.getAudioTracks()) track.enabled = !muted;
        break;
      case "deafen":
        deafened = msg.on;
        for (const peer of peers.values()) peer.sound.muted = deafened;
        break;
      case "stop_share": stopShare(); break;
      case "hang_up": hangUp(); break;
      case "stop": stop(); break;
    }
  }

  return {
    start, share, attach, handle,
    listen(f) { listener = f; },
    canShare: () => !!(navigator.mediaDevices && navigator.mediaDevices.getDisplayMedia),
  };
})();
