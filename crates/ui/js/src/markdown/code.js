// Code blocks' languages: what a fence's info string (```python) picks,
// for the editor's highlighting and the page being read (reader.js), so
// both colour code the same way. Each language is CodeMirror's legacy mode
// for it (small stream parsers, MIT), in a chunk of its own that's only
// fetched once a page has code in that language. Colours come from the
// `tok-*` classes (@lezer/highlight's classHighlighter), styled by the app
// (markdown.css, editor.css).

import { LanguageDescription, LanguageSupport, StreamLanguage } from "@codemirror/language";
import { classHighlighter, highlightCode } from "@lezer/highlight";

const legacy = (load, pick) => () => load().then((mod) => new LanguageSupport(StreamLanguage.define(pick(mod))));

const lang = (name, alias, load) => LanguageDescription.of({ name, alias, load });

// Names and aliases as people write them after the fence (GitHub's,
// mostly); matched without regard to case.
export const codeLanguages = [
  lang("JavaScript", ["js", "javascript", "mjs", "cjs", "jsx", "node"], legacy(() => import("@codemirror/legacy-modes/mode/javascript"), (m) => m.javascript)),
  lang("TypeScript", ["ts", "typescript", "tsx", "mts"], legacy(() => import("@codemirror/legacy-modes/mode/javascript"), (m) => m.typescript)),
  lang("JSON", ["json", "jsonc", "json5", "geojson"], legacy(() => import("@codemirror/legacy-modes/mode/javascript"), (m) => m.json)),
  lang("Python", ["py", "python", "python3", "py3"], legacy(() => import("@codemirror/legacy-modes/mode/python"), (m) => m.python)),
  lang("Rust", ["rs", "rust"], legacy(() => import("@codemirror/legacy-modes/mode/rust"), (m) => m.rust)),
  lang("Go", ["go", "golang"], legacy(() => import("@codemirror/legacy-modes/mode/go"), (m) => m.go)),
  lang("C", ["c", "h"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.c)),
  lang("C++", ["cpp", "c++", "cc", "cxx", "hpp", "hh"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.cpp)),
  lang("C#", ["cs", "csharp", "c#"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.csharp)),
  lang("Java", ["java"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.java)),
  lang("Kotlin", ["kt", "kotlin", "kts"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.kotlin)),
  lang("Scala", ["scala", "sc"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.scala)),
  lang("Dart", ["dart"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.dart)),
  lang("Objective-C", ["objc", "objective-c", "m"], legacy(() => import("@codemirror/legacy-modes/mode/clike"), (m) => m.objectiveC)),
  lang("Swift", ["swift"], legacy(() => import("@codemirror/legacy-modes/mode/swift"), (m) => m.swift)),
  lang("Ruby", ["rb", "ruby"], legacy(() => import("@codemirror/legacy-modes/mode/ruby"), (m) => m.ruby)),
  lang("Shell", ["sh", "bash", "shell", "zsh", "console", "shellsession", "fish"], legacy(() => import("@codemirror/legacy-modes/mode/shell"), (m) => m.shell)),
  lang("PowerShell", ["ps1", "powershell", "pwsh"], legacy(() => import("@codemirror/legacy-modes/mode/powershell"), (m) => m.powerShell)),
  lang("SQL", ["sql"], legacy(() => import("@codemirror/legacy-modes/mode/sql"), (m) => m.standardSQL)),
  lang("PostgreSQL", ["postgres", "postgresql", "psql", "pgsql"], legacy(() => import("@codemirror/legacy-modes/mode/sql"), (m) => m.pgSQL)),
  lang("MySQL", ["mysql", "mariadb"], legacy(() => import("@codemirror/legacy-modes/mode/sql"), (m) => m.mySQL)),
  lang("SQLite", ["sqlite"], legacy(() => import("@codemirror/legacy-modes/mode/sql"), (m) => m.sqlite)),
  lang("HTML", ["html", "htm", "xhtml", "svg", "vue"], legacy(() => import("@codemirror/legacy-modes/mode/xml"), (m) => m.html)),
  lang("XML", ["xml", "plist", "xsl", "rss"], legacy(() => import("@codemirror/legacy-modes/mode/xml"), (m) => m.xml)),
  lang("CSS", ["css"], legacy(() => import("@codemirror/legacy-modes/mode/css"), (m) => m.css)),
  lang("SCSS", ["scss"], legacy(() => import("@codemirror/legacy-modes/mode/css"), (m) => m.sCSS)),
  lang("Less", ["less"], legacy(() => import("@codemirror/legacy-modes/mode/css"), (m) => m.less)),
  lang("YAML", ["yaml", "yml"], legacy(() => import("@codemirror/legacy-modes/mode/yaml"), (m) => m.yaml)),
  lang("TOML", ["toml"], legacy(() => import("@codemirror/legacy-modes/mode/toml"), (m) => m.toml)),
  lang("INI", ["ini", "properties", "cfg", "conf", "editorconfig", "env", "dotenv"], legacy(() => import("@codemirror/legacy-modes/mode/properties"), (m) => m.properties)),
  lang("Dockerfile", ["dockerfile", "docker", "containerfile"], legacy(() => import("@codemirror/legacy-modes/mode/dockerfile"), (m) => m.dockerFile)),
  lang("Nginx", ["nginx"], legacy(() => import("@codemirror/legacy-modes/mode/nginx"), (m) => m.nginx)),
  lang("Diff", ["diff", "patch"], legacy(() => import("@codemirror/legacy-modes/mode/diff"), (m) => m.diff)),
  lang("Lua", ["lua"], legacy(() => import("@codemirror/legacy-modes/mode/lua"), (m) => m.lua)),
  lang("Perl", ["pl", "perl"], legacy(() => import("@codemirror/legacy-modes/mode/perl"), (m) => m.perl)),
  lang("R", ["r"], legacy(() => import("@codemirror/legacy-modes/mode/r"), (m) => m.r)),
  lang("Julia", ["jl", "julia"], legacy(() => import("@codemirror/legacy-modes/mode/julia"), (m) => m.julia)),
  lang("MATLAB", ["matlab", "octave"], legacy(() => import("@codemirror/legacy-modes/mode/octave"), (m) => m.octave)),
  lang("Haskell", ["hs", "haskell"], legacy(() => import("@codemirror/legacy-modes/mode/haskell"), (m) => m.haskell)),
  lang("OCaml", ["ml", "ocaml"], legacy(() => import("@codemirror/legacy-modes/mode/mllike"), (m) => m.oCaml)),
  lang("F#", ["fs", "fsharp", "f#"], legacy(() => import("@codemirror/legacy-modes/mode/mllike"), (m) => m.fSharp)),
  lang("Elm", ["elm"], legacy(() => import("@codemirror/legacy-modes/mode/elm"), (m) => m.elm)),
  lang("Erlang", ["erl", "erlang"], legacy(() => import("@codemirror/legacy-modes/mode/erlang"), (m) => m.erlang)),
  lang("Clojure", ["clj", "clojure", "cljs", "edn"], legacy(() => import("@codemirror/legacy-modes/mode/clojure"), (m) => m.clojure)),
  lang("Common Lisp", ["lisp", "commonlisp", "cl", "elisp"], legacy(() => import("@codemirror/legacy-modes/mode/commonlisp"), (m) => m.commonLisp)),
  lang("Scheme", ["scheme", "scm", "racket"], legacy(() => import("@codemirror/legacy-modes/mode/scheme"), (m) => m.scheme)),
  lang("Groovy", ["groovy", "gradle"], legacy(() => import("@codemirror/legacy-modes/mode/groovy"), (m) => m.groovy)),
  lang("CMake", ["cmake"], legacy(() => import("@codemirror/legacy-modes/mode/cmake"), (m) => m.cmake)),
  lang("Protobuf", ["proto", "protobuf"], legacy(() => import("@codemirror/legacy-modes/mode/protobuf"), (m) => m.protobuf)),
  lang("Fortran", ["f90", "fortran", "f95"], legacy(() => import("@codemirror/legacy-modes/mode/fortran"), (m) => m.fortran)),
  lang("Verilog", ["verilog", "v", "sv", "systemverilog"], legacy(() => import("@codemirror/legacy-modes/mode/verilog"), (m) => m.verilog)),
  lang("VHDL", ["vhdl", "vhd"], legacy(() => import("@codemirror/legacy-modes/mode/vhdl"), (m) => m.vhdl)),
  lang("Assembly", ["asm", "assembly", "s", "nasm"], legacy(() => import("@codemirror/legacy-modes/mode/gas"), (m) => m.gas)),
  lang("LaTeX", ["tex", "latex"], legacy(() => import("@codemirror/legacy-modes/mode/stex"), (m) => m.stex)),
  lang("SPARQL", ["sparql", "rq"], legacy(() => import("@codemirror/legacy-modes/mode/sparql"), (m) => m.sparql)),
  lang("Cypher", ["cypher", "cql"], legacy(() => import("@codemirror/legacy-modes/mode/cypher"), (m) => m.cypher)),
  lang("HTTP", ["http"], legacy(() => import("@codemirror/legacy-modes/mode/http"), (m) => m.http)),
  lang("Gherkin", ["gherkin", "feature", "cucumber"], legacy(() => import("@codemirror/legacy-modes/mode/gherkin"), (m) => m.gherkin)),
  lang("Pascal", ["pascal", "delphi"], legacy(() => import("@codemirror/legacy-modes/mode/pascal"), (m) => m.pascal)),
  lang("Crystal", ["cr", "crystal"], legacy(() => import("@codemirror/legacy-modes/mode/crystal"), (m) => m.crystal)),
  lang("Tcl", ["tcl"], legacy(() => import("@codemirror/legacy-modes/mode/tcl"), (m) => m.tcl)),
  lang("Visual Basic", ["vb", "vbnet", "vba"], legacy(() => import("@codemirror/legacy-modes/mode/vb"), (m) => m.vb)),
];

