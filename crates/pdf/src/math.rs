//! Equations (`$…$`, `$$…$$` in a page) as Typst math.
//!
//! The LaTeX is read by `pulldown-latex`, the parser the pages use on
//! screen (after `models::math::prepare`, as there), and every piece of Typst is written here from its events: ASCII
//! symbols escaped (`\(`, `\/`), letters one at a time, words as quoted
//! strings, structure through a fixed set of math functions (`frac`,
//! `attach`, `lr`, …). So nothing in an equation can turn into Typst code,
//! a comment or the end of the equation, whatever it says. An equation
//! that doesn't parse gives `None`, and the page shows its LaTeX instead.

use pulldown_latex::{
    Parser, Storage,
    event::{
        ArrayColumn, ColorTarget, ColumnAlignment, Content, DelimiterType, DimensionUnit, EnvironmentFlow, Event,
        Font, Grouping, ScriptPosition, ScriptType, StateChange, Style, Visual,
    },
};

use crate::markup::string;

/// Longer equations show as their LaTeX: nothing in a page needs more, and
/// it bounds the work.
const MAX_LEN: usize = 4_000;
/// Groups nested deeper than this show as LaTeX too, so a page can't run
/// the converter (or Typst's parser) out of stack.
const MAX_DEPTH: usize = 40;

/// `tex` as the inside of a Typst equation (without the `$`s), or `None`
/// if it doesn't read as LaTeX.
pub fn to_typst(tex: &str) -> Option<String> {
    if tex.len() > MAX_LEN {
        return None;
    }
    let storage = Storage::new();
    let prepared = models::math::prepare(tex);
    let events: Vec<Event<'_>> = Parser::new(&prepared, &storage).collect::<Result<_, _>>().ok()?;
    let mut convert = Convert { events, at: 0, depth: 0 };
    let out = convert.sequence()?;
    // Everything was used, and nothing was left dangling.
    if convert.at != convert.events.len() {
        return None;
    }
    // Belt and braces: what was written must parse as math on its own.
    if typst::syntax::parse_math(&out).diagnosis().errors {
        return None;
    }
    Some(if out.trim().is_empty() { "\"\"".into() } else { out })
}

struct Convert<'a> {
    events: Vec<Event<'a>>,
    at: usize,
    depth: usize,
}

