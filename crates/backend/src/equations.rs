//! A page's equations set by LaTeX for its PDF: the PDF service lays out
//! the page with Typst, and places these in it (`models::pdf::SetEquations`)
//! where it would have set each equation itself. LaTeX knows every LaTeX
//! command (`\DeclareMathOperator`, `\newcommand`, amsmath's
//! environments), which Typst's converter can't.
//!
//! All of a page's equations go to the LaTeX service (`latex`) in one
//! document, each on a page of its own cut to its size by the `preview`
//! package, and each writes its page and size to the log. Then:
//!
//! - one with an error on its lines, or that didn't write its line, isn't
//!   used, and the service sets that one itself;
//! - if the pages and the lines don't add up (one equation swallowed the
//!   next), or the service isn't there, is slow, or this page has had its
//!   share of compiles, none are, and the PDF comes out as before.
//!
//! So it never stops a PDF. Each equation is in a group of its own, and one
//! with an unbalanced brace isn't sent. The last few pages' results are
//! kept, so exporting the same page again doesn't compile again.

use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use models::{
    latex::{CompileRequest, CompileResult, FileContents, ProjectFile, Severity},
    math,
    pdf::{EquationBox, MAX_EQUATIONS_PDF, SetEquations},
};

use crate::state::AppState;

/// Past this many, the rest of a page's are set by the service.
const MAX_EQUATIONS: usize = 300;
/// Longer ones are too (as `ant_pdf::math` has it).
const MAX_TEX: usize = 4_000;
/// How long a PDF waits for LaTeX before doing without.
const WAIT: Duration = Duration::from_secs(20);
/// Compiles per page an hour (only new equations compile: see `CACHE`).
const COMPILES_PER_HOUR: i64 = 20;
/// Results kept, by the document compiled.
const CACHED: usize = 32;
/// The file compiled.
const MAIN: &str = "equations.tex";

/// Results by the document's SHA-256, oldest first.
type Cache = VecDeque<([u8; 32], Arc<SetEquations>)>;

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(|| Mutex::new(VecDeque::with_capacity(CACHED)));

/// `body`'s equations set by LaTeX, or `None` if there are none or LaTeX
/// couldn't (see the module's notes). `page` is whose share of compiles it
/// takes.
pub async fn set(state: &AppState, page: Uuid, body: &str) -> Option<SetEquations> {
    if !state.latex.set_up() {
        return None;
    }
    let equations: Vec<(String, bool)> =
        math::in_markdown(body).into_iter().filter(|(tex, _)| sendable(tex)).take(MAX_EQUATIONS).collect();
    if equations.is_empty() {
        return None;
    }
    let document = Document::new(&equations);
    let key: [u8; 32] = Sha256::digest(document.source.as_bytes()).into();
    if let Some(found) = cached(&key) {
        return Some((*found).clone());
    }
    match crate::db::rate_limits::allow(&state.db, "pdf_equations", &page.to_string(), COMPILES_PER_HOUR).await {
        Ok(true) => {}
        Ok(false) => return None,
        Err(err) => {
            tracing::warn!(%err, "couldn't check the PDF equations' rate limit");
            return None;
        }
    }
    let request = CompileRequest {
        main: MAIN.into(),
        files: vec![ProjectFile { path: MAIN.into(), contents: FileContents::Text(document.source.clone()) }],
        synctex: false,
        stop_on_first_error: false,
    };
    let result = match tokio::time::timeout(WAIT, state.latex.compile(&request)).await {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            tracing::warn!(?err, "LaTeX couldn't set a page's equations");
            return None;
        }
        Err(_) => {
            tracing::warn!("LaTeX took too long setting a page's equations");
            return None;
        }
    };
    let set = Arc::new(document.read(&result)?);
    let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.len() == CACHED {
        cache.pop_front();
    }
    cache.push_back((key, set.clone()));
    drop(cache);
    Some((*set).clone())
}

fn cached(key: &[u8; 32]) -> Option<Arc<SetEquations>> {
    let cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.iter().find(|(seen, _)| seen == key).map(|(_, set)| set.clone())
}

/// Whether to send `tex`: not too long, its braces pair up, and it doesn't
/// name what holds the equations together (the page it's on, the
/// document, the log's lines).
fn sendable(tex: &str) -> bool {
    tex.len() <= MAX_TEX
        && balanced(tex)
        && !["preview", "document", MARK, "sandhouse"].iter().any(|word| tex.contains(word))
}

/// Whether `tex`'s braces pair up (`\{` and `\}` aside), so it can't close
/// the box it's put in, or leave it open for the next.
fn balanced(tex: &str) -> bool {
    let mut depth: i32 = 0;
    let mut chars = tex.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// The LaTeX document for a page's equations, and which lines each is on.
struct Document<'a> {
    source: String,
    equations: &'a [(String, bool)],
    /// 1-based, each equation's first and last line: its own LaTeX and
    /// the two lines of ours around it.
    lines: Vec<(u32, u32)>,
}