// The fence's first word, the way pulldown-cmark reads it for the
// `language-…` class.
export const fenceLanguage = (info) => (/^\s*(\S+)/.exec(info || "") || [])[1] || "";

// The language a fence's info string names, if it's one of ours.
export function findLanguage(info) {
  const name = fenceLanguage(info).toLowerCase();
  if (!name) return null;
  return codeLanguages.find((desc) => desc.alias.includes(name) || desc.name.toLowerCase() === name) || null;
}

// `code`'s text, highlighted in place: its text split into spans with
// `tok-*` classes (made as text nodes, so nothing in the code is read as
// HTML). Fetches the language the first time; does nothing for one that
// isn't ours.
export async function highlightElement(code, info) {
  const desc = findLanguage(info);
  if (!desc) return false;
  const support = desc.support || (await desc.load());
  const text = code.textContent;
  const tree = support.language.parser.parse(text);
  const out = document.createDocumentFragment();
  highlightCode(
    text,
    tree,
    classHighlighter,
    (piece, classes) => {
      if (!classes) {
        out.append(piece);
        return;
      }
      const span = document.createElement("span");
      span.className = classes;
      span.textContent = piece;
      out.append(span);
    },
    () => out.append("\n"),
  );
  // Changed while the language loaded: leave it.
  if (code.textContent !== text) return false;
  code.replaceChildren(out);
  return true;
}
