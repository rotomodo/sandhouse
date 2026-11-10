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
        "tex"
            | "bib"
            | "cls"
            | "sty"
            | "bst"
            | "bbx"
            | "cbx"
            | "lbx"
            | "dbx"
            | "def"
            | "cfg"
            | "clo"
            | "fd"
            | "ltx"
            | "dtx"
            | "ins"
            | "ist"
            | "txt"
            | "md"
            | "csv"
            | "dat"
            | "tsv"
            | "tikz"
            | "pgf"
            | "asy"
            | "gnuplot"
            | "lua"
            | "bbl"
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
                    if matches!(
                        name.as_str(),
                        "begin" | "end" | "label" | "ref" | "cite" | "maketitle" | "tableofcontents"
                    ) && chars.peek() == Some(&'{')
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
    /// The folder it's in (`models::folder`); `None` at the top of its space.
    #[serde(default)]
    pub parent_id: Option<Uuid>,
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
        crate::space::check_title(title, MAX_TITLE)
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
    fn titles_go_into_tex_safely() {
        assert_eq!(tex_text("R&D: 100% of #1_x"), r"R\&D: 100\% of \#1\_x");
        assert_eq!(tex_text(r"a\b^c"), "a b c");
        let starter = LatexProject::starter(" R&D ");
        assert_eq!((starter.title.as_str(), starter.main.as_str()), ("R&D", "main.tex"));
        assert!(starter.files[0].body.contains(r"\title{R\&D}"));
    }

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

/// A LaTeX document as a space document (`LATEX`, `.stex`): its title,
/// the file that's compiled, and its text files, each live text, kept by
/// id so renaming one keeps the edits made to it meanwhile. Uploaded files
/// (figures, fonts) aren't in it: they're kept beside it, by path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatexProject {
    pub title: String,
    pub main: String,
    #[serde(default)]
    pub files: Vec<ProjectText>,
}

impl LatexProject {
    /// A new document called `title`: a small article (`STARTER`) with
    /// that title, as `main.tex`.
    pub fn starter(title: &str) -> LatexProject {
        let title = title.trim();
        let body = STARTER.replace("\\title{Untitled}", &format!("\\title{{{}}}", tex_text(title)));
        let main = "main.tex".to_owned();
        LatexProject {
            title: title.to_owned(),
            main: main.clone(),
            files: vec![ProjectText { id: Uuid::new_v4().to_string(), path: main, body }],
        }
    }
}

/// A title as TeX text: its special characters escaped.
fn tex_text(title: &str) -> String {
    title
        .chars()
        .flat_map(|c| match c {
            '&' | '%' | '#' | '_' | '$' | '{' | '}' => vec!['\\', c],
            '\\' | '^' | '~' => vec![' '],
            c => vec![c],
        })
        .collect()
}

/// One of a `LatexProject`'s text files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectText {
    /// A uuid; an assistant may write any name for a new one, which is
    /// made one (`space_doc::object_uuid`).
    #[serde(default)]
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub body: String,
}

impl LatexProject {
    /// Its text file at `path`.
    pub fn text(&self, path: &str) -> Option<&ProjectText> {
        self.files.iter().find(|file| file.path == path)
    }
}

static TEXT_FILE_SHAPE: crate::space_doc::Shape =
    crate::space_doc::Shape { fields: &[("body", crate::space_doc::Field::Text { max: MAX_TEXT_FILE })] };

static PROJECT_SHAPE: crate::space_doc::Shape = crate::space_doc::Shape {
    fields: &[
        ("title", crate::space_doc::Field::Text { max: MAX_TITLE }),
        ("files", crate::space_doc::Field::List { id: "id", max: MAX_FILES, item: &TEXT_FILE_SHAPE }),
    ],
};

pub const LATEX_GUIDE: &str = "A LaTeX document (`stex`) is JSON: \
{\"title\", \"main\": the path compiled (\"main.tex\"), \"files\": [{\"id\", \"path\", \"body\"}]}, \
its text files (.tex, .bib, .cls, ...); a new file's id can be any name. Figures are uploaded \
separately and aren't listed. Paths use `/` between folders; letters, digits, spaces and - _ . +.";

/// LaTeX documents, as a kind of space document.
pub struct LatexKind;

pub static LATEX: LatexKind = LatexKind;

