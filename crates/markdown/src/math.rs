//! Equations in Markdown (`$…$` inline, `$$…$$` on their own), as MathML,
//! which browsers lay out themselves: no script or web font needed, and it
//! renders the same on the server and in the browser.
//!
//! `pulldown-latex` does the LaTeX (after `models::math::prepare`, which
//! fills in a few commands it lacks), but it isn't built for text from
//! strangers: some input comes out as raw markup (`\operatorname{<img …>}`
//! does). So what it writes is rebuilt here from a short list of MathML
//! elements and attributes (`clean`), with everything else turned into
//! text. An equation that doesn't parse shows as its LaTeX, marked.
//!
//! That's what the server sends and what shows first. In the browser,
//! KaTeX then sets each equation again from its LaTeX (`to_html` keeps it
//! beside the MathML; `crates/ui/js/src/markdown/math.js`), as Notion
//! does: its layout is tighter than the browsers' MathML, and it knows
//! more LaTeX. Where KaTeX can't read one either, the MathML stays.

use pulldown_latex::{Parser, RenderConfig, Storage, config::DisplayMode, mathml::push_mathml};

use models::web::html_escape;

/// `tex` for a page: its MathML (`to_mathml`), in a `span.md-math` that
/// carries the LaTeX for KaTeX to set again in the browser (`md-math-block`
/// for one on its own).
pub fn to_html(tex: &str, display: bool) -> String {
    let class = if display { "md-math md-math-block" } else { "md-math" };
    format!(r#"<span class="{class}" data-tex="{}">{}</span>"#, html_escape(tex), to_mathml(tex, display))
}

/// `tex` as MathML, inline or as a block of its own (`display`).
pub fn to_mathml(tex: &str, display: bool) -> String {
    let storage = Storage::new();
    let prepared = models::math::prepare(tex);
    let parser = Parser::new(&prepared, &storage);
    let config = RenderConfig {
        display_mode: if display { DisplayMode::Block } else { DisplayMode::Inline },
        ..Default::default()
    };
    let mut raw = String::new();
    if push_mathml(&mut raw, parser, config).is_ok() && !raw.contains("<merror") {
        // `\ ` comes out escaped twice.
        return clean(&raw.replace("&amp;nbsp;", "&#160;"));
    }
    let class = if display { "math-error math-error-block" } else { "math-error" };
    format!(r#"<code class="{class}" title="This equation doesn't read as LaTeX">{}</code>"#, html_escape(tex))
}

/// The MathML elements kept; any other tag becomes text.
const ELEMENTS: &[&str] = &[
    "math",
    "mi",
    "mn",
    "mo",
    "ms",
    "mtext",
    "mspace",
    "mrow",
    "mfrac",
    "msqrt",
    "mroot",
    "mstyle",
    "mpadded",
    "mphantom",
    "msub",
    "msup",
    "msubsup",
    "munder",
    "mover",
    "munderover",
    "mmultiscripts",
    "mprescripts",
    "none",
    "mtable",
    "mtr",
    "mtd",
    "mlabeledtr",
    "menclose",
    "semantics",
    "annotation",
];

/// The attributes kept, besides `class` and `style` (see `keep`).
const ATTRIBUTES: &[&str] = &[
    "display",
    "mathvariant",
    "stretchy",
    "symmetric",
    "movablelimits",
    "largeop",
    "fence",
    "separator",
    "form",
    "accent",
    "accentunder",
    "lspace",
    "rspace",
    "minsize",
    "maxsize",
    "width",
    "height",
    "depth",
    "voffset",
    "linethickness",
    "displaystyle",
    "scriptlevel",
    "columnalign",
    "rowalign",
    "columnspacing",
    "rowspacing",
    "columnlines",
    "rowlines",
    "frame",
    "framespacing",
    "notation",
    "columnspan",
    "rowspan",
    "mathsize",
];

/// `raw` rebuilt from what's allowed: kept tags are written out afresh,
/// and every other `<`, `>` and `&` is text.
fn clean(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find(['<', '>', '&']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let taken = match rest.as_bytes()[0] {
            b'<' => tag(rest).map(|(tag, len)| {
                out.push_str(&tag);
                len
            }),
            b'&' => entity(rest).inspect(|&len| out.push_str(&rest[..len])),
            _ => None,
        };
        match taken {
            Some(len) => rest = &rest[len..],
            None => {
                out.push_str(match rest.as_bytes()[0] {
                    b'<' => "&lt;",
                    b'>' => "&gt;",
                    _ => "&amp;",
                });
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A tag at the start of `s`, if it's one that's kept: written out again
/// with only the attributes kept, and how much of `s` it took.
fn tag(s: &str) -> Option<(String, usize)> {
    let closing = s[1..].starts_with('/');
    let name_at = if closing { 2 } else { 1 };
    let name_len = s[name_at..].find(|c: char| !c.is_ascii_lowercase()).unwrap_or(s.len() - name_at);
    let name = &s[name_at..name_at + name_len];
    if !ELEMENTS.contains(&name) {
        return None;
    }
    let mut at = name_at + name_len;
    if closing {
        let end = at + s[at..].find(|c: char| c != ' ')?;
        return s[end..].starts_with('>').then(|| (format!("</{name}>"), end + 1));
    }
    let mut out = format!("<{name}");
    loop {
        at += s[at..].find(|c: char| c != ' ')?;
        let here = &s[at..];
        if here.starts_with("/>") {
            out.push_str(" />");
            return Some((out, at + 2));
        }
        if here.starts_with('>') {
            out.push('>');
            return Some((out, at + 1));
        }
        let attr_len = here.find(|c: char| !(c.is_ascii_lowercase() || c == '-'))?;
        let attr = &here[..attr_len];
        let value_at = attr_len + 2;
        if attr.is_empty() || !here[attr_len..].starts_with("=\"") {
            return None;
        }
        let value_len = here[value_at..].find('"')?;
        let value = &here[value_at..value_at + value_len];
        if value.contains(['<', '>']) {
            return None;
        }
        if keep(attr, value) {
            out.push_str(&format!(r#" {attr}="{value}""#));
        }
        at += value_at + value_len + 1;
    }
}

/// Whether to keep an attribute: the ones listed, with plain values;
/// `class` only for pulldown-latex's own layout classes (styled in
/// `markdown.css`); `style` only for colours.
fn keep(attr: &str, value: &str) -> bool {
    let plain = |value: &str| value.chars().all(|c| c.is_ascii_alphanumeric() || " .-%#".contains(c));
    match attr {
        "class" => value.split(' ').all(|class| {
            (class.starts_with("menv-") || class.starts_with("cell-") || class.starts_with("mop-") || class == "small")
                && plain(class)
        }),
        "style" => value.split(';').map(str::trim).filter(|decl| !decl.is_empty()).all(colour),
        _ => ATTRIBUTES.contains(&attr) && plain(value),
    }
}

/// `color: rgb(0 0 255)`, `background-color: #ff0000` and the like.
fn colour(decl: &str) -> bool {
    let Some((property, value)) = decl.split_once(':') else {
        return false;
    };
    let value = value.trim();
    let rgb = value
        .strip_prefix("rgb(")
        .and_then(|inner| inner.strip_suffix(')'))
        .is_some_and(|inner| inner.chars().all(|c| c.is_ascii_digit() || " .,%".contains(c)));
    let hex = value
        .strip_prefix('#')
        .is_some_and(|hex| (3..=8).contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit()));
    ["color", "background-color", "border-color"].contains(&property.trim()) && (rgb || hex)
}

/// A character reference at the start of `s` (`&amp;`, `&#160;`, `&#x3c;`),
/// and its length.
fn entity(s: &str) -> Option<usize> {
    let end = s.find(';')?;
    let body = &s[1..end];
    let ok = if let Some(hex) = body.strip_prefix("#x").or(body.strip_prefix("#X")) {
        (1..=6).contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else if let Some(dec) = body.strip_prefix('#') {
        (1..=7).contains(&dec.len()) && dec.chars().all(|c| c.is_ascii_digit())
    } else {
        (1..=31).contains(&body.len()) && body.chars().all(|c| c.is_ascii_alphanumeric())
    };
    ok.then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equations_come_out_as_mathml() {
        let out = to_mathml(r"\frac{a}{b} + \sqrt{x^2}", false);
        assert!(out.starts_with(r#"<math display="inline"><mfrac>"#), "{out}");
        assert!(out.contains("<msqrt>"));
        assert!(to_mathml("x", true).starts_with(r#"<math display="block">"#));
        // Matrices keep their layout class; spaces their width.
        let matrix = to_mathml(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \, x", false);
        assert!(matrix.contains(r#"<mtable class="menv-arraylike">"#), "{matrix}");
        assert!(matrix.contains(r#"<mspace width="0.16666667em" />"#), "{matrix}");
    }

    #[test]
    fn arg_min_has_its_limits_underneath() {
        let out = to_mathml(r"\argmin_x f(x)", true);
        assert!(out.contains("<munder><mi>arg\u{2009}min</mi><mi>x</mi></munder>"), "{out}");
        let out = to_mathml(r"\operatorname*{arg\,max}_y \mu", true);
        assert!(
            out.contains("<munder><mi>arg\u{2009}max</mi><mi>y</mi></munder>") && out.contains("<mi>μ</mi>"),
            "{out}"
        );
    }

    #[test]
    fn pages_keep_the_latex_for_katex() {
        let out = to_html(r#"a < b \text{"q"}"#, false);
        assert!(
            out.starts_with(
                r#"<span class="md-math" data-tex="a &lt; b \text{&quot;q&quot;}"><math display="inline">"#
            ),
            "{out}"
        );
        assert!(out.ends_with("</math></span>"), "{out}");
        assert!(
            to_html("x", true)
                .starts_with(r#"<span class="md-math md-math-block" data-tex="x"><math display="block">"#)
        );
        // One that doesn't parse here still goes, for KaTeX to try.
        assert!(to_html(r"\frac{a}{", false).contains(r#"data-tex="\frac{a}{"><code class="math-error""#));
    }

    #[test]
    fn comparisons_and_text_stay_text() {
        let out = to_mathml(r"x < y > z", false);
        assert!(out.contains("<mo>&lt;</mo>") && out.contains("<mo>&gt;</mo>"), "{out}");
        let out = to_mathml(r"\text{a & b}\ c", false);
        assert!(out.contains("&amp;") && out.contains("&#160;") && !out.contains("&amp;nbsp;"), "{out}");
    }

    #[test]
    fn markup_smuggled_in_is_text() {
        for tex in [
            r"\operatorname{<img src=x onerror=alert(1)>}",
            r"\text{<script>alert(1)</script>}",
            r"\operatorname{</mi><img src=x onerror=alert(1)><mi>}",
            r#"\operatorname{<mi onclick="alert(1)">}"#,
        ] {
            let out = to_mathml(tex, false);
            assert!(!out.contains("<img") && !out.contains("<script") && !out.contains("onclick="), "{tex} → {out}");
        }
    }

    #[test]
    fn only_colours_get_a_style() {
        assert!(to_mathml(r"\textcolor{blue}{x}", false).contains(r#"style="color: rgb(0 0 255)""#));
        assert!(!keep("style", "position: fixed; inset: 0"));
        assert!(!keep("style", "color: url(x)"));
        assert!(!keep("class", "button"));
        assert!(!keep("href", "javascript:alert(1)"));
        assert!(clean(r#"<mi onmouseover="x" mathvariant="normal">a</mi>"#) == r#"<mi mathvariant="normal">a</mi>"#);
    }

    #[test]
    fn bad_latex_shows_as_marked_code() {
        let out = to_mathml(r"\frac{a}{", false);
        assert_eq!(out, r#"<code class="math-error" title="This equation doesn't read as LaTeX">\frac{a}{</code>"#);
        assert!(
            to_mathml(r"\href{javascript:alert(1)}{x}", true)
                .starts_with(r#"<code class="math-error math-error-block""#)
        );
    }
}