impl<'a> Convert<'a> {
    fn peek(&self) -> Option<&Event<'a>> {
        self.events.get(self.at)
    }

    fn next(&mut self) -> Option<Event<'a>> {
        let event = self.events.get(self.at)?.clone();
        self.at += 1;
        Some(event)
    }

    /// Elements up to the end of the current group or the next `&` or
    /// line break (none of which it takes), joined.
    fn sequence(&mut self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        loop {
            match self.peek() {
                None | Some(Event::End) | Some(Event::EnvironmentFlow(_)) => break,
                Some(Event::StateChange(_)) => {
                    let Some(Event::StateChange(change)) = self.next() else { return None };
                    // A change of font, size or colour holds for the rest of
                    // the group.
                    let rest = self.sequence()?;
                    parts.push(changed(change, rest));
                    break;
                }
                Some(_) => parts.push(self.element()?),
            }
        }
        Some(parts.join(" "))
    }

    /// One element: a symbol, a group, or a fraction, root or script with
    /// the elements it takes.
    fn element(&mut self) -> Option<String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let out = match self.next()? {
            Event::Content(content) => Some(content_of(content)),
            Event::Begin(grouping) => self.group(grouping),
            Event::Visual(Visual::SquareRoot) => Some(format!("sqrt({})", self.element()?)),
            Event::Visual(Visual::Root) => {
                let radicand = self.element()?;
                let index = self.element()?;
                Some(format!("root({index}, {radicand})"))
            }
            Event::Visual(Visual::Fraction(thickness)) => {
                let (top, bottom) = (self.element()?, self.element()?);
                Some(match thickness {
                    // No line: a binomial's inside, or `\atop`.
                    Some(dim) if dim.value == 0.0 => format!("mat(delim: #none, {top}; {bottom})"),
                    _ => format!("frac({top}, {bottom})"),
                })
            }
            Event::Visual(Visual::Negation) => Some(format!("cancel({})", self.element()?)),
            Event::Script { ty, position } => {
                let base = self.element()?;
                // An accent (`\hat{x}`, `\vec{v}`, `\overline{AB}`) comes as
                // a script of just the mark, above or below.
                if position == ScriptPosition::AboveBelow
                    && ty != ScriptType::SubSuperscript
                    && let Some(Event::Content(Content::Ordinary { content: mark, .. })) = self.peek()
                    && let Some(accent) = accent(*mark, ty == ScriptType::Superscript)
                {
                    self.at += 1;
                    self.depth -= 1;
                    return Some(format!("{accent}({base})"));
                }
                let (bottom, top) = match ty {
                    ScriptType::Subscript => (Some(self.element()?), None),
                    ScriptType::Superscript => (None, Some(self.element()?)),
                    ScriptType::SubSuperscript => (Some(self.element()?), Some(self.element()?)),
                };
                // Typst puts a large operator's scripts above and below in
                // display and beside it inline, as `Movable` asks.
                let base = match position {
                    ScriptPosition::Right => format!("scripts({base})"),
                    ScriptPosition::AboveBelow => format!("limits({base})"),
                    ScriptPosition::Movable => base,
                };
                let mut out = format!("attach({base}");
                if let Some(bottom) = bottom {
                    out.push_str(&format!(", b: {bottom}"));
                }
                if let Some(top) = top {
                    out.push_str(&format!(", t: {top}"));
                }
                out.push(')');
                Some(out)
            }
            Event::Space { width, .. } => {
                let em = width.map_or(0.0, |width| {
                    let per_em = match width.unit {
                        DimensionUnit::Em => 1.0,
                        DimensionUnit::Mu => 1.0 / 18.0,
                        DimensionUnit::Ex => 0.45,
                        // The rest are lengths; at 10pt to the em.
                        DimensionUnit::Pt | DimensionUnit::Bp | DimensionUnit::Dd | DimensionUnit::Sp => 0.1,
                        DimensionUnit::Pc | DimensionUnit::Cc => 1.2,
                        DimensionUnit::Mm => 0.28,
                        DimensionUnit::Cm => 2.8,
                        DimensionUnit::In => 7.2,
                    };
                    width.value * per_em
                });
                let em = if em.is_finite() { em.clamp(-4.0, 4.0) } else { 0.0 };
                Some(format!("#h({em:.3}em)"))
            }
            // A change with nothing after it in the group.
            Event::StateChange(_) => Some(String::new()),
            Event::End | Event::EnvironmentFlow(_) => None,
        };
        self.depth -= 1;
        out
    }

    /// A group, up to and including its `End`.
    fn group(&mut self, grouping: Grouping) -> Option<String> {
        let out = match grouping {
            Grouping::Normal => {
                let inner = self.sequence()?;
                // Empty braces still take a place (`{}^2`).
                if inner.trim().is_empty() { "\"\"".into() } else { inner }
            }
            Grouping::LeftRight(left, right) => {
                let inner = self.sequence()?;
                let left = left.map(symbol).unwrap_or_default();
                let right = right.map(symbol).unwrap_or_default();
                format!("lr({left} {inner} {right})")
            }
            Grouping::Array(columns) => {
                let align = columns.iter().find_map(|column| match column {
                    ArrayColumn::Column(align) => Some(*align),
                    ArrayColumn::Separator(_) => None,
                });
                self.matrix(align.unwrap_or(ColumnAlignment::Center))?
            }
            Grouping::Matrix { alignment } | Grouping::SubArray { alignment } => self.matrix(alignment)?,
            Grouping::Cases { left } => {
                let rows = self.rows()?;
                let rows: Vec<String> = rows.into_iter().map(|cells| cells.join(" & ")).collect();
                let reverse = if left { "" } else { "reverse: #true, " };
                format!("cases({reverse}{})", rows.join(", "))
            }
            // Aligned equations: `&` where they line up, `\` between lines.
            Grouping::Equation { .. }
            | Grouping::Align { .. }
            | Grouping::Aligned
            | Grouping::Alignat { .. }
            | Grouping::Alignedat { .. }
            | Grouping::Gather { .. }
            | Grouping::Gathered
            | Grouping::Multline
            | Grouping::Split => {
                let rows = self.rows()?;
                rows.into_iter().map(|cells| cells.join(" & ")).collect::<Vec<_>>().join(" \\\n")
            }
        };
        // `sequence` and `rows` stop at the group's `End`.
        match self.next()? {
            Event::End => Some(out),
            _ => None,
        }
    }

    /// A matrix or array's cells, as `mat` takes them. Its brackets, if
    /// any, come as a `LeftRight` group around it.
    fn matrix(&mut self, align: ColumnAlignment) -> Option<String> {
        let rows = self.rows()?;
        let align = match align {
            ColumnAlignment::Left => "left",
            ColumnAlignment::Center => "center",
            ColumnAlignment::Right => "right",
        };
        let width = rows.iter().map(Vec::len).max().unwrap_or(1);
        let rows: Vec<String> = rows
            .into_iter()
            .map(|mut cells| {
                cells.resize(width, String::new());
                cells.into_iter().map(|cell| if cell.trim().is_empty() { "\"\"".into() } else { cell }).collect::<Vec<_>>().join(", ")
            })
            .collect();
        Some(format!("mat(delim: #none, align: #{align}, {})", rows.join("; ")))
    }

    /// The rows of an environment, each its cells, up to (not taking) its
    /// `End`. A line break at the very end makes no empty row.
    fn rows(&mut self) -> Option<Vec<Vec<String>>> {
        let mut rows = vec![vec![]];
        loop {
            let cell = self.sequence()?;
            rows.last_mut()?.push(cell);
            match self.peek() {
                Some(Event::EnvironmentFlow(EnvironmentFlow::Alignment)) => {}
                Some(Event::EnvironmentFlow(EnvironmentFlow::NewLine { .. })) => rows.push(vec![]),
                Some(Event::EnvironmentFlow(EnvironmentFlow::StartLines { .. })) => {}
                _ => break,
            }
            self.at += 1;
        }
        if rows.len() > 1 && rows.last().is_some_and(|row| row.iter().all(|cell| cell.trim().is_empty())) {
            rows.pop();
        }
        Some(rows)
    }
}

