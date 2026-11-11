// Has KaTeX set the equations (`span.md-math`) under `root` that it hasn't
// yet: on pages being read (reader.js) and in the editor's previews
// (editor.js). KaTeX (math.js) is only fetched once there's an equation.
// `done` runs once they're set, if any were. Each span is marked
// `data-md-math` when it's taken, and `data-md-math="set"` once KaTeX has
// had its go (`TYPESETTING` finds those still waiting).

const NEW = ".md-math:not([data-md-math])";
export const TYPESETTING = '.md-math[data-md-math=""]';

let math = null;
const loadMath = () => (math ||= import("./math.js"));

export function typesetWithin(root, done) {
  const spans = [...root.querySelectorAll(NEW)];
  if (!spans.length) return;
  // Marked now, so whichever of the reader and the editor sees one first
  // has it.
  for (const span of spans) span.setAttribute("data-md-math", "");
  loadMath()
    .then((mod) => mod.typeset(spans))
    .then(() => done?.())
    .catch(() => {})
    .finally(() => {
      for (const span of spans) span.setAttribute("data-md-math", "set");
    });
}
