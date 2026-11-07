//! Equations (`$…$`, `$$…$$` in Markdown), shared by the pages
//! (`ui::components::markdown::math`) and the PDF service
//! (`ant_pdf::math`), which both read them with `pulldown-latex`.
//!
//! `pulldown-latex` doesn't know a few commands people use all the time,
//! and gets one letter wrong, so `prepare` rewrites those first into what
//! it does read:
//!
//! - `\argmin`, `\argmax`: operators with their limits underneath, as
//!   `\min` has (`\mathop{arg min}`, with a thin space, as LaTeX sets it).
//! - `\operatorname*{…}` and `\operatornamewithlimits{…}`: the same, for
//!   any name. Spaces in a name (`\,`, `\;`, `\ `, `~`) become real ones,
//!   since the name is shown as written (`\operatorname{arg\,min}` showed
//!   its backslash).
//! - `\mu`: Greek mu (`μ`), not the micro sign (`µ`), which isn't set in
//!   italic.
//!
//! `in_markdown` lists a page's equations, for the app to have LaTeX set
//! them for its PDF (`backend::equations`) and the service to find them
//! again.

use std::{borrow::Cow, collections::HashSet};

use pulldown_cmark::{Event, Parser};

/// A page's equations, each once, in order: the LaTeX, and whether it's on
/// a line of its own (`$$…$$`). Blank ones are left out.
pub fn in_markdown(body: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for event in Parser::new_ext(body, crate::wiki::MARKDOWN) {
        let (tex, display) = match event {
            Event::InlineMath(tex) => (tex, false),
            Event::DisplayMath(tex) => (tex, true),
            _ => continue,
        };
        if !tex.trim().is_empty() && seen.insert((tex.clone(), display)) {
            found.push((tex.into_string(), display));
        }
    }
    found
}

/// A thin space (U+2009), what `\,` is between the words of an operator.
const THIN: char = '\u{2009}';

/// `tex` with the commands above rewritten for `pulldown-latex`; the rest
/// as it was. Borrowed when there's nothing to rewrite.
pub fn prepare(tex: &str) -> Cow<'_, str> {
    // Every rewrite starts at a command one of these begins.
    if !["\\arg", "\\operatorname", "\\mu"].iter().any(|command| tex.contains(command)) {
        return Cow::Borrowed(tex);
    }
    let mut out = String::with_capacity(tex.len() + 16);
    let mut rest = tex;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let name_len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        if name_len == 0 {
            // `\\`, `\{`, `\,` and the like: kept whole, so an escaped
            // backslash can't start a command.
            let len = rest.chars().next().map_or(0, char::len_utf8);
            out.push('\\');
            out.push_str(&rest[..len]);
            rest = &rest[len..];
            continue;
        }
        let name = &rest[..name_len];
        let after = &rest[name_len..];
        match name {
            "argmin" | "argmax" => {
                out.push_str(&format!(r"\mathop{{arg{THIN}{}}}", &name[3..]));
                rest = after;
            }
            "mu" => {
                out.push('μ');
                rest = after;
            }
            "operatorname" | "operatornamewithlimits" => {
                let (limits, argument) = match after.trim_start().strip_prefix('*') {
                    Some(starred) if name == "operatorname" => (true, starred),
                    _ => (name == "operatornamewithlimits", after),
                };
                match operator_name(argument) {
                    Some((word, len)) => {
                        out.push_str(if limits { r"\mathop{" } else { r"\operatorname{" });
                        out.push_str(&word);
                        out.push('}');
                        rest = &argument[len..];
                    }
                    // Something it can't make plain: left for the parser,
                    // which says what's wrong.
                    None => {
                        out.push('\\');
                        out.push_str(name);
                        rest = after;
                    }
                }
            }
            _ => {
                out.push('\\');
                out.push_str(name);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The `{…}` at the start of `s` (after any spaces) as a plain operator
/// name, with LaTeX's spaces made real, and how much of `s` it took; `None`
/// if it isn't plain letters, digits, spaces and the like.
fn operator_name(s: &str) -> Option<(String, usize)> {
    let start = s.len() - s.trim_start().len();
    let body = s[start..].strip_prefix('{')?;
    let end = body.find('}')?;
    let raw = &body[..end];
    let mut word = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                ',' | ':' | ';' | ' ' => word.push(THIN),
                '!' => {}
                _ => return None,
            },
            '~' => word.push(' '),
            '{' => return None,
            c => word.push(c),
        }
    }
    let word = word.trim().to_string();
    (!word.is_empty()).then_some((word, start + 1 + end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arg_min_and_max_become_operators() {
        assert_eq!(prepare(r"\argmin_x f(x)"), "\\mathop{arg\u{2009}min}_x f(x)");
        assert_eq!(prepare(r"\argmax\limits_{x} f"), "\\mathop{arg\u{2009}max}\\limits_{x} f");
        // Other commands that start alike are theirs.
        assert_eq!(prepare(r"\arg z + \argminimum"), r"\arg z + \argminimum");
    }

    #[test]
    fn operator_names_get_plain() {
        assert_eq!(prepare(r"\operatorname*{arg\,min}_x"), "\\mathop{arg\u{2009}min}_x");
        assert_eq!(prepare(r"\operatorname {ess~sup} f"), r"\operatorname{ess sup} f");
        assert_eq!(prepare(r"\operatornamewithlimits{argmax}_y"), r"\mathop{argmax}_y");
        assert_eq!(prepare(r"\operatorname{tr}(A)"), r"\operatorname{tr}(A)");
        // What it can't make plain stays, for the parser to judge.
        assert_eq!(prepare(r"\operatorname*{\mathrm{x}}"), r"\operatorname*{\mathrm{x}}");
        assert_eq!(prepare(r"\operatorname*x"), r"\operatorname*x");
        assert_eq!(prepare(r"\operatorname{"), r"\operatorname{");
    }

    #[test]
    fn mu_is_greek() {
        assert_eq!(prepare(r"\mu + \mu_0 + \mathbf{\mu}"), "μ + μ_0 + \\mathbf{μ}");
        assert_eq!(prepare(r"\mul"), r"\mul");
    }

    #[test]
    fn a_pages_equations_each_once() {
        let body = "$a$ and $$b$$ and $a$, `$c$` and $$a$$\n\n$ $ | x |\n|---|\n| $d$ |";
        let found = in_markdown(body);
        assert_eq!(found, [("a".into(), false), ("b".into(), true), ("a".into(), true), ("d".into(), false)]);
    }

    #[test]
    fn the_rest_is_untouched() {
        assert!(matches!(prepare(r"\frac{a}{b}"), Cow::Borrowed(_)));
        // An escaped backslash doesn't start a command.
        assert_eq!(prepare(r"\\mu \\argmin"), r"\\mu \\argmin");
        assert_eq!(prepare(r"\text{é} \mu"), r"\text{é} μ");
        assert_eq!(prepare("\\"), "\\");
        assert_eq!(prepare("\\\u{e9}\\mu"), "\\\u{e9}μ");
    }
}