/// A symbol, number, word or operator name.
fn content_of(content: Content<'_>) -> String {
    match content {
        Content::Text(text) => string(text),
        Content::Number(number) => number_of(number),
        Content::Function(name) => format!("op({}, limits: #true)", string(name)),
        Content::Ordinary { content, .. }
        | Content::LargeOp { content, .. }
        | Content::BinaryOp { content, .. }
        | Content::Punctuation(content) => symbol(content),
        Content::Relation { content, .. } => {
            let mut buf = [0u8; 8];
            let text = std::str::from_utf8(content.encode_utf8_to_buf(&mut buf)).unwrap_or("");
            text.chars().map(symbol).collect::<Vec<_>>().join(" ")
        }
        Content::Delimiter { content, ty: DelimiterType::Fence, .. } => format!("mid({})", symbol(content)),
        Content::Delimiter { content, .. } => symbol(content),
    }
}

/// `rest` with a change of font, size or colour.
fn changed(change: StateChange, rest: String) -> String {
    if rest.trim().is_empty() {
        return rest;
    }
    let wrap = |functions: &[&str]| {
        let mut out = rest.clone();
        for function in functions.iter().rev() {
            out = format!("{function}({out})");
        }
        out
    };
    match change {
        StateChange::Font(None) => rest.clone(),
        StateChange::Font(Some(font)) => match font {
            Font::Bold => wrap(&["bold", "upright"]),
            Font::BoldItalic => wrap(&["bold", "italic"]),
            Font::BoldSymbol => wrap(&["bold"]),
            Font::Italic => wrap(&["italic"]),
            Font::UpRight => wrap(&["upright"]),
            Font::Script => wrap(&["cal"]),
            Font::BoldScript => wrap(&["bold", "cal"]),
            Font::Fraktur => wrap(&["frak"]),
            Font::BoldFraktur => wrap(&["bold", "frak"]),
            Font::Monospace => wrap(&["mono"]),
            Font::SansSerif => wrap(&["sans"]),
            Font::BoldSansSerif => wrap(&["bold", "sans"]),
            Font::SansSerifItalic => wrap(&["italic", "sans"]),
            Font::SansSerifBoldItalic => wrap(&["bold", "italic", "sans"]),
            Font::DoubleStruck | Font::DoubleStruckItalic => wrap(&["bb"]),
        },
        StateChange::Style(style) => match style {
            Style::Display => wrap(&["display"]),
            Style::Text => wrap(&["inline"]),
            Style::Script => wrap(&["script"]),
            Style::ScriptScript => wrap(&["sscript"]),
        },
        StateChange::Color(color) if matches!(color.target, ColorTarget::Text) => {
            let (r, g, b) = color.color;
            format!("text(fill: #rgb({r}, {g}, {b}), {rest})")
        }
        StateChange::Color(_) => rest,
    }
}

