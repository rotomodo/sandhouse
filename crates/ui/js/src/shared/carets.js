// Others' carets in a text being edited together (the app's
// `shared_text::SharedText`): each a bar in their color with a flag atop
// it, which hovered shows who they are (their avatar and username: the
// app's `PresenceCard` markup, presence.css), and what they've selected
// tinted. The app sends them all at once,
// placed in the text as it reads at the editor's rev (`showCarets`);
// between, they move along with the editor's own typing.

import { StateEffect, StateField } from "@codemirror/state";
import { Decoration, EditorView, WidgetType } from "@codemirror/view";

const setCarets = StateEffect.define();

class CaretWidget extends WidgetType {
  // `photo` may be null; `insect` is shown without one, or if it fails.
  constructor(name, color, photo, insect) {
    super();
    this.name = name;
    this.color = color;
    this.photo = photo;
    this.insect = insect;
  }
  eq(other) {
    return (
      other.name === this.name &&
      other.color === this.color &&
      other.photo === this.photo &&
      other.insect === this.insect
    );
  }
  toDOM() {
    const caret = document.createElement("span");
    caret.className = "cm-other-caret";
    caret.style.setProperty("--who", this.color);
    caret.setAttribute("aria-hidden", "true");
    const flag = document.createElement("span");
    flag.className = "cm-other-flag";
    caret.append(flag, this.card());
    return caret;
  }
  card() {
    const card = document.createElement("span");
    card.className = "presence-card";
    const avatar = document.createElement("img");
    avatar.className = "avatar-img";
    avatar.alt = "";
    avatar.width = 20;
    avatar.height = 20;
    // Google refuses some photo requests that carry a referrer.
    avatar.referrerPolicy = "no-referrer";
    const insect = this.insect;
    avatar.onerror = () => {
      avatar.onerror = null;
      avatar.src = insect;
    };
    avatar.src = this.photo || insect;
    const name = document.createElement("span");
    name.className = "presence-name";
    name.textContent = this.name;
    card.append(avatar, name);
    return card;
  }
  ignoreEvent() {
    return true;
  }
}

// `list`: { anchor, head, name, color, photo, insect } each, anchor and
// head in UTF-16 units.
function decorate(list, length) {
  const ranges = [];
  for (const { anchor, head, name, color, photo, insect } of list) {
    if (!(anchor >= 0 && head >= 0 && anchor <= length && head <= length)) continue;
    const from = Math.min(anchor, head);
    const to = Math.max(anchor, head);
    if (from < to) {
      const style = `--who: ${color}`;
      ranges.push(Decoration.mark({ class: "cm-other-selection", attributes: { style } }).range(from, to));
    }
    ranges.push(Decoration.widget({ widget: new CaretWidget(String(name), String(color), photo ? String(photo) : null, String(insect)), side: 1 }).range(head));
  }
  return Decoration.set(ranges, true);
}

const carets = StateField.define({
  create: () => Decoration.none,
  update(shown, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setCarets)) return decorate(effect.value, tr.state.doc.length);
    }
    return tr.docChanged ? shown.map(tr.changes) : shown;
  },
  provide: (field) => EditorView.decorations.from(field),
});

// The extension, for an editor's list.
export const othersCarets = carets;

// Shows `list` in place of the carets there were.
export function showCarets(view, list) {
  view.dispatch({ effects: setCarets.of(Array.isArray(list) ? list : []) });
}

// The editor's own selection, for the app to pass on to the others:
// `onMoved` runs (at most every 100 ms) once it moves, or focus comes or
// goes, and `selectionOf` says where it is. `stop` once the editor goes.
export function watchSelection(onMoved) {
  let timer = null;
  let stopped = false;
  const extension = EditorView.updateListener.of((update) => {
    if (stopped || timer || !(update.selectionSet || update.docChanged || update.focusChanged)) return;
    timer = setTimeout(() => {
      timer = null;
      if (!stopped) onMoved();
    }, 100);
  });
  return {
    extension,
    stop() {
      stopped = true;
      clearTimeout(timer);
    },
  };
}

// [anchor, head] of the main selection, in UTF-16 units; null when the
// editor doesn't have focus.
export function selectionOf(view) {
  if (!view.hasFocus) return null;
  const { anchor, head } = view.state.selection.main;
  return [anchor, head];
}