/// Each equation's line in the log: its number, page, and size.
const MARK: &str = "SANDHOUSE-EQ";

/// 11pt, as the PDF's text (`ant_pdf::markup`). With what KaTeX has that
/// LaTeX doesn't, so what shows on screen prints: `\argmin`, `\argmax`,
/// `\R`, `\N`, `\Z`. `\DeclareMathOperator` (and amsopn's `\@declmathop`,
/// which it calls) is only for the preamble, so a copy is made for the
/// equations.
const PREAMBLE: &str = r"\documentclass[11pt]{article}
\usepackage{amsmath,amssymb,mathtools,bm}
\usepackage[active,tightpage]{preview}
\setlength\PreviewBorder{0pt}
\DeclareMathOperator*{\argmin}{arg\,min}
\DeclareMathOperator*{\argmax}{arg\,max}
\providecommand{\R}{\mathbb{R}}
\providecommand{\N}{\mathbb{N}}
\providecommand{\Z}{\mathbb{Z}}
\newsavebox\sandhouseeq
\makeatletter
\let\sandhouse@declmathop\@declmathop
\newcommand\sandhouseDeclareMathOperator{\@ifstar{\sandhouse@declmathop m}{\sandhouse@declmathop o}}
\def\sandhousepage{\the\pr@snippet}
\makeatother
\begin{document}
\let\DeclareMathOperator\sandhouseDeclareMathOperator
";

impl<'a> Document<'a> {
    fn new(equations: &'a [(String, bool)]) -> Self {
        let mut source = String::from(PREAMBLE);
        let mut line = PREAMBLE.lines().count() as u32;
        let mut lines = Vec::with_capacity(equations.len());
        for (i, (tex, display)) in equations.iter().enumerate() {
            let style = if *display { r"\displaystyle" } else { "" };
            // The LaTeX on lines of its own, so a `%` in it comments out
            // only its own text.
            source.push_str(&format!("\\begin{{preview}}\\sbox\\sandhouseeq{{\\begingroup${style}\n"));
            let opening = line + 1;
            let tex = tex.trim_end_matches(['\n', '\r']);
            source.push_str(tex);
            source.push('\n');
            // TeX reads the box's whole argument before setting it, so
            // its errors are on the closing line: that's the equation's
            // too.
            let closing = opening + tex.lines().count().max(1) as u32 + 1;
            source.push_str(&format!(
                "$\\endgroup}}\\usebox\\sandhouseeq\\typeout{{{MARK} {i} \\sandhousepage\\space\\the\\wd\\sandhouseeq\\space\\the\\ht\\sandhouseeq\\space\\the\\dp\\sandhouseeq}}\\end{{preview}}\n"
            ));
            lines.push((opening, closing));
            line = closing;
        }
        source.push_str("\\end{document}\n");
        Self { source, equations, lines }
    }

    /// What `result` says of each equation: `None` if nothing can be used.
    fn read(&self, result: &CompileResult) -> Option<SetEquations> {
        let pdf = STANDARD.decode(result.pdf.as_deref()?).ok()?;
        if pdf.len() > MAX_EQUATIONS_PDF {
            return None;
        }
        // Errors on an equation's lines rule it out; any elsewhere (the
        // preamble, or no line at all) rule them all out.
        let mut failed = vec![false; self.equations.len()];
        for error in result.diagnostics.iter().filter(|d| d.severity == Severity::Error) {
            let at = error.line.filter(|_| error.file.as_deref() == Some(MAIN));
            let i = at.and_then(|line| self.lines.iter().position(|&(from, to)| (from..=to).contains(&line)))?;
            failed[i] = true;
        }
        let mut boxes = Vec::new();
        let mut seen = 0;
        for line in result.log.lines().filter_map(|line| line.strip_prefix(MARK)) {
            let mut parts = line.split_whitespace();
            let i: usize = parts.next()?.parse().ok()?;
            let page: u32 = parts.next()?.parse().ok()?;
            let [width, height, depth] = [parts.next()?, parts.next()?, parts.next()?].map(points);
            // In order, one page each, starting at the first.
            if i != seen || page as usize != i + 1 {
                return None;
            }
            seen += 1;
            let (Some(width), Some(height), Some(depth)) = (width, height, depth) else { continue };
            let (tex, display) = &self.equations[i];
            if !failed[i] && width > 0.0 && height + depth > 0.0 {
                boxes.push(EquationBox { tex: tex.clone(), display: *display, page, width, height, depth });
            }
        }
        if seen != self.equations.len() || boxes.is_empty() {
            return None;
        }
        Some(SetEquations { pdf: STANDARD.encode(pdf), boxes })
    }
}

