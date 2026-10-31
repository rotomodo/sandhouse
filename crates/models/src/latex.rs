//! LaTeX spaces: documents (`LatexDoc`), each a small project of files
//! (main.tex, chapters, a .bib, figures, .cls templates) written together
//! and compiled to a PDF; and a library of references (`LatexRef`) the
//! space's documents cite.
//!
//! Also what the app sends the LaTeX service (`crates/latex`, `ant-latex`)
//! to compile a document, and what comes back (`CompileRequest`,
//! `CompileResult`): the app checks who may read it and sends every file,
//! and the service compiles it in a sandbox and answers the PDF, the log
//! and what went wrong. See docs/guides/latex.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;

/// Limits on what one compile may send, checked by the service (and worth
/// checking before sending).
pub const MAX_FILES: usize = 1000;
/// All files together, decoded.
pub const MAX_PROJECT_BYTES: usize = 50 * 1024 * 1024;
/// Characters in a file's path.
pub const MAX_PATH: usize = 255;
/// Folders deep, and characters in one part of a path.
pub const MAX_DEPTH: usize = 10;
pub const MAX_PART: usize = 100;
/// A text file's size, in bytes (the database checks the same).
pub const MAX_TEXT_FILE: usize = 2 * 1024 * 1024;
/// An uploaded file's size, in bytes (the database checks the same).
pub const MAX_UPLOAD: usize = 20 * 1024 * 1024;
/// A document's title, in characters.
pub const MAX_TITLE: usize = 120;
/// A citation key, in characters.
pub const MAX_KEY: usize = 100;
/// A reference's BibTeX entry, in bytes.
pub const MAX_ENTRY: usize = 64 * 1024;
/// The references one space's library holds.
pub const MAX_REFS: usize = 5000;

/// Whether `path` can be a file's path in a document: relative, with `/`
/// between folders, no `..`, no hidden or empty parts, and only letters,
/// digits, spaces and `- _ . +` (no parentheses, which would confuse
/// reading TeX's log). The LaTeX service checks the same.
pub fn check_path(path: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("`{path}` can't be a file name: {why}"));
    if path.is_empty() || path.len() > MAX_PATH {
        return bad(&format!("it should be 1 to {MAX_PATH} characters"));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return bad(&format!("at most {MAX_DEPTH} folders deep"));
    }
    for part in parts {
        if part.is_empty() {
            return bad("no empty parts, or `/` at the start or end");
        }
        if part.starts_with('.') {
            return bad("no parts starting with `.`");
        }
        if part.chars().count() > MAX_PART {
            return bad(&format!("each part at most {MAX_PART} characters"));
        }
        if !part.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | ' ')) {
            return bad("only letters, digits, spaces and - _ . +");
        }
    }
    Ok(())
}

/// A path as typed, tidied: trimmed, `\\` as `/`, no leading `./` or `/`.
pub fn clean_path(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    let path = path.trim_start_matches("./").trim_start_matches('/');
    path.split('/').map(str::trim).collect::<Vec<_>>().join("/")
}

/// Whether a file at `path` is source to edit as text, by its extension;
/// anything else (figures, fonts, PDFs) is uploaded as it is.
pub fn is_text_path(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "tex" | "bib" | "cls" | "sty" | "bst" | "bbx" | "cbx" | "lbx" | "dbx" | "def" | "cfg" | "clo" | "fd"
            | "ltx" | "dtx" | "ins" | "ist" | "txt" | "md" | "csv" | "dat" | "tsv" | "tikz" | "pgf" | "asy"
            | "gnuplot" | "lua" | "bbl"
    ) || !path.contains('.')
}

/// What a new document starts with.
pub const STARTER: &str = r"\documentclass[11pt]{article}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath, amssymb}
\usepackage{graphicx}
\usepackage{hyperref}

\title{Untitled}
\author{}
\date{\today}

\begin{document}
\maketitle

\begin{abstract}
What this paper is about, in a few sentences.
\end{abstract}

\section{Introduction}
Start writing here. Cite references from the space's library with
\verb|\cite{key}|, and they're listed at the end.

\bibliographystyle{plain}
\bibliography{references}

\end{document}
";

/// The .bib the space's library is written to at compile time, unless the
/// document has a file of that name itself.
pub const LIBRARY_BIB: &str = "references.bib";

