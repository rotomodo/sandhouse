// The LaTeX space's code editor: CodeMirror 6 with the stex mode, a small
// BibTeX mode, LaTeX completions, citation hover cards and diagnostics.
// Bundled to crates/ui/assets/latex/editor.js; the Dioxus UI imports it and
// drives it through the handle `mountEditor` returns (see README.md).

import { Annotation, Compartment, EditorState, Prec, Transaction } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  hoverTooltip,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { HighlightStyle, StreamLanguage, bracketMatching, syntaxHighlighting } from "@codemirror/language";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import {
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  snippet,
  snippetCompletion,
} from "@codemirror/autocomplete";
import { lintGutter, lintKeymap, setDiagnostics } from "@codemirror/lint";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import { tags as t } from "@lezer/highlight";

// ---------------------------------------------------------------- languages

const latexLanguage = StreamLanguage.define({
  ...stex,
  languageData: {
    commentTokens: { line: "%" },
    closeBrackets: { brackets: ["(", "[", "{", "$"] },
  },
});

// BibTeX: `@type{key, field = {value} # "string", ...}`. Text outside an
// entry is a comment to BibTeX, so it's shown as one.
const bibtexLanguage = StreamLanguage.define({
  name: "bibtex",
  startState: () => ({ depth: 0, expect: null, quote: false }),
  copyState: (s) => ({ ...s }),
  token(stream, s) {
    // Inside a braced value (depth >= 2) or a quoted string.
    if (s.depth >= 2 || s.quote) {
      while (!stream.eol()) {
        const ch = stream.peek();
        if (ch === "{") {
          if (stream.pos > stream.start) return "string";
          stream.next();
          s.depth++;
          return "bracket";
        }
        if (ch === "}") {
          if (stream.pos > stream.start) return "string";
          stream.next();
          s.depth--;
          if (s.depth < 1) s.depth = 0; // unbalanced: give up on the entry
          return "bracket";
        }
        if (ch === '"' && s.quote && s.depth === 1) {
          if (stream.pos > stream.start) return "string";
          stream.next();
          s.quote = false;
          return "string";
        }
        if (ch === "\\") stream.next();
        stream.next();
      }
      return "string";
    }
    if (stream.eatSpace()) return null;
    if (s.depth === 0) {
      if (s.expect === "open") {
        if (stream.eat("{") || stream.eat("(")) {
          s.depth = 1;
          s.expect = "key";
          return "bracket";
        }
        s.expect = null;
      }
      if (stream.match(/^@[A-Za-z]+/)) {
        s.expect = "open";
        return "keyword";
      }
      stream.next();
      stream.eatWhile(/[^@]/);
      return "comment";
    }
    // depth 1: inside an entry, between fields.
    const ch = stream.peek();
    if (ch === "}" || ch === ")") {
      stream.next();
      s.depth = 0;
      s.expect = null;
      return "bracket";
    }
    if (ch === ",") {
      stream.next();
      s.expect = "field";
      return null;
    }
    if (s.expect === "key" && stream.match(/^[^,\s{}()]+/)) {
      s.expect = null;
      return "variableName.definition";
    }
    if (s.expect === "field" && stream.match(/^[A-Za-z][\w:.+-]*/)) {
      s.expect = "eq";
      return "propertyName";
    }
    if (ch === "=" || ch === "#") {
      stream.next();
      s.expect = "value";
      return "operator";
    }
    if (ch === "{") {
      stream.next();
      s.depth = 2;
      return "bracket";
    }
    if (ch === '"') {
      stream.next();
      s.quote = true;
      return "string";
    }
    if (stream.match(/^\d+/)) return "number";
    if (stream.match(/^[A-Za-z][\w:.+-]*/)) return "variableName";
    stream.next();
    return null;
  },
  languageData: {
    commentTokens: { line: "%" },
    closeBrackets: { brackets: ["(", "{", '"'] },
  },
});

function languageFor(path) {
  const ext = /\.([A-Za-z0-9]+)$/.exec(path || "")?.[1]?.toLowerCase();
  if (["tex", "sty", "cls", "ltx", "dtx"].includes(ext)) return latexLanguage;
  if (ext === "bib") return bibtexLanguage;
  return [];
}

function isLatexPath(path) {
  return languageFor(path) === latexLanguage;
}

// ------------------------------------------------------------- completions

