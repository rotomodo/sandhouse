// Text helpers both editors share. Text edited together crosses to and
// from the app as changes, never whole (models::text_changes): `Typing`
// gathers what's typed between sends, and `toChanges` turns the app's
// [from, to, insert] lists into CodeMirror changes. `diffChanges` turns a
// whole new text into the smallest changes, for when the app starts the
// editor over from a text, so the cursor keeps its place.

// What the user typed since it was last sent, as one set of changes to
// the text as it read then. Changes the app made (marked `external`)
// aren't typing; the app only makes them with nothing waiting to go.
export class Typing {
  constructor(external) {
    this.external = external;
    this.changes = null;
  }

  // Takes in an editor update's typing.
  note(update) {
    for (const tr of update.transactions) {
      if (!tr.docChanged || tr.annotation(this.external)) continue;
      this.changes = this.changes ? this.changes.compose(tr.changes) : tr.changes;
    }
  }

  get waiting() {
    return this.changes !== null;
  }

  // What's waiting, as [from, to, insert] each (UTF-16 units, in order,
  // each in the coordinates of the text before any of them); none left.
  take() {
    const out = [];
    if (this.changes) {
      this.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => out.push([fromA, toA, inserted.toString()]));
    }
    this.changes = null;
    return out;
  }

  drop() {
    this.changes = null;
  }
}

// The app's [from, to, insert] changes, for `view.dispatch`.
export function toChanges(list) {
  return (Array.isArray(list) ? list : []).map(([from, to, insert]) => ({ from, to, insert: String(insert ?? "") }));
}

// Splits text into lines, each keeping its "\n".
function splitLines(text) {
  const lines = text.match(/[^\n]*\n|[^\n]+$/g) || [];
  return lines;
}

// The changes turning `a` into `b`, in `a`'s coordinates: a line diff (LCS
// on the lines that differ after trimming the common head and tail), with
// each changed hunk then trimmed to its common prefix and suffix, so a
// one-word edit is a one-word change and the cursor keeps its place.
export function diffChanges(a, b) {
  if (a === b) return [];
  const la = splitLines(a);
  const lb = splitLines(b);
  let head = 0;
  while (head < la.length && head < lb.length && la[head] === lb[head]) head++;
  let tail = 0;
  while (tail < la.length - head && tail < lb.length - head && la[la.length - 1 - tail] === lb[lb.length - 1 - tail])
    tail++;
  const ma = la.slice(head, la.length - tail);
  const mb = lb.slice(head, lb.length - tail);
  let offA = 0;
  for (let i = 0; i < head; i++) offA += la[i].length;
  let offB = offA;

  // Hunks as [aFrom, aTo, bFrom, bTo] in characters.
  const hunks = [];
  const n = ma.length;
  const m = mb.length;
  if (n && m && n * m <= 4_000_000) {
    const w = m + 1;
    const dp = new Uint32Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i--)
      for (let j = m - 1; j >= 0; j--)
        dp[i * w + j] = ma[i] === mb[j] ? dp[(i + 1) * w + j + 1] + 1 : Math.max(dp[(i + 1) * w + j], dp[i * w + j + 1]);
    let i = 0;
    let j = 0;
    let pa = offA;
    let pb = offB;
    let open = null;
    const close = () => {
      if (open) hunks.push([open[0], pa, open[1], pb]);
      open = null;
    };
    while (i < n || j < m) {
      if (i < n && j < m && ma[i] === mb[j]) {
        close();
        pa += ma[i++].length;
        pb += mb[j++].length;
      } else {
        if (!open) open = [pa, pb];
        if (j < m && (i >= n || dp[i * w + j + 1] >= dp[(i + 1) * w + j])) pb += mb[j++].length;
        else pa += ma[i++].length;
      }
    }
    close();
  } else {
    hunks.push([offA, offA + ma.join("").length, offB, offB + mb.join("").length]);
  }

  const changes = [];
  for (let [af, at, bf, bt] of hunks) {
    while (af < at && bf < bt && a.charCodeAt(af) === b.charCodeAt(bf)) af++, bf++;
    while (at > af && bt > bf && a.charCodeAt(at - 1) === b.charCodeAt(bt - 1)) at--, bt--;
    // Don't split a surrogate pair.
    while (af > 0 && bf > 0 && isLowSurrogate(a.charCodeAt(af))) af--, bf--;
    while (at < a.length && bt < b.length && isLowSurrogate(a.charCodeAt(at))) at++, bt++;
    if (af !== at || bf !== bt) changes.push({ from: af, to: at, insert: b.slice(bf, bt) });
  }
  return changes;
}

function isLowSurrogate(c) {
  return c >= 0xdc00 && c <= 0xdfff;
}

// CodeMirror keeps \n only.
export function normalizeNewlines(text) {
  return text.replace(/\r\n?/g, "\n");
}
