//! Reading a TeX log into `Diagnostic`s: errors, warnings and bad boxes,
//! with the project file and line each is in where the log says.
//!
//! A TeX log doesn't say which file a message is about directly. It prints
//! `(./chapters/intro.tex` when it starts reading a file and `)` when it's
//! done, so the file is tracked as a stack of open parentheses. Other
//! parentheses (`(hyperref)`, `(15.0pt too wide)`) go on the stack too, as
//! "not a file", so they balance out. The lines of an error's context
//! (`l.12 \foo(x`) are the person's own source and aren't counted.
//!
//! TeX also wraps log lines at 79 characters; a line of exactly that
//! length is joined to the next before reading.
//!
//! The same format comes from any TeX engine, so this would serve TeX Live
//! as well as Tectonic.

use std::collections::HashSet;

use models::latex::{Diagnostic, Severity};

/// Where TeX wraps its log lines (`max_print_line`).
const WRAP: usize = 79;
/// How far after `! …` to look for its `l.<line>`.
const CONTEXT_LINES: usize = 30;
/// At most this many diagnostics; a broken document can have thousands.
const MAX_DIAGNOSTICS: usize = 200;

/// What to know about the project to name its files.
pub struct Files<'a> {
    /// The project's paths, as in the request.
    pub paths: &'a HashSet<String>,
    /// The folder the project was compiled in, as it may show in the log.
    pub root: &'a str,
}

impl Files<'_> {
    /// The project path for a file name in the log, if it's one of the
    /// project's (`./chapters/intro.tex`, `/job/src/main.tex`, `main.tex`).
    fn project_path(&self, name: &str) -> Option<String> {
        let name = name.strip_prefix(self.root).map(|rest| rest.trim_start_matches('/')).unwrap_or(name);
        let name = name.trim_start_matches("./");
        self.paths.contains(name).then(|| name.to_owned())
    }
}

pub fn parse(log: &str, files: &Files<'_>) -> Vec<Diagnostic> {
    let lines = unwrap_lines(log);
    // Each open parenthesis: the file it opened, if it was one.
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut found: Vec<Diagnostic> = Vec::new();
    let current = |stack: &[Option<String>]| -> Option<String> {
        stack.iter().rev().find_map(|open| open.as_deref()).and_then(|name| files.project_path(name))
    };

    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        if let Some(message) = line.strip_prefix("! ") {
            // An error: the message, then TeX's context, ending at `l.<n>`.
            let file = current(&stack);
            let mut details = Vec::new();
            let mut at = None;
            let mut end = i + 1;
            while end < lines.len() && end <= i + CONTEXT_LINES {
                let next = &lines[end];
                end += 1;
                if next.starts_with("! ") {
                    end -= 1;
                    break;
                }
                if let Some(n) = context_line(next) {
                    at = Some(n);
                    details.push(next.clone());
                    // The line after shows the rest of the source line.
                    if end < lines.len() && !lines[end].trim().is_empty() {
                        details.push(lines[end].clone());
                        end += 1;
                    }
                    break;
                }
                details.push(next.clone());
            }
            // Without an `l.<n>`, don't swallow what follows.
            if at.is_none() {
                end = i + 1 + details.iter().take_while(|l| !l.trim().is_empty()).count();
                details.truncate(end - i - 1);
            }
            push(&mut found, Severity::Error, file, at, message, &details);
            i = end;
            continue;
        }

        if let Some((severity, message, mut line_no, continued)) = warning(&lines, i) {
            if line_no.is_none() {
                line_no = continued.iter().find_map(|l| input_line(l));
            }
            push(&mut found, severity, current(&stack), line_no, &message, &continued);
            // Parentheses in a warning (`(hyperref)` continuations) are
            // balanced or not files; count them like any other line.
            for l in std::iter::once(line).chain(continued.iter()) {
                track(l, &mut stack);
            }
            i += 1 + continued.len();
            continue;
        }

        track(line, &mut stack);
        i += 1;
    }

    found.truncate(MAX_DIAGNOSTICS);
    found
}