/// TeX's `12.34pt` in PDF points: TeX's are 1/72.27 of an inch, a PDF's
/// (and Typst's) 1/72.
fn points(dimen: &str) -> Option<f64> {
    let tex: f64 = dimen.strip_suffix("pt")?.parse().ok()?;
    (tex.is_finite() && tex >= 0.0).then(|| tex * 72.0 / 72.27)
}

#[cfg(test)]
mod tests {
    use models::latex::{CompileStatus, Diagnostic};

    use super::*;

    fn equations() -> Vec<(String, bool)> {
        vec![("a^2".into(), false), ("\\frac{1}{2}\n% note\n+ b".into(), true), ("x".into(), false)]
    }

    fn result(log: &str, errors: &[Option<u32>]) -> CompileResult {
        CompileResult {
            status: if errors.is_empty() { CompileStatus::Success } else { CompileStatus::Failed },
            pdf: Some(STANDARD.encode(b"%PDF-1.5")),
            synctex: None,
            diagnostics: errors
                .iter()
                .map(|&line| Diagnostic {
                    severity: Severity::Error,
                    file: line.map(|_| MAIN.into()),
                    line,
                    message: "Undefined control sequence.".into(),
                    details: String::new(),
                })
                .collect(),
            log: log.into(),
            output: String::new(),
            took_ms: 1,
        }
    }

    const LOG: &str = "This is XeTeX\nSANDHOUSE-EQ 0 1 10.5pt 7.1pt 0.0pt\nPreview: Snippet 1 ended.\n\
        SANDHOUSE-EQ 1 2 72.27pt 36.135pt 0.0pt\nSANDHOUSE-EQ 2 3 5.7pt 4.3pt 0.0pt\n";

    #[test]
    fn each_equation_on_its_own_lines() {
        let eqs = equations();
        let doc = Document::new(&eqs);
        let lines: Vec<&str> = doc.source.lines().collect();
        for (i, &(from, to)) in doc.lines.iter().enumerate() {
            let tex = eqs[i].0.trim_end();
            // Ours, the LaTeX, ours.
            assert!(lines[from as usize - 1].starts_with("\\begin{preview}"), "{i}");
            assert_eq!(lines[from as usize..to as usize - 1].join("\n"), tex, "{i}");
            assert!(lines[to as usize - 1].contains(&format!("{MARK} {i} ")), "{i}");
        }
        // One after another, nothing between.
        assert!(doc.lines.windows(2).all(|pair| pair[1].0 == pair[0].1 + 1));
        assert!(doc.source.contains("\\begingroup$\\displaystyle\n\\frac{1}{2}"));
        assert!(doc.source.ends_with("\\end{document}\n"));
    }

    #[test]
    fn sizes_come_from_the_log() {
        let eqs = equations();
        let set = Document::new(&eqs).read(&result(LOG, &[])).unwrap();
        assert_eq!(set.boxes.len(), 3);
        assert_eq!(
            set.boxes[1],
            EquationBox { tex: eqs[1].0.clone(), display: true, page: 2, width: 72.0, height: 36.0, depth: 0.0 }
        );
    }

    #[test]
    fn an_error_rules_out_its_equation_only() {
        let eqs = equations();
        let doc = Document::new(&eqs);
        let on_second = doc.lines[1].0 + 1;
        let set = doc.read(&result(LOG, &[Some(on_second)])).unwrap();
        assert_eq!(set.boxes.iter().map(|b| b.page).collect::<Vec<_>>(), [1, 3]);
        // In the preamble, or nowhere: none.
        assert!(doc.read(&result(LOG, &[Some(2)])).is_none());
        assert!(doc.read(&result(LOG, &[None])).is_none());
    }

    #[test]
    fn missing_or_shifted_lines_rule_out_all() {
        let eqs = equations();
        let doc = Document::new(&eqs);
        let missing = LOG.replace("SANDHOUSE-EQ 1 2 72.27pt 36.135pt 0.0pt\n", "");
        assert!(doc.read(&result(&missing, &[])).is_none());
        let shifted = LOG.replace("SANDHOUSE-EQ 2 3", "SANDHOUSE-EQ 2 4");
        assert!(doc.read(&result(&shifted, &[])).is_none());
        let mut no_pdf = result(LOG, &[]);
        no_pdf.pdf = None;
        assert!(doc.read(&no_pdf).is_none());
    }

    #[test]
    fn unbalanced_braces_stay_home() {
        assert!(balanced(r"\frac{a}{b} \{ x"));
        assert!(!balanced(r"x}{"));
        assert!(!balanced(r"\frac{a}{b"));
        assert!(balanced(r"\\{x}"));
        assert!(sendable(r"\argmin_x f"));
        assert!(!sendable(r"x \end{preview}\begin{preview}"));
        assert!(!sendable(r"\typeout{SANDHOUSE-EQ 0 1 1pt 1pt 1pt}"));
        assert!(!sendable(&"x".repeat(MAX_TEX + 1)));
    }
}
