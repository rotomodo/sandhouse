//! What the app sends the LaTeX service (`crates/latex`, `ant-latex`) to
//! compile a LaTeX document, and what comes back. A document is a small
//! project of files (main.tex, chapters, .bib, figures, .cls templates);
//! the app checks who may read it and sends every file, and the service
//! compiles it in a sandbox and answers the PDF, the log and what went
//! wrong. See docs/guides/latex.md.

use serde::{Deserialize, Serialize};

/// Limits on what one compile may send, checked by the service (and worth
/// checking before sending).
pub const MAX_FILES: usize = 1000;
/// All files together, decoded.
pub const MAX_PROJECT_BYTES: usize = 50 * 1024 * 1024;
/// Characters in a file's path.
pub const MAX_PATH: usize = 255;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CompileRequest {
    /// The file to compile, e.g. `main.tex`: one of `files`.
    pub main: String,
    pub files: Vec<ProjectFile>,
    /// Also make SyncTeX data, for jumping between the source and the PDF.
    #[serde(default)]
    pub synctex: bool,
    /// Stop at the first error instead of carrying on to a PDF anyway (by
    /// default it carries on, so a small mistake doesn't hide the document).
    #[serde(default)]
    pub stop_on_first_error: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// Relative, with `/` between folders: `chapters/intro.tex`. No `..`,
    /// no leading `/`, no empty or hidden (`.`-led) parts.
    pub path: String,
    pub contents: FileContents,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileContents {
    /// Source: .tex, .bib, .cls, .sty and the like.
    Text(String),
    /// Anything else (figures, fonts), as standard base64.
    Base64(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompileResult {
    pub status: CompileStatus,
    /// The PDF as standard base64, when there is one. With errors there
    /// often still is (see `CompileRequest::stop_on_first_error`).
    pub pdf: Option<String>,
    /// SyncTeX data (gzipped, base64) when asked for and made.
    pub synctex: Option<String>,
    /// What went wrong or looks off, from the log, in order.
    pub diagnostics: Vec<Diagnostic>,
    /// The TeX log, cut short if long.
    pub log: String,
    /// The compiler's own output (Tectonic's messages), cut short if long.
    pub output: String,
    /// How long the compile took, in milliseconds.
    pub took_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompileStatus {
    /// A PDF and no errors (there may be warnings).
    Success,
    /// Errors; there may still be a PDF.
    Failed,
    /// Ran out of time or memory, and was stopped.
    TooBig,
    /// The request itself was wrong: a bad path, `main` not among the
    /// files, over the limits. `diagnostics` says what.
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    /// The project file it's in (`chapters/intro.tex`), when known and one
    /// of the project's own; `None` for one in a package or class.
    pub file: Option<String>,
    /// 1-based line in `file`, when known.
    pub line: Option<u32>,
    /// The first line of the message, e.g. `Undefined control sequence.`
    pub message: String,
    /// What follows it in the log (TeX's context, a package's further
    /// lines), if anything.
    pub details: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    /// Overfull and underfull boxes: layout, not mistakes.
    Typesetting,
}
