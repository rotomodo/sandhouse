//! App spaces: a small web app a board writes itself, as one HTML file.
//!
//! It runs in a sandboxed frame (`ui::pages::board::app`) with an opaque
//! origin: no cookies, no way into the rest of the page or the site's API.
//! All it can reach of SandHouse is the `sandhouse` object the frame is
//! given, which passes messages to the page around it: who's looking, the
//! board's name, and a store of JSON values by key that everyone on the
//! board shares (`space_app_data`). Members read it; writing needs
//! `Permission::Edit`, and changing the app itself `Permission::Spaces`.
//!
//! Values cross the wire as JSON text, since `serde_json` is only in the
//! server build; the server checks it parses.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;
use crate::text::Invalid;

/// The most an app's HTML can be, in bytes (as the table's `CHECK`).
pub const MAX_SOURCE: usize = 512 * 1024;
/// The longest key, in characters (as the table's `CHECK`).
pub const MAX_KEY: usize = 200;
/// The most one value can be, as JSON text, in bytes (as the table's
/// `CHECK`).
pub const MAX_VALUE: usize = 64 * 1024;
/// How many keys one app can keep.
pub const MAX_KEYS: i64 = 2000;
/// How much all of an app's values can come to, in bytes of JSON text.
pub const MAX_TOTAL: i64 = 4 * 1024 * 1024;

/// An app space's app, once someone has written it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub space_id: Uuid,
    /// The HTML file, as written.
    pub source: String,
    /// Goes up by one with every save.
    pub version: i32,
    pub updated_at: DateTime<Utc>,
    /// `None` if they've since deleted their account.
    pub updated_by: Option<PublicUser>,
}

/// One value an app keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppEntry {
    pub key: String,
    /// JSON text.
    pub value: String,
    pub updated_at: DateTime<Utc>,
    /// `None` if they've since deleted their account.
    pub updated_by: Option<PublicUser>,
}

/// How much an app keeps and when it last changed: what the page around
/// the frame checks every few seconds to tell whether to fetch it all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDataStamp {
    pub keys: i64,
    pub changed_at: Option<DateTime<Utc>>,
}

/// What came of setting a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetOutcome {
    Saved,
    /// There's no such app space, or it's in the trash.
    NoSpace,
    /// It would take the app past `MAX_KEYS` or `MAX_TOTAL`.
    Full,
}

/// Checks the source fits. The browser and the server both run it.
pub fn validate_source(source: &str) -> Result<(), Invalid> {
    if source.len() > MAX_SOURCE {
        return Err(Invalid(format!("an app can be at most {} KB of HTML", MAX_SOURCE / 1024)));
    }
    Ok(())
}

/// Checks a key: something, not too long, and no control characters.
pub fn validate_key(key: &str) -> Result<(), Invalid> {
    if key.is_empty() {
        return Err("keys can't be empty".into());
    }
    if key.chars().count() > MAX_KEY {
        return Err(Invalid(format!("keys are at most {MAX_KEY} characters")));
    }
    if key.chars().any(char::is_control) {
        return Err("keys can't have control characters in them".into());
    }
    Ok(())
}

/// Checks a value's size; whether it's JSON is the server's to check.
pub fn validate_value(value: &str) -> Result<(), Invalid> {
    if value.is_empty() {
        return Err("a value has to be JSON".into());
    }
    if value.len() > MAX_VALUE {
        return Err(Invalid(format!("values are at most {} KB as JSON", MAX_VALUE / 1024)));
    }
    Ok(())
}