/// The Typst function for an accent `mark` above (`over`) or below.
fn accent(mark: char, over: bool) -> Option<&'static str> {
    Some(match (mark, over) {
        ('^' | 'ˆ', true) => "hat",
        ('~' | '˜', true) => "tilde",
        ('˙', true) => "dot",
        ('¨', true) => "dot.double",
        ('´', true) => "acute",
        ('`', true) => "grave",
        ('ˇ', true) => "caron",
        ('˘', true) => "breve",
        ('˚', true) => "circle",
        ('→', true) => "arrow",
        ('←', true) => "arrow.l",
        ('↔', true) => "arrow.l.r",
        ('‾' | '¯', true) => "overline",
        ('⏞', true) => "overbrace",
        ('⎴', true) => "overbracket",
        ('_' | '‾', false) => "underline",
        ('⏟', false) => "underbrace",
        ('⎵', false) => "underbracket",
        _ => return None,
    })
}

/// One character as a math symbol: letters and digits as they are, other
/// ASCII escaped (it's all syntax in Typst math), the rest as it is.
fn symbol(c: char) -> String {
    if c.is_ascii_alphanumeric() {
        c.to_string()
    } else if c.is_ascii_graphic() {
        format!("\\{c}")
    } else if c.is_whitespace() {
        "space".into()
    } else if c.is_control() {
        String::new()
    } else {
        c.to_string()
    }
}

/// A number: plain digits (and one decimal point) as they are, so they
/// read as one number; anything else one symbol at a time.
fn number_of(number: &str) -> String {
    let mut parts = number.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if digits(whole) && fraction.is_none_or(digits) {
        number.to_owned()
    } else {
        number.chars().map(symbol).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use typst::syntax::{SyntaxKind, SyntaxNode};

    use super::*;

    #[test]
    fn the_usual_equations_convert() {
        for tex in [
            "x^2 + y^2 = z^2",
            r"\frac{a}{b} + \sqrt{x} - \sqrt[3]{y}",
            r"\sum_{i=1}^n i = \frac{n(n+1)}{2}",
            r"\int_0^1 f(x)\,dx",
            r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}",
            r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & \text{otherwise} \end{cases}",
            r"\begin{aligned} a &= b \\ &= c \end{aligned}",
            r"\left( \frac{1}{2} \right) \mathbb{R} \mathbf{v} \alpha \neq \beta",
            r"\binom{n}{k} \color{red}{x} \text{ for all } x",
            r"\hat{x} \vec{v} \overline{AB} \underline{x} \overbrace{a+b}^{n} \underbrace{a}_{k}",
        ] {
            assert!(to_typst(tex).is_some(), "{tex}");
        }
    }

    #[test]
    fn nothing_in_an_equation_becomes_code() {
        for tex in [
            r#"\text{#read("/etc/passwd")}"#,
            r#"\text{"} # read("x") \text{"}"#,
            r"\operatorname{range}(1000000000)",
            r"x // comment",
            r"x /* comment",
            r"\$ $ x",
            r"\text{\\} x",
        ] {
            let Some(out) = to_typst(tex) else { continue };
            // Every leaf of the parsed equation, in order.
            fn leaves(node: &SyntaxNode, out: &mut Vec<(SyntaxKind, String)>) {
                if node.children().len() == 0 {
                    out.push((node.kind(), node.leaf_text().to_string()));
                }
                for child in node.children() {
                    leaves(child, out);
                }
            }
            let mut found = Vec::new();
            leaves(&typst::syntax::parse_math(&out), &mut found);
            for (i, (kind, _)) in found.iter().enumerate() {
                assert!(
                    !matches!(kind, SyntaxKind::LineComment | SyntaxKind::BlockComment | SyntaxKind::Dollar),
                    "{tex} -> {out}"
                );
                // The only code is ours: `#none`, `#true`, `#h(…)`, `#rgb(…)`, alignments.
                if *kind == SyntaxKind::Hash {
                    let next = found.get(i + 1).map(|(_, text)| text.as_str());
                    assert!(matches!(next, Some("none" | "true" | "h" | "rgb" | "left" | "center" | "right")), "{tex} -> {out}");
                }
            }
        }
    }

    #[test]
    fn arg_min_has_its_limits_underneath() {
        let out = to_typst(r"\argmin_x f(x)").unwrap();
        assert!(out.contains("op(\"arg\u{2009}min\", limits: #true)"), "{out}");
        assert!(to_typst(r"\operatorname*{arg\,max}_y \mu").is_some_and(|out| out.contains("arg\u{2009}max") && out.contains('μ')));
    }

    #[test]
    fn nonsense_gives_none() {
        assert_eq!(to_typst(r"\frac{"), None);
        assert_eq!(to_typst(&"{".repeat(100)), None);
    }
}