const CITE_COMMANDS =
  "cite|citep|citet|parencite|textcite|autocite|nocite|Cite|Citep|Citet|Parencite|Textcite|Autocite|" +
  "citealp|citealt|citeauthor|citeyear|footcite|smartcite|supercite|fullcite";
const REF_COMMANDS = "ref|eqref|autoref|cref|Cref|pageref|nameref|vref|labelcref";

// `\cite[pre][post]{a, b, ke|` up to the cursor; group 1 is the arguments.
const CITE_BEFORE = new RegExp(`\\\\(?:${CITE_COMMANDS})\\*?(?:\\[[^\\]]*\\]){0,2}\\{([^{}]*)$`);
const REF_BEFORE = new RegExp(`\\\\(?:${REF_COMMANDS})\\*?\\{([^{}]*)$`);
const ENV_BEFORE = /\\(begin|end)\{([A-Za-z*]*)$/;
// Whole cite commands on a line, for the hover cards.
const CITE_WHOLE = new RegExp(`\\\\(?:${CITE_COMMANDS})\\*?(?:\\[[^\\]]*\\]){0,2}\\{([^{}]*)\\}?`, "g");

const ENVIRONMENTS = [
  "document", "abstract", "figure", "figure*", "table", "table*", "tabular", "tabularx", "center",
  "flushleft", "flushright", "minipage", "itemize", "enumerate", "description", "equation", "equation*",
  "align", "align*", "gather", "gather*", "multline", "split", "cases", "matrix", "pmatrix", "bmatrix",
  "theorem", "lemma", "proposition", "corollary", "definition", "remark", "example", "proof", "verbatim",
  "lstlisting", "quote", "quotation", "thebibliography", "appendix", "frame", "subfigure", "algorithm",
];

// [name, snippet after the backslash (fields as ${}), detail]
const COMMANDS = [
  ["documentclass", "documentclass{${}}", "preamble"],
  ["usepackage", "usepackage{${}}", "preamble"],
  ["title", "title{${}}", "preamble"],
  ["author", "author{${}}", "preamble"],
  ["date", "date{${}}", "preamble"],
  ["maketitle", "maketitle", "preamble"],
  ["tableofcontents", "tableofcontents", ""],
  ["part", "part{${}}", "sectioning"],
  ["chapter", "chapter{${}}", "sectioning"],
  ["section", "section{${}}", "sectioning"],
  ["subsection", "subsection{${}}", "sectioning"],
  ["subsubsection", "subsubsection{${}}", "sectioning"],
  ["paragraph", "paragraph{${}}", "sectioning"],
  ["begin", "begin{${}}", "environment"],
  ["end", "end{${}}", "environment"],
  ["item", "item ", "list"],
  ["textbf", "textbf{${}}", "bold"],
  ["textit", "textit{${}}", "italic"],
  ["emph", "emph{${}}", "emphasis"],
  ["texttt", "texttt{${}}", "monospace"],
  ["textsc", "textsc{${}}", "small caps"],
  ["underline", "underline{${}}", ""],
  ["url", "url{${}}", "link"],
  ["href", "href{${url}}{${text}}", "link"],
  ["footnote", "footnote{${}}", ""],
  ["label", "label{${}}", "cross-ref"],
  ["ref", "ref{${}}", "cross-ref"],
  ["eqref", "eqref{${}}", "cross-ref"],
  ["autoref", "autoref{${}}", "cross-ref"],
  ["cref", "cref{${}}", "cross-ref"],
  ["pageref", "pageref{${}}", "cross-ref"],
  ["cite", "cite{${}}", "citation"],
  ["citep", "citep{${}}", "citation"],
  ["citet", "citet{${}}", "citation"],
  ["parencite", "parencite{${}}", "citation"],
  ["textcite", "textcite{${}}", "citation"],
  ["autocite", "autocite{${}}", "citation"],
  ["nocite", "nocite{${}}", "citation"],
  ["bibliography", "bibliography{${}}", "bibliography"],
  ["bibliographystyle", "bibliographystyle{${}}", "bibliography"],
  ["addbibresource", "addbibresource{${}}", "bibliography"],
  ["printbibliography", "printbibliography", "bibliography"],
  ["includegraphics", "includegraphics[width=${\\linewidth}]{${}}", "figure"],
  ["caption", "caption{${}}", "figure"],
  ["centering", "centering", "figure"],
  ["input", "input{${}}", "file"],
  ["include", "include{${}}", "file"],
  ["newcommand", "newcommand{${}}{${}}", "definition"],
  ["renewcommand", "renewcommand{${}}{${}}", "definition"],
  ["hline", "hline", "table"],
  ["toprule", "toprule", "table"],
  ["midrule", "midrule", "table"],
  ["bottomrule", "bottomrule", "table"],
  ["multicolumn", "multicolumn{${}}{${}}{${}}", "table"],
  ["newline", "newline", ""],
  ["newpage", "newpage", ""],
  ["clearpage", "clearpage", ""],
  ["noindent", "noindent", ""],
  ["vspace", "vspace{${}}", "spacing"],
  ["hspace", "hspace{${}}", "spacing"],
  ["quad", "quad", "spacing"],
  ["qquad", "qquad", "spacing"],
  ["frac", "frac{${}}{${}}", "math"],
  ["dfrac", "dfrac{${}}{${}}", "math"],
  ["sqrt", "sqrt{${}}", "math"],
  ["sum", "sum", "math"],
  ["prod", "prod", "math"],
  ["int", "int", "math"],
  ["iint", "iint", "math"],
  ["oint", "oint", "math"],
  ["lim", "lim", "math"],
  ["infty", "infty", "math"],
  ["partial", "partial", "math"],
  ["nabla", "nabla", "math"],
  ["cdot", "cdot", "math"],
  ["cdots", "cdots", "math"],
  ["ldots", "ldots", "math"],
  ["times", "times", "math"],
  ["pm", "pm", "math"],
  ["leq", "leq", "math"],
  ["geq", "geq", "math"],
  ["neq", "neq", "math"],
  ["approx", "approx", "math"],
  ["equiv", "equiv", "math"],
  ["sim", "sim", "math"],
  ["in", "in", "math"],
  ["subset", "subset", "math"],
  ["subseteq", "subseteq", "math"],
  ["cup", "cup", "math"],
  ["cap", "cap", "math"],
  ["forall", "forall", "math"],
  ["exists", "exists", "math"],
  ["to", "to", "math"],
  ["rightarrow", "rightarrow", "math"],
  ["Rightarrow", "Rightarrow", "math"],
  ["leftrightarrow", "leftrightarrow", "math"],
  ["mapsto", "mapsto", "math"],
  ["left", "left", "math"],
  ["right", "right", "math"],
  ["mathbb", "mathbb{${}}", "math"],
  ["mathbf", "mathbf{${}}", "math"],
  ["mathrm", "mathrm{${}}", "math"],
  ["mathcal", "mathcal{${}}", "math"],
  ["boldsymbol", "boldsymbol{${}}", "math"],
  ["text", "text{${}}", "math"],
  ["hat", "hat{${}}", "math"],
  ["bar", "bar{${}}", "math"],
  ["tilde", "tilde{${}}", "math"],
  ["vec", "vec{${}}", "math"],
  ["dot", "dot{${}}", "math"],
  ["overline", "overline{${}}", "math"],
  ["log", "log", "math"],
  ["exp", "exp", "math"],
  ["sin", "sin", "math"],
  ["cos", "cos", "math"],
  ["max", "max", "math"],
  ["min", "min", "math"],
  ["arg", "arg", "math"],
];
const GREEK = [
  "alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "vartheta", "iota",
  "kappa", "lambda", "mu", "nu", "xi", "pi", "rho", "sigma", "tau", "upsilon", "phi", "varphi", "chi", "psi",
  "omega", "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
];

const commandOptions = [
  ...COMMANDS.map(([name, body, detail]) =>
    body === name
      ? { label: "\\" + name, type: "keyword", detail: detail || undefined }
      : snippetCompletion("\\" + body, { label: "\\" + name, type: "keyword", detail: detail || undefined }),
  ),
  ...GREEK.map((name) => ({ label: "\\" + name, type: "constant", detail: "greek", boost: -1 })),
];

// Extends a completion's range over a `}` that close-brackets already put
// right after the cursor, so it isn't doubled.
function overClosingBrace(state, to) {
  return state.doc.sliceString(to, to + 1) === "}" ? to + 1 : to;
}

function envOptions(kind) {
  return ENVIRONMENTS.map((name) => ({
    label: name,
    type: "type",
    apply:
      kind === "begin"
        ? (view, completion, from, to) =>
            snippet(`${name}}\n\t\${}\n\\end{${name}}`)(view, completion, from, overClosingBrace(view.state, to))
        : (view, completion, from, to) =>
            view.dispatch({
              changes: { from, to: overClosingBrace(view.state, to), insert: name + "}" },
              selection: { anchor: from + name.length + 1 },
              userEvent: "input.complete",
            }),
  }));
}

function authorsText(authors) {
  if (Array.isArray(authors)) return authors.join(", ");
  return authors ? String(authors) : "";
}

function citeInfo(cite) {
  const el = document.createElement("div");
  el.className = "cm-latex-cite";
  const title = document.createElement("div");
  title.className = "cm-latex-cite-title";
  title.textContent = cite.title || cite.key;
  el.append(title);
  const meta = [authorsText(cite.authors), cite.year].filter(Boolean).join(" · ");
  if (meta) {
    const m = document.createElement("div");
    m.className = "cm-latex-cite-meta";
    m.textContent = meta;
    el.append(m);
  }
  return el;
}

// The comma-separated key under the cursor in `args` (the text from `{` up
// to the cursor): its offset within `args`.
function lastKeyOffset(args) {
  const comma = args.lastIndexOf(",");
  let start = comma + 1;
  while (start < args.length && /\s/.test(args[start])) start++;
  return start;
}

function makeCompletionSource(store) {
  return (context) => {
    if (!isLatexPath(store.path)) return null;
    const line = context.state.doc.lineAt(context.pos);
    const before = line.text.slice(0, context.pos - line.from);

    let m = CITE_BEFORE.exec(before);
    if (m) {
      const from = context.pos - m[1].length + lastKeyOffset(m[1]);
      return {
        from,
        validFor: /^[^,\s{}]*$/,
        options: store.completions.cites.map((c) => ({
          label: c.key,
          type: "text",
          detail: [authorsText(c.authors).split(",")[0], c.year].filter(Boolean).join(" "),
          info: () => citeInfo(c),
        })),
      };
    }
    m = REF_BEFORE.exec(before);
    if (m) {
      const from = context.pos - m[1].length + lastKeyOffset(m[1]);
      return {
        from,
        validFor: /^[^,\s{}]*$/,
        options: store.completions.labels.map((label) => ({ label, type: "variable" })),
      };
    }
    m = ENV_BEFORE.exec(before);
    if (m) {
      return { from: context.pos - m[2].length, validFor: /^[A-Za-z*]*$/, options: envOptions(m[1]) };
    }
    const word = context.matchBefore(/\\[A-Za-z]*$/);
    if (word) {
      // `\\` is a line break, not the start of a command.
      if (word.from > line.from && line.text[word.from - line.from - 1] === "\\") return null;
      return { from: word.from, validFor: /^\\[A-Za-z]*$/, options: commandOptions };
    }
    return null;
  };
}

// Hover card for a citation key inside a cite command.
function makeCiteHover(store) {
  return hoverTooltip((view, pos) => {
    if (!isLatexPath(store.path)) return null;
    const line = view.state.doc.lineAt(pos);
    const offset = pos - line.from;
    CITE_WHOLE.lastIndex = 0;
    for (let m; (m = CITE_WHOLE.exec(line.text)); ) {
      const argsStart = m.index + m[0].indexOf("{", m[0].lastIndexOf("]") + 1) + 1;
      const argsEnd = argsStart + m[1].length;
      if (offset < argsStart || offset > argsEnd) continue;
      let start = argsStart;
      for (const raw of m[1].split(",")) {
        const end = start + raw.length;
        const lead = raw.length - raw.trimStart().length;
        const key = raw.trim();
        const keyFrom = start + lead;
        const keyTo = keyFrom + key.length;
        if (key && offset >= keyFrom && offset <= keyTo) {
          return {
            pos: line.from + keyFrom,
            end: line.from + keyTo,
            above: true,
            create() {
              const cite = store.completions.cites.find((c) => c.key === key);
              let dom;
              if (cite) {
                dom = citeInfo(cite);
              } else {
                dom = document.createElement("div");
                dom.className = "cm-latex-cite cm-latex-cite-missing";
                dom.textContent = "Not in the library";
              }
              return { dom };
            },
          };
        }
        start = end + 1;
      }
    }
    return null;
  });
}

// -------------------------------------------------------------------- theme

const FONT = '"IBM Plex Mono", ui-monospace, SFMono-Regular, Menlo, monospace';
const WARN = "light-dark(oklch(0.58 0.13 70), oklch(0.82 0.12 80))";
const MATH = "light-dark(oklch(0.5 0.15 310), oklch(0.78 0.11 310))";
const ENV = "light-dark(oklch(0.5 0.11 160), oklch(0.78 0.11 160))";
const STRING = "light-dark(oklch(0.5 0.11 150), oklch(0.8 0.1 150))";
const NUMBER = "light-dark(oklch(0.55 0.13 50), oklch(0.8 0.1 60))";

const theme = EditorView.theme({
  "&": {
    height: "100%",
    color: "var(--text)",
    backgroundColor: "var(--bg)",
    fontSize: "13px",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { overflow: "auto", fontFamily: FONT, lineHeight: "1.6" },
  ".cm-content": { caretColor: "var(--text)", padding: "8px 0" },
  ".cm-line": { padding: "0 12px 0 6px" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--text)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, ::selection":
    { backgroundColor: "color-mix(in oklch, var(--accent) 22%, transparent)" },
  ".cm-gutters": {
    backgroundColor: "var(--bg)",
    color: "var(--muted)",
    border: "none",
    borderRight: "1px solid var(--border)",
  },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 6px 0 10px", minWidth: "28px" },
  ".cm-activeLine": { backgroundColor: "color-mix(in oklch, var(--layer-hover) 60%, transparent)" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--text-2)" },
  ".cm-matchingBracket, &.cm-focused .cm-matchingBracket": {
    backgroundColor: "var(--accent-soft)",
    outline: "1px solid color-mix(in oklch, var(--accent) 45%, transparent)",
  },
  ".cm-nonmatchingBracket, &.cm-focused .cm-nonmatchingBracket": { color: "var(--down)" },
  ".cm-selectionMatch": { backgroundColor: "color-mix(in oklch, var(--accent) 12%, transparent)" },
  ".cm-searchMatch": {
    backgroundColor: `color-mix(in oklch, ${WARN} 28%, transparent)`,
    outline: `1px solid color-mix(in oklch, ${WARN} 60%, transparent)`,
  },
  ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: `color-mix(in oklch, ${WARN} 55%, transparent)` },

  // Panels (search).
  ".cm-panels": { backgroundColor: "var(--layer)", color: "var(--text)" },
  ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--border)" },
  ".cm-panels.cm-panels-bottom": { borderTop: "1px solid var(--border)" },
  ".cm-panel.cm-search": { padding: "6px 28px 6px 8px", fontFamily: "inherit", fontSize: "12px" },
  ".cm-panel.cm-search label": { fontSize: "12px", color: "var(--text-2)" },
  ".cm-textfield": {
    backgroundColor: "var(--bg)",
    color: "var(--text)",
    border: "1px solid var(--border)",
    borderRadius: "var(--radius-sm, 6px)",
    padding: "2px 6px",
    fontSize: "12px",
  },
  ".cm-textfield:focus": { outline: "none", borderColor: "var(--accent)" },
  ".cm-button": {
    backgroundImage: "none",
    backgroundColor: "var(--bg)",
    color: "var(--text)",
    border: "1px solid var(--border)",
    borderRadius: "var(--radius-sm, 6px)",
    padding: "2px 8px",
    fontSize: "12px",
  },
  ".cm-button:hover": { backgroundColor: "var(--layer-hover)" },
  ".cm-panel.cm-search [name=close]": { color: "var(--muted)", fontSize: "16px", right: "8px" },

  // Tooltips, completion list, hover cards, diagnostics.
  ".cm-tooltip": {
    backgroundColor: "var(--surface, var(--bg))",
    color: "var(--text)",
    border: "1px solid var(--border)",
    borderRadius: "var(--radius-sm, 6px)",
    boxShadow: "0 4px 16px var(--shadow-tint, rgb(0 0 0 / 0.12))",
    overflow: "hidden",
  },
  ".cm-tooltip-autocomplete > ul": { fontFamily: FONT, fontSize: "12.5px", maxHeight: "16em" },
  ".cm-tooltip-autocomplete > ul > li": { padding: "2px 8px !important" },
  ".cm-tooltip-autocomplete > ul > li[aria-selected]": { backgroundColor: "var(--accent-soft)", color: "var(--text)" },
  ".cm-completionDetail": { color: "var(--muted)", fontStyle: "normal", marginLeft: "1em" },
  ".cm-completionMatchedText": { textDecoration: "none", color: "var(--accent)", fontWeight: "600" },
  ".cm-completionIcon": { display: "none" },
  ".cm-tooltip.cm-completionInfo": { padding: "0", maxWidth: "360px" },
  ".cm-latex-cite": { padding: "6px 10px", maxWidth: "360px", fontFamily: "inherit", lineHeight: "1.4" },
  ".cm-latex-cite-title": { fontWeight: "600", color: "var(--text)" },
  ".cm-latex-cite-meta": { color: "var(--muted)", marginTop: "2px", fontSize: "12px" },
  ".cm-latex-cite-missing": { color: "var(--muted)", fontStyle: "italic" },

  ".cm-diagnostic": { padding: "4px 10px 4px 9px", fontSize: "12.5px" },
  ".cm-diagnostic-error": { borderLeft: "3px solid var(--down)" },
  ".cm-diagnostic-warning": { borderLeft: `3px solid ${WARN}` },
  ".cm-diagnostic-info": { borderLeft: "3px solid var(--accent)" },
  ".cm-diagnosticSource": { color: "var(--muted)", opacity: "1" },
  ".cm-lintRange": { backgroundImage: "none !important", paddingBottom: "0" },
  ".cm-lintRange-error": { textDecoration: "underline wavy var(--down)", textUnderlineOffset: "3px" },
  ".cm-lintRange-warning": { textDecoration: `underline wavy ${WARN}`, textUnderlineOffset: "3px" },
  ".cm-lintRange-info": {
    textDecoration: "underline dotted color-mix(in oklch, var(--accent) 70%, transparent)",
    textUnderlineOffset: "3px",
  },
  ".cm-lintRange-active": { backgroundColor: "var(--accent-soft)" },
  ".cm-lintPoint:after": { borderBottomColor: "var(--down)" },
  ".cm-lintPoint-warning:after": { borderBottomColor: WARN },
  ".cm-lintPoint-info:after": { borderBottomColor: "var(--accent)" },
  ".cm-gutter-lint": { width: "14px" },
  ".cm-gutter-lint .cm-gutterElement": { padding: "0", display: "flex", alignItems: "center", justifyContent: "center" },
  ".cm-lint-marker": { content: "normal", width: "7px", height: "7px", borderRadius: "50%" },
  ".cm-lint-marker-error": { content: "normal", backgroundColor: "var(--down)" },
  ".cm-lint-marker-warning": { content: "normal", backgroundColor: WARN },
  ".cm-lint-marker-info": { content: "normal", backgroundColor: "var(--accent)", opacity: "0.6" },
  ".cm-tooltip-lint": { maxWidth: "480px" },
});