/// The `sandhouse` object, put at the top of every app's HTML. Calls queue
/// until the page around the frame says it's listening (`ready`), since
/// the frame can start before it.
pub const BRIDGE: &str = r#"<script>
(() => {
  const TAG = "__sandhouse";
  let next = 1, ready = false;
  const waiting = new Map(), queued = [], listeners = [];
  const post = (msg) => parent.postMessage(Object.assign({ [TAG]: 1 }, msg), "*");
  const entry = (e) => {
    let value = null;
    try { value = JSON.parse(e.value); } catch (_) {}
    return { key: e.key, value, updatedAt: e.updatedAt, updatedBy: e.updatedBy };
  };
  window.addEventListener("message", (event) => {
    if (event.source !== window.parent) return;
    const msg = event.data;
    if (!msg || msg[TAG] !== 1) return;
    if (msg.event === "ready") {
      if (!ready) { ready = true; queued.splice(0).forEach(post); }
      return;
    }
    if (msg.event === "change") {
      const entries = (msg.entries || []).map(entry);
      for (const listener of listeners.slice()) {
        try { listener(entries); } catch (err) { console.error(err); }
      }
      return;
    }
    const call = waiting.get(msg.id);
    if (!call) return;
    waiting.delete(msg.id);
    if (msg.ok) call.resolve(msg.result); else call.reject(new Error(msg.error || "that didn't work"));
  });
  const call = (op, args) => new Promise((resolve, reject) => {
    const msg = Object.assign({ id: next++, op }, args);
    waiting.set(msg.id, { resolve, reject });
    if (ready) post(msg); else queued.push(msg);
  });
  window.sandhouse = Object.freeze({
    async get(key) {
      const found = await call("get", { key: String(key) });
      return found == null ? null : entry(found).value;
    },
    async set(key, value) {
      const text = JSON.stringify(value);
      if (text === undefined) throw new Error("values have to be something JSON can hold");
      await call("set", { key: String(key), value: text });
    },
    async delete(key) { await call("delete", { key: String(key) }); },
    async list(prefix) {
      return (await call("list", { prefix: prefix == null ? "" : String(prefix) })).map(entry);
    },
    me() { return call("me", {}); },
    board() { return call("board", {}); },
    onChange(listener) {
      listeners.push(listener);
      return () => { const at = listeners.indexOf(listener); if (at >= 0) listeners.splice(at, 1); };
    },
  });
  post({ event: "hello" });
})();
</script>
"#;

/// The app's HTML with `BRIDGE` put in first: after a leading doctype, so
/// the page doesn't fall into quirks mode.
pub fn with_bridge(source: &str) -> String {
    let start = source.len() - source.trim_start().len();
    let rest = &source[start..];
    let doctype = rest.get(..9).is_some_and(|head| head.eq_ignore_ascii_case("<!doctype"));
    match doctype.then(|| rest.find('>')).flatten() {
        Some(end) => {
            let split = start + end + 1;
            format!("{}\n{BRIDGE}{}", &source[..split], &source[split..])
        }
        None => format!("{BRIDGE}{source}"),
    }
}

