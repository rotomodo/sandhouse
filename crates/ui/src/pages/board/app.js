// The page's half of an app space's `sandhouse` bridge (see app.rs and
// models::app::BRIDGE). Passes the frame's requests to Rust and Rust's
// answers back, and nothing else: messages from anything but the frame are
// ignored, and answers go only to it. The frame has an opaque origin, so
// they're posted to "*"; there's no origin to name.
//
// app.rs sends the frame's id first. A newer copy of this script (the space
// opened again) takes over, and this one stops listening.
const FRAME = await dioxus.recv();
const TAG = "__sandhouse";
const token = {};
window.__shApp = token;
const frame = () => document.getElementById(FRAME);
const ready = () => frame()?.contentWindow?.postMessage({ [TAG]: 1, event: "ready" }, "*");
const text = (value) => (typeof value === "string" ? value : null);
const onMessage = (event) => {
  if (window.__shApp !== token) {
    window.removeEventListener("message", onMessage);
    return;
  }
  const shown = frame();
  if (!shown || event.source !== shown.contentWindow) return;
  const msg = event.data;
  if (!msg || typeof msg !== "object" || msg[TAG] !== 1) return;
  if (msg.event === "hello") {
    ready();
    return;
  }
  if (typeof msg.id !== "number" || typeof msg.op !== "string") return;
  dioxus.send({ id: msg.id, op: msg.op, key: text(msg.key), value: text(msg.value), prefix: text(msg.prefix) });
};
window.addEventListener("message", onMessage);
ready();
while (window.__shApp === token) {
  const out = await dioxus.recv();
  if (window.__shApp !== token) break;
  frame()?.contentWindow?.postMessage(out, "*");
}