impl crate::space_doc::Kind for LatexKind {
    fn name(&self) -> &'static str {
        "latex"
    }

    fn extension(&self) -> &'static str {
        "stex"
    }

    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        &[crate::space::SpaceKind::Latex]
    }

    fn shape(&self) -> &'static crate::space_doc::Shape {
        &PROJECT_SHAPE
    }

    fn guide(&self) -> &'static str {
        LATEX_GUIDE
    }

    fn parse(&self, value: serde_json::Value) -> Result<serde_json::Value, crate::space_doc::DocError> {
        use crate::space_doc::{DocError, err, object_uuid};
        let mut project: LatexProject = serde_json::from_value(value).map_err(|e| err(e.to_string()))?;
        project.title = project.title.trim().to_owned();
        LatexDoc::validate_title(&project.title).map_err(DocError)?;
        if project.files.len() > MAX_FILES {
            return Err(err(format!("a document has at most {MAX_FILES} files")));
        }
        let mut paths = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        for (i, file) in project.files.iter_mut().enumerate() {
            file.path = clean_path(&file.path);
            check_path(&file.path).map_err(DocError)?;
            if !is_text_path(&file.path) {
                return Err(err(format!("`{}` isn't a text file: upload it instead", file.path)));
            }
            if file.body.len() > MAX_TEXT_FILE {
                return Err(err(format!("a file can be at most {} MB", MAX_TEXT_FILE / 1024 / 1024)));
            }
            if !paths.insert(file.path.to_lowercase()) {
                return Err(err(format!("two files are called `{}`", file.path)));
            }
            let name = if file.id.trim().is_empty() { format!("file {i} {}", file.path) } else { file.id.clone() };
            file.id = object_uuid(name.trim()).to_string();
            if !ids.insert(file.id.clone()) {
                return Err(err(format!("two files have the id {}", file.id)));
            }
        }
        project.main = clean_path(&project.main);
        if !project.files.is_empty() && project.text(&project.main).is_none() {
            return Err(err(format!("there's no file `{}` to compile", project.main)));
        }
        serde_json::to_value(&project).map_err(|e| err(e.to_string()))
    }

    fn render(&self, value: &serde_json::Value) -> String {
        crate::space_doc::render_as::<LatexProject>(value)
    }

    fn title(&self, value: &serde_json::Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    fn plain_text(&self, value: &serde_json::Value) -> String {
        let mut text = vec![value["title"].as_str()];
        for file in value["files"].as_array().into_iter().flatten() {
            text.push(file["body"].as_str());
        }
        text.into_iter().flatten().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    fn size(&self, value: &serde_json::Value) -> i32 {
        value["files"].as_array().map_or(0, |files| files.len() as i32)
    }

    /// The file it compiles.
    fn summary(&self, value: &serde_json::Value) -> serde_json::Value {
        serde_json::json!({ "main": value["main"] })
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;
    use crate::space_doc::Kind;
    use serde_json::json;

    #[test]
    fn a_project_file_names_its_files_and_keeps_to_the_rules() {
        let value = json!({ "title": " Thesis ", "main": "./main.tex", "files": [
            { "id": "main", "path": "main.tex", "body": "\\documentclass{article}" },
            { "path": "chapters/one.tex", "body": "" },
        ] });
        let value = LATEX.parse(value).unwrap();
        let project: LatexProject = serde_json::from_value(value.clone()).unwrap();
        assert_eq!((project.title.as_str(), project.main.as_str()), ("Thesis", "main.tex"));
        assert!(project.files.iter().all(|file| uuid::Uuid::parse_str(&file.id).is_ok()));
        assert_eq!(LATEX.parse(LATEX.unrender(&LATEX.render(&value)).unwrap()).unwrap(), value);
        assert_eq!(LATEX.size(&value), 2);
        for bad in [
            json!({ "title": "T", "main": "nope.tex", "files": [{ "path": "main.tex" }] }),
            json!({ "title": "T", "main": "main.tex", "files": [{ "path": "main.tex" }, { "path": "Main.tex" }] }),
            json!({ "title": "T", "main": "a.png", "files": [{ "path": "a.png" }] }),
            json!({ "title": "T", "main": "../x.tex", "files": [{ "path": "../x.tex" }] }),
            json!({ "title": "", "main": "main.tex", "files": [] }),
        ] {
            assert!(LATEX.parse(bad.clone()).is_err(), "{bad}");
        }
    }
}