fn push(
    found: &mut Vec<Diagnostic>,
    severity: Severity,
    file: Option<String>,
    line: Option<u32>,
    message: &str,
    details: &[String],
) {
    let diagnostic = Diagnostic {
        severity,
        file,
        line,
        message: message.trim().to_owned(),
        details: details.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n").trim().to_owned(),
    };
    if !found.contains(&diagnostic) {
        found.push(diagnostic);
    }
}

/// Joins lines TeX wrapped at `WRAP` characters.
fn unwrap_lines(log: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for line in log.lines() {
        pending.push_str(line);
        if line.chars().count() != WRAP {
            lines.push(std::mem::take(&mut pending));
        }
    }
    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}

/// `l.12 \foo` → 12.
fn context_line(line: &str) -> Option<u32> {
    let rest = line.strip_prefix("l.")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `… on input line 12.` → 12.
fn input_line(text: &str) -> Option<u32> {
    let at = text.find("on input line ")? + "on input line ".len();
    text[at..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

/// A warning or bad box starting at `lines[i]`: its severity, message, line
/// and the continuation lines that belong to it.
fn warning(lines: &[String], i: usize) -> Option<(Severity, String, Option<u32>, Vec<String>)> {
    let line = &lines[i];

    // Overfull \hbox (15.0pt too wide) in paragraph at lines 20--21
    // Underfull \vbox (badness 10000) detected at line 30
    if line.starts_with("Overfull \\") || line.starts_with("Underfull \\") {
        let at = ["at lines ", "at line "]
            .iter()
            .find_map(|marker| line.find(marker).map(|at| at + marker.len()))
            .and_then(|at| line[at..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok());
        return Some((Severity::Typesetting, line.clone(), at, Vec::new()));
    }

    // LaTeX Warning: …, LaTeX Font Warning: …,
    // Package hyperref Warning: …, Class revtex4-2 Warning: …
    let at = line.find(" Warning: ")?;
    let source = &line[..at];
    let words: Vec<&str> = source.split(' ').collect();
    let name = match words.as_slice() {
        ["LaTeX"] => "LaTeX",
        ["LaTeX", kind] | ["Package", kind] | ["Class", kind] | ["Module", kind] => *kind,
        _ => return None,
    };
    let message = line.clone();
    // Continuations: `(hyperref)                removing …`.
    let marker = format!("({name})");
    let continued: Vec<String> = lines[i + 1..].iter().take_while(|l| l.starts_with(&marker)).cloned().collect();
    Some((Severity::Warning, message.clone(), input_line(&message), continued))
}

/// Updates the stack of open parentheses for one line.
fn track(line: &str, stack: &mut Vec<Option<String>>) {
    let mut rest = line;
    while let Some(at) = rest.find(['(', ')']) {
        if rest[at..].starts_with(')') {
            stack.pop();
            rest = &rest[at + 1..];
            continue;
        }
        let after = &rest[at + 1..];
        let name_end = after.find(|c: char| c.is_whitespace() || c == '(' || c == ')').unwrap_or(after.len());
        let name = &after[..name_end];
        stack.push(looks_like_file(name).then(|| name.to_owned()));
        rest = &after[name_end..];
    }
}

/// `./main.tex`, `/x/y.sty`, `article.cls`; not `15.0pt` or `hyperref`.
fn looks_like_file(name: &str) -> bool {
    if name.starts_with("./") || name.starts_with('/') {
        return true;
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (1..=8).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphabetic())
                && stem.chars().next().is_some_and(|c| !c.is_ascii_digit())
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = r"This is XeTeX, Version 3.141592653-2.6-0.999995 (Tectonic) (preloaded format=latex 2022.1.1)
entering extended mode
(/tmp/job-abc/src/main.tex
LaTeX2e <2022-11-01> patch level 1
(article.cls
Document Class: article 2022/07/02 v1.4n Standard LaTeX document class
(size10.clo
File: size10.clo 2022/07/02 v1.4n Standard LaTeX file (size option)
)
\c@part=\count185
)
(hyperref.sty
Package hyperref Warning: Token not allowed in a PDF string (Unicode):
(hyperref)                removing `\foo' on input line 5.

)
(./chapters/intro.tex
! Undefined control sequence.
l.3 \foo
        (x
The control sequence at the end of the top line
of your error message was never \def'ed. If you have
misspelled it (e.g., `\hobx'), type `I' and the correct
spelling (e.g., `I\hbox'). Otherwise just continue,
and I'll forget about whatever was undefined.

Overfull \hbox (15.0pt too wide) in paragraph at lines 20--21
[]\TU/lmr/m/n/10 aaaa|
 []

)
LaTeX Warning: Citation `knuth' on page 1 undefined on input line 12.

! LaTeX Error: File `missing.sty' not found.

Type X to quit or <RETURN> to proceed,
or enter new name. (Default extension: sty)

Enter file name:
! Emergency stop.
<read *>

l.14 \usepackage
                {missing}^^M
*** (cannot \read from terminal in nonstop modes)
";

    fn parsed() -> Vec<Diagnostic> {
        let paths: HashSet<String> = ["main.tex", "chapters/intro.tex"].into_iter().map(String::from).collect();
        parse(LOG, &Files { paths: &paths, root: "/tmp/job-abc/src" })
    }

    #[test]
    fn finds_errors_with_their_file_and_line() {
        let found = parsed();
        let undefined = found.iter().find(|d| d.message == "Undefined control sequence.").unwrap();
        assert_eq!(undefined.severity, Severity::Error);
        assert_eq!(undefined.file.as_deref(), Some("chapters/intro.tex"));
        assert_eq!(undefined.line, Some(3));
        assert!(undefined.details.contains("l.3 \\foo"));

        let missing = found.iter().find(|d| d.message.starts_with("LaTeX Error: File `missing.sty'")).unwrap();
        assert_eq!(missing.file.as_deref(), Some("main.tex"));
        // Its own context has no `l.`; the next error's does.
        let stop = found.iter().find(|d| d.message == "Emergency stop.").unwrap();
        assert_eq!(stop.line, Some(14));
        assert_eq!(stop.file.as_deref(), Some("main.tex"));
    }

    #[test]
    fn finds_warnings_and_bad_boxes() {
        let found = parsed();
        let hyperref = found.iter().find(|d| d.message.starts_with("Package hyperref Warning:")).unwrap();
        assert_eq!(hyperref.severity, Severity::Warning);
        // In hyperref.sty, which isn't the project's.
        assert_eq!(hyperref.file, None);
        assert_eq!(hyperref.line, Some(5));

        let citation = found.iter().find(|d| d.message.contains("Citation `knuth'")).unwrap();
        assert_eq!((citation.file.as_deref(), citation.line), (Some("main.tex"), Some(12)));

        let overfull = found.iter().find(|d| d.severity == Severity::Typesetting).unwrap();
        assert_eq!((overfull.file.as_deref(), overfull.line), (Some("chapters/intro.tex"), Some(20)));
    }

    #[test]
    fn joins_wrapped_lines() {
        // `(./aaa…a` fills the line; TeX carries on with `bc.tex`.
        let name = format!("{}bc.tex", "a".repeat(WRAP - 3));
        let log = format!("(./{}\nbc.tex\n! Oops.\nl.1 x\n", "a".repeat(WRAP - 3));
        let paths: HashSet<String> = [name.clone()].into_iter().collect();
        let found = parse(&log, &Files { paths: &paths, root: "/r" });
        assert_eq!(found[0].file, Some(name));
    }

    #[test]
    fn tells_files_from_other_parentheses() {
        assert!(looks_like_file("./main.tex"));
        assert!(looks_like_file("article.cls"));
        assert!(looks_like_file("/abs/x"));
        assert!(!looks_like_file("15.0pt"));
        assert!(!looks_like_file("hyperref"));
        assert!(!looks_like_file("e.g.,"));
    }
}