/// What an embed of a document shows of it: its abstract if it has one,
/// else its opening words after `\\begin{document}`, as plain text (commands
/// dropped, their arguments kept), at most `max` characters.
pub fn excerpt(source: &str, max: usize) -> String {
    let body = match (source.find("\\begin{abstract}"), source.find("\\end{abstract}")) {
        (Some(start), Some(end)) if end > start => &source[start + "\\begin{abstract}".len()..end],
        _ => match source.find("\\begin{document}") {
            Some(start) => &source[start + "\\begin{document}".len()..],
            None => source,
        },
    };
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // A comment, to the end of the line.
            '%' => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                out.push(' ');
            }
            // A command's name goes; an escaped character stays.
            '\\' => match chars.peek() {
                Some(next) if next.is_alphabetic() => {
                    let mut name = String::new();
                    while let Some(next) = chars.peek().filter(|c| c.is_alphabetic()) {
                        name.push(*next);
                        chars.next();
                    }
                    // Whole environments and labels say nothing to a reader.
                    if matches!(name.as_str(), "begin" | "end" | "label" | "ref" | "cite" | "maketitle" | "tableofcontents")
                        && chars.peek() == Some(&'{')
                    {
                        for c in chars.by_ref() {
                            if c == '}' {
                                break;
                            }
                        }
                    }
                    out.push(' ');
                }
                Some(_) => {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                }
                None => {}
            },
            // A group's end runs into what follows (`\\section{Intro}Text`)
            // only if that's a word.
            '}' if chars.peek().is_some_and(|next| next.is_alphanumeric()) => out.push(' '),
            '{' | '}' | '$' => {}
            '~' => out.push(' '),
            c => out.push(c),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let mut text = words.join(" ");
    // What a dropped command leaves before punctuation.
    for mark in [".", ",", ";", ":", "!", "?", ")"] {
        text = text.replace(&format!(" {mark}"), mark);
    }
    if text.chars().count() > max {
        text = text.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_owned();
        text.push('…');
    }
    text
}

/// A document, as a LaTeX space lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatexDocSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub files: i64,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
    /// How its last compile went, if it's been compiled.
    pub built: Option<CompileStatus>,
}

/// A document, with its files (not what's in them) and its last compile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatexDoc {
    pub id: Uuid,
    pub board_id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    /// The file that's compiled.
    pub main_file: String,
    /// By path.
    pub files: Vec<LatexFile>,
    pub build: Option<Build>,
    pub updated_at: DateTime<Utc>,
    pub trashed_at: Option<DateTime<Utc>>,
}

impl LatexDoc {
    pub fn validate_title(title: &str) -> Result<(), String> {
        if title.is_empty() {
            return Err("give it a title".into());
        }
        if title.chars().count() > MAX_TITLE {
            return Err(format!("titles are at most {MAX_TITLE} characters"));
        }
        Ok(())
    }

    pub fn file(&self, path: &str) -> Option<&LatexFile> {
        self.files.iter().find(|file| file.path == path)
    }
}

/// One of a document's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatexFile {
    pub id: Uuid,
    pub path: String,
    /// Source, edited as text; otherwise bytes, uploaded.
    pub text: bool,
    /// In bytes.
    pub size: i64,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
}

/// How a document's last compile went: `CompileResult` without the PDF
/// (fetched on its own), and who compiled it when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub status: CompileStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub log: String,
    pub output: String,
    pub took_ms: u64,
    /// Whether it made a PDF (with errors it often still does).
    pub has_pdf: bool,
    pub built_at: DateTime<Utc>,
    pub built_by: Option<PublicUser>,
}

/// What's kept of a compile besides the PDF, as stored (`latex_builds`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildResult {
    pub status: CompileStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub log: String,
    pub output: String,
    pub took_ms: u64,
}

/// A reference in a space's library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatexRef {
    pub id: Uuid,
    /// What `\cite{…}` takes.
    pub key: String,
    /// The BibTeX entry, as it goes in the .bib.
    pub entry: String,
    pub title: String,
    /// "Ada Lovelace and Charles Babbage", as the entry has them.
    pub authors: String,
    pub year: String,
    pub doi: Option<String>,
}

/// A reference found by looking up a DOI or arXiv id, or searching, to add
/// to the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundRef {
    /// A key for it, made from the first author, year and a title word.
    pub key: String,
    pub entry: String,
    pub title: String,
    pub authors: String,
    pub year: String,
    pub doi: Option<String>,
    /// Where it was found: `Crossref`, `arXiv`, `OpenAlex`.
    pub source: String,
}

/// A document in the board's trash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedLatexDoc {
    pub id: Uuid,
    pub space_id: Uuid,
    pub space_title: String,
    pub title: String,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}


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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_tidied_and_checked() {
        assert_eq!(clean_path(" ./chapters\\intro.tex "), "chapters/intro.tex");
        assert!(check_path("chapters/intro.tex").is_ok());
        assert!(check_path("../etc/passwd").is_err());
        assert!(check_path(".hidden").is_err());
        assert!(check_path("a(b).tex").is_err());
        assert!(is_text_path("refs.bib") && is_text_path("Makefile") && !is_text_path("figure.png"));
    }

    #[test]
    fn an_excerpt_is_the_abstract_in_plain_words() {
        let source = "\\documentclass{article}\\begin{document}\\maketitle\n\\begin{abstract}\nWe show \\emph{fast} sorting % really\nin $O(n)$ time~\\cite{knuth}.\n\\end{abstract}\\section{Intro}Hi";
        assert_eq!(excerpt(source, 100), "We show fast sorting in O(n) time.");
        assert_eq!(excerpt("\\begin{document}\\section{Intro}Hello there\\end{document}", 100), "Intro Hello there");
        assert_eq!(excerpt("\\begin{document}one two three\\end{document}", 6), "one t…");
    }
}