const highlight = HighlightStyle.define([
  { tag: t.tagName, color: "var(--accent)" }, // \commands
  { tag: t.atom, color: ENV }, // environment and package names
  { tag: t.keyword, color: MATH, fontWeight: "500" }, // math delimiters; BibTeX @type
  { tag: t.special(t.variableName), color: MATH }, // letters in math
  { tag: t.comment, color: "var(--muted)", fontStyle: "italic" },
  { tag: t.bracket, color: "var(--text-2)" },
  { tag: t.number, color: NUMBER },
  { tag: t.string, color: STRING },
  { tag: t.definition(t.variableName), color: "var(--accent)", fontWeight: "600" }, // BibTeX key
  { tag: t.propertyName, color: ENV }, // BibTeX field
  { tag: t.operator, color: "var(--muted)" },
  { tag: t.variableName, color: "var(--text-2)" },
]);

// --------------------------------------------------------------- setText diff

// Splits text into lines, each keeping its "\n".
function splitLines(text) {
  const lines = text.match(/[^\n]*\n|[^\n]+$/g) || [];
  return lines;
}

// The changes turning `a` into `b`, in `a`'s coordinates: a line diff (LCS
// on the lines that differ after trimming the common head and tail), with
// each changed hunk then trimmed to its common prefix and suffix, so a
// one-word edit is a one-word change and the cursor keeps its place.
function diffChanges(a, b) {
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

// ------------------------------------------------------------------- mount

const external = Annotation.define();

function normalizeCompletions(c) {
  return {
    cites: Array.isArray(c?.cites) ? c.cites.filter((x) => x && x.key) : [],
    labels: Array.isArray(c?.labels) ? c.labels.filter((x) => typeof x === "string") : [],
  };
}

export function mountEditor(parent, options = {}) {
  const store = {
    path: options.path || "",
    completions: normalizeCompletions(options.completions),
  };
  let onChange = options.onChange || null;
  let onSave = options.onSave || null;
  let timer = null;
  let pending = false;
  let destroyed = false;

  const flush = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (!pending) return;
    pending = false;
    if (onChange) onChange(view.state.doc.toString());
  };
  const schedule = () => {
    pending = true;
    if (timer) clearTimeout(timer);
    timer = setTimeout(flush, 150);
  };

  const language = new Compartment();
  const readOnly = new Compartment();

  const state = EditorState.create({
    doc: normalizeNewlines(options.text || ""),
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      drawSelection(),
      EditorState.allowMultipleSelections.of(true),
      syntaxHighlighting(highlight),
      bracketMatching(),
      closeBrackets(),
      autocompletion({ override: [makeCompletionSource(store)], icons: false }),
      makeCiteHover(store),
      highlightActiveLine(),
      highlightSelectionMatches(),
      search({ top: true }),
      lintGutter(),
      EditorView.lineWrapping,
      language.of(languageFor(store.path)),
      readOnly.of(EditorState.readOnly.of(!!options.readOnly)),
      Prec.highest(
        keymap.of([
          {
            key: "Mod-s",
            preventDefault: true,
            run: () => {
              flush();
              if (onSave) onSave();
              return true;
            },
          },
        ]),
      ),
      keymap.of([
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        ...completionKeymap,
        ...lintKeymap,
        indentWithTab,
      ]),
      theme,
      EditorView.updateListener.of((update) => {
        if (!update.docChanged) return;
        if (update.transactions.some((tr) => tr.docChanged && !tr.annotation(external))) schedule();
      }),
      EditorView.domEventHandlers({
        blur: () => {
          flush();
          return false;
        },
      }),
    ],
  });

  const view = new EditorView({ state, parent });

  const handle = {
    setText(text) {
      if (destroyed) return;
      // A user edit still waiting for its debounce goes out first, so each
      // onChange is the text as the user left it.
      flush();
      const changes = diffChanges(view.state.doc.toString(), normalizeNewlines(String(text ?? "")));
      if (!changes.length) return;
      view.dispatch({
        changes,
        annotations: [external.of(true), Transaction.remote.of(true), Transaction.addToHistory.of(false)],
      });
    },
    getText() {
      return view.state.doc.toString();
    },
    setPath(path) {
      if (destroyed) return;
      flush();
      store.path = path || "";
      view.dispatch({ effects: language.reconfigure(languageFor(store.path)) });
    },
    setReadOnly(ro) {
      if (destroyed) return;
      view.dispatch({ effects: readOnly.reconfigure(EditorState.readOnly.of(!!ro)) });
    },
    setCompletions(c) {
      store.completions = normalizeCompletions(c);
    },
    setDiagnostics(list) {
      if (destroyed) return;
      const doc = view.state.doc;
      const diagnostics = [];
      for (const d of Array.isArray(list) ? list : []) {
        const n = Math.trunc(Number(d?.line));
        if (!(n >= 1)) continue;
        const line = doc.line(Math.min(n, doc.lines));
        // Underline the line's text, not its leading indentation.
        const indent = /^\s*/.exec(line.text)[0].length;
        const typesetting = d.severity === "typesetting";
        diagnostics.push({
          from: line.from + (indent < line.length ? indent : 0),
          to: line.to,
          severity: typesetting ? "info" : d.severity === "warning" ? "warning" : "error",
          source: typesetting ? "typesetting" : undefined,
          message: String(d.message ?? ""),
        });
      }
      view.dispatch(setDiagnostics(view.state, diagnostics));
    },
    goTo(lineNo) {
      if (destroyed) return;
      const doc = view.state.doc;
      const n = Math.min(Math.max(1, Math.trunc(Number(lineNo)) || 1), doc.lines);
      const pos = doc.line(n).from;
      view.dispatch({
        selection: { anchor: pos },
        effects: EditorView.scrollIntoView(pos, { y: "center" }),
      });
      view.focus();
    },
    focus() {
      if (!destroyed) view.focus();
    },
    destroy() {
      if (destroyed) return;
      flush();
      destroyed = true;
      onChange = onSave = null;
      view.destroy();
    },
  };
  return handle;
}

function normalizeNewlines(text) {
  return text.replace(/\r\n?/g, "\n");
}
