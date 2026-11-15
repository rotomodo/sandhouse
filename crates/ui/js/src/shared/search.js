// Find (and replace) in an editor (@codemirror/search): its panel and the
// matches it marks, the same in the Markdown and LaTeX editors. Spread into
// each one's EditorView.theme.

// The amber both editors mark with: warnings in LaTeX, matches in both.
export const WARN = "light-dark(oklch(0.58 0.13 70), oklch(0.82 0.12 80))";

export const SEARCH_THEME = {
  ".cm-searchMatch": {
    backgroundColor: `color-mix(in oklch, ${WARN} 28%, transparent)`,
    outline: `1px solid color-mix(in oklch, ${WARN} 60%, transparent)`,
  },
  ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: `color-mix(in oklch, ${WARN} 55%, transparent)` },

  // The panel.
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
};