/// What the editor starts from: a shared scoreboard, using most of what
/// `sandhouse` offers.
pub const STARTER: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Scoreboard</title>
<style>
  :root { --bg: #fbfaf7; --card: #ffffff; --text: #1f1d1a; --muted: #6f6a62; --line: #e7e3dc; --accent: #2f6fdb; }
  @media (prefers-color-scheme: dark) {
    :root { --bg: #17181b; --card: #212226; --text: #ecebe8; --muted: #9a978f; --line: #303136; --accent: #6c9cf0; }
  }
  * { box-sizing: border-box; }
  body { margin: 0; padding: 24px 16px; background: var(--bg); color: var(--text);
         font: 15px/1.5 system-ui, -apple-system, "Segoe UI", sans-serif; }
  main { max-width: 520px; margin: 0 auto; }
  h1 { font-size: 22px; margin: 0 0 4px; }
  p.hint { color: var(--muted); margin: 0 0 20px; }
  ol { list-style: none; padding: 0; margin: 0 0 16px; display: grid; gap: 8px; }
  li { display: flex; align-items: center; gap: 10px; padding: 10px 12px; background: var(--card);
       border: 1px solid var(--line); border-radius: 10px; }
  li .rank { width: 22px; color: var(--muted); font-variant-numeric: tabular-nums; }
  li .name { flex: 1; font-weight: 600; overflow: hidden; text-overflow: ellipsis; }
  li .score { min-width: 36px; text-align: right; font-size: 18px; font-weight: 700; font-variant-numeric: tabular-nums; }
  button { font: inherit; border: 1px solid var(--line); background: var(--card); color: var(--text);
           border-radius: 8px; padding: 4px 10px; cursor: pointer; }
  button:hover { border-color: var(--accent); }
  button.remove { border: none; color: var(--muted); padding: 4px 6px; }
  form { display: flex; gap: 8px; }
  input { flex: 1; font: inherit; padding: 8px 10px; border-radius: 8px; border: 1px solid var(--line);
          background: var(--card); color: var(--text); }
  button.primary { background: var(--accent); border-color: var(--accent); color: #fff; padding: 8px 14px; }
  .empty { color: var(--muted); padding: 12px 0; }
  .note { color: var(--muted); font-size: 13px; margin-top: 12px; }
</style>
</head>
<body>
<main>
  <h1>Scoreboard</h1>
  <p class="hint">Everyone on the board sees the same scores, and changes show up for all.</p>
  <ol id="players"></ol>
  <form id="add">
    <input id="name" placeholder="Add a player or team" maxlength="40" autocomplete="off">
    <button class="primary" type="submit">Add</button>
  </form>
  <p class="note" id="note"></p>
</main>
<script>
  // Each player is one value, kept under "player:<id>":
  //   { name: "Ada", score: 3 }
  const list = document.getElementById("players");
  const note = document.getElementById("note");

  function show(entries) {
    const players = entries.filter((e) => e.key.startsWith("player:") && e.value)
      .sort((a, b) => b.value.score - a.value.score || a.value.name.localeCompare(b.value.name));
    list.replaceChildren();
    if (players.length === 0) {
      list.innerHTML = '<li class="empty">No one yet. Add someone below.</li>';
      return;
    }
    players.forEach((entry, i) => {
      const li = document.createElement("li");
      li.innerHTML = '<span class="rank"></span><span class="name"></span>' +
        '<button title="One less">−</button><span class="score"></span><button title="One more">+</button>' +
        '<button class="remove" title="Remove">✕</button>';
      li.querySelector(".rank").textContent = i + 1;
      li.querySelector(".name").textContent = entry.value.name;
      li.querySelector(".score").textContent = entry.value.score;
      const [less, more, remove] = li.querySelectorAll("button");
      less.onclick = () => bump(entry, -1);
      more.onclick = () => bump(entry, 1);
      remove.onclick = () => run(sandhouse.delete(entry.key));
      list.append(li);
    });
  }

  async function refresh() {
    show(await sandhouse.list("player:"));
  }

  // Writes need the board's edit permission; say so if they're refused.
  async function run(promise) {
    try { await promise; await refresh(); note.textContent = ""; }
    catch (err) { note.textContent = err.message; }
  }

  function bump(entry, by) {
    run(sandhouse.set(entry.key, { ...entry.value, score: entry.value.score + by }));
  }

  document.getElementById("add").onsubmit = (event) => {
    event.preventDefault();
    const input = document.getElementById("name");
    const name = input.value.trim();
    if (!name) return;
    input.value = "";
    run(sandhouse.set("player:" + Date.now().toString(36), { name, score: 0 }));
  };

  // Others' changes arrive every few seconds.
  sandhouse.onChange(show);

  sandhouse.me().then((me) => {
    if (!me.canEdit) note.textContent = "You can look, but your role here can't change the scores.";
  });
  refresh();
</script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_need_something_short_and_printable() {
        assert!(validate_key("player:ada").is_ok());
        assert!(validate_key("").is_err());
        assert!(validate_key(&"k".repeat(MAX_KEY)).is_ok());
        assert!(validate_key(&"k".repeat(MAX_KEY + 1)).is_err());
        assert!(validate_key("a\nb").is_err());
    }

    #[test]
    fn values_and_sources_must_fit() {
        assert!(validate_value("1").is_ok());
        assert!(validate_value("").is_err());
        assert!(validate_value(&"1".repeat(MAX_VALUE + 1)).is_err());
        assert!(validate_source(STARTER).is_ok());
        assert!(validate_source(&"x".repeat(MAX_SOURCE + 1)).is_err());
    }

    #[test]
    fn the_bridge_goes_after_a_doctype() {
        let page = with_bridge("  <!DOCTYPE html>\n<p>hi</p>");
        assert!(page.starts_with("  <!DOCTYPE html>\n<script>"));
        assert!(page.ends_with("<p>hi</p>"));
        let bare = with_bridge("<p>hi</p>");
        assert!(bare.starts_with("<script>") && bare.ends_with("<p>hi</p>"));
        assert!(with_bridge("").starts_with("<script>"));
    }
}
