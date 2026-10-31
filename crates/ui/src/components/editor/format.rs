//! Markdown formatting applied to a block's text: what the editor's menus
//! and shortcuts do (bold, a heading, a list, an equation…). Each is a
//! toggle where that makes sense: applying it again takes it off.
//!
//! Offsets are bytes on character boundaries; the browser counts UTF-16
//! units, so they're converted at the edge (`utf16_to_byte`).

/// A formatting command, on the selection or the lines it touches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    H1,
    H2,
    H3,
    Bold,
    Italic,
    Strike,
    Bullets,
    Numbered,
    Checklist,
    Quote,
    Code,
    Link,
    Equation,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::H1 => "Heading 1",
            Format::H2 => "Heading 2",
            Format::H3 => "Heading 3",
            Format::Bold => "Bold",
            Format::Italic => "Italic",
            Format::Strike => "Strikethrough",
            Format::Bullets => "Bulleted list",
            Format::Numbered => "Numbered list",
            Format::Checklist => "To-do list",
            Format::Quote => "Quote",
            Format::Code => "Code",
            Format::Link => "Link",
            Format::Equation => "Equation",
        }
    }

    /// Its keyboard shortcut, if it has one.
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            Format::Bold => Some("Ctrl+B"),
            Format::Italic => Some("Ctrl+I"),
            Format::Link => Some("Ctrl+K"),
            Format::Equation => Some("Ctrl+E"),
            _ => None,
        }
    }

    /// The format a shortcut letter stands for (`b` for bold…).
    pub fn from_shortcut(letter: &str) -> Option<Format> {
        match letter {
            "b" => Some(Format::Bold),
            "i" => Some(Format::Italic),
            "k" => Some(Format::Link),
            "e" => Some(Format::Equation),
            _ => None,
        }
    }
}

/// A change to the body: `start..end` (byte offsets) becomes `insert`, and
/// then `select` (byte offsets in the new text) is selected.
#[derive(Debug, PartialEq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub insert: String,
    pub select: (usize, usize),
}

#[cfg(test)]
impl Edit {
    pub fn apply(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.start], self.insert, &text[self.end..])
    }
}

/// What a format does to `text` with `start..end` selected (byte
/// offsets on character boundaries). Each one is a toggle: pressing it
/// again takes the formatting off.
pub fn format_edit(text: &str, start: usize, end: usize, format: Format) -> Edit {
    let end = end.min(text.len());
    let start = start.min(end);
    match format {
        Format::H1 => line_edit(text, start, end, LineKind::Heading(1)),
        Format::H2 => line_edit(text, start, end, LineKind::Heading(2)),
        Format::H3 => line_edit(text, start, end, LineKind::Heading(3)),
        Format::Bullets => line_edit(text, start, end, LineKind::Bullet),
        Format::Numbered => line_edit(text, start, end, LineKind::Numbered),
        Format::Checklist => line_edit(text, start, end, LineKind::Task),
        Format::Quote => line_edit(text, start, end, LineKind::Quote),
        Format::Bold => wrap_edit(text, start, end, "**"),
        Format::Italic => wrap_edit(text, start, end, "_"),
        Format::Strike => wrap_edit(text, start, end, "~~"),
        Format::Equation => wrap_edit(text, start, end, "$"),
        Format::Code if text[start..end].contains('\n') => fence_edit(text, start, end),
        Format::Code => wrap_edit(text, start, end, "`"),
        Format::Link => link_edit(text, start, end),
    }
}

/// Puts `mark` either side of the selection (or takes it off, if it's
/// there already). Spaces at the selection's ends stay outside, since
/// `** bold**` isn't bold.
fn wrap_edit(text: &str, start: usize, end: usize, mark: &str) -> Edit {
    let m = mark.len();
    let selected = &text[start..end];
    if text[..start].ends_with(mark) && text[end..].starts_with(mark) {
        return Edit { start: start - m, end: end + m, insert: selected.to_owned(), select: (start - m, end - m) };
    }
    if selected.len() >= 2 * m && selected.starts_with(mark) && selected.ends_with(mark) {
        let inner = &selected[m..selected.len() - m];
        return Edit { start, end, insert: inner.to_owned(), select: (start, start + inner.len()) };
    }
    let core = selected.trim();
    if core.is_empty() {
        let at = end;
        return Edit { start: at, end: at, insert: format!("{mark}{mark}"), select: (at + m, at + m) };
    }
    let s = start + (selected.len() - selected.trim_start().len());
    let e = s + core.len();
    Edit { start: s, end: e, insert: format!("{mark}{core}{mark}"), select: (s + m, s + m + core.len()) }
}

/// A link: the selection becomes its text, with the address selected to
/// type over; a selected address becomes the address instead.
fn link_edit(text: &str, start: usize, end: usize) -> Edit {
    let selected = &text[start..end];
    let core = selected.trim();
    let (s, e) = match core.is_empty() {
        true => (end, end),
        false => {
            let s = start + (selected.len() - selected.trim_start().len());
            (s, s + core.len())
        }
    };
    if core.starts_with("http://") || core.starts_with("https://") {
        let insert = format!("[link text]({core})");
        return Edit { start: s, end: e, insert, select: (s + 1, s + 1 + "link text".len()) };
    }
    let label = if core.is_empty() { "link text" } else { core };
    let insert = format!("[{label}](https://)");
    let url_at = s + 1 + label.len() + 2;
    match core.is_empty() {
        true => Edit { start: s, end: e, insert, select: (s + 1, s + 1 + label.len()) },
        false => Edit { start: s, end: e, insert, select: (url_at, url_at + "https://".len()) },
    }
}

/// The whole lines the selection touches: `start..end` of the text.
pub fn line_span(text: &str, start: usize, end: usize) -> (usize, usize) {
    // A selection ending just after a line break doesn't take in the next
    // line.
    let end = if end > start && text[..end].ends_with('\n') { end - 1 } else { end };
    let from = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let to = text[end..].find('\n').map_or(text.len(), |i| end + i);
    (from, to.max(from))
}

/// A fenced code block around the lines selected, or not, if they're one
/// already.
fn fence_edit(text: &str, start: usize, end: usize) -> Edit {
    let (from, to) = line_span(text, start, end);
    let block = &text[from..to];
    let lines: Vec<&str> = block.split('\n').collect();
    if lines.len() >= 2 && lines[0].trim_start().starts_with("```") && lines[lines.len() - 1].trim() == "```" {
        let inner = lines[1..lines.len() - 1].join("\n");
        let len = inner.len();
        return Edit { start: from, end: to, insert: inner, select: (from, from + len) };
    }
    let insert = format!("```\n{block}\n```");
    Edit { start: from, end: to, insert, select: (from + 4, from + 4 + block.len()) }
}

/// What a line-level format puts at the start of each line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineKind {
    Heading(usize),
    Bullet,
    Numbered,
    Task,
    Quote,
}

impl LineKind {
    pub fn prefix(self) -> String {
        match self {
            LineKind::Heading(level) => format!("{} ", "#".repeat(level)),
            LineKind::Bullet => "- ".to_owned(),
            LineKind::Numbered => "1. ".to_owned(),
            LineKind::Task => "- [ ] ".to_owned(),
            LineKind::Quote => "> ".to_owned(),
        }
    }

    /// How much of `line` (after its indent) is this kind's prefix, if it
    /// has it.
    fn found(self, line: &str) -> Option<usize> {
        match self {
            LineKind::Heading(level) => {
                let hashes = line.len() - line.trim_start_matches('#').len();
                (hashes == level && line[hashes..].starts_with(' ')).then_some(level + 1)
            }
            LineKind::Bullet if task_prefix(line).is_some() => None,
            LineKind::Bullet => bullet_prefix(line),
            LineKind::Numbered => numbered_prefix(line),
            LineKind::Task => task_prefix(line),
            LineKind::Quote => line.starts_with("> ").then_some(2).or(line.starts_with('>').then_some(1)),
        }
    }

    /// The prefix another kind has that this one replaces (a heading's
    /// level, a bullet turning into a task or back), so they don't stack.
    fn replaces(self, line: &str) -> usize {
        match self {
            LineKind::Heading(_) => {
                let hashes = line.len() - line.trim_start_matches('#').len();
                if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') { hashes + 1 } else { 0 }
            }
            LineKind::Bullet | LineKind::Numbered | LineKind::Task => list_prefix(line).unwrap_or(0),
            LineKind::Quote => 0,
        }
    }
}

/// Any list item's marker: a bullet, a task's or a number's.
pub fn list_prefix(line: &str) -> Option<usize> {
    task_prefix(line).or(bullet_prefix(line)).or(numbered_prefix(line))
}

/// `12. ` or `3) `.
pub fn numbered_prefix(line: &str) -> Option<usize> {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = &line[digits..];
    ((1..=9).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") "))).then_some(digits + 2)
}

pub fn bullet_prefix(line: &str) -> Option<usize> {
    (line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ")).then_some(2)
}

pub fn task_prefix(line: &str) -> Option<usize> {
    let rest = line.get(2..)?;
    let bullet = bullet_prefix(line).is_some();
    (bullet && (rest.starts_with("[ ] ") || rest.starts_with("[x] ") || rest.starts_with("[X] "))).then_some(6)
}

/// Adds `kind`'s prefix to each line the selection touches, or, if they
/// all have it already, takes it off. Blank lines in a multi-line
/// selection are left alone. The selection moves with the text.
pub fn line_edit(text: &str, start: usize, end: usize, kind: LineKind) -> Edit {
    let (from, to) = line_span(text, start, end);
    let lines: Vec<&str> = text[from..to].split('\n').collect();
    let single = lines.len() == 1;
    let touched = |line: &str| single || !line.trim().is_empty();
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let all_have = lines.iter().filter(|line| touched(line)).all(|line| kind.found(&line[indent(line)..]).is_some());

    // Per line: where it starts (old and new), its indent, and how many
    // bytes of prefix went for how many came.
    let mut changes = Vec::with_capacity(lines.len());
    let mut insert = String::with_capacity(to - from + lines.len() * 6);
    let mut old_at = from;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            insert.push('\n');
        }
        let ind = indent(line);
        let rest = &line[ind..];
        let (removed, added) = match (touched(line), all_have) {
            (false, _) => (0, String::new()),
            (true, true) => (kind.found(rest).unwrap_or(0), String::new()),
            (true, false) => (kind.replaces(rest), kind.prefix()),
        };
        changes.push((old_at, line.len(), from + insert.len(), ind, removed, added.len()));
        insert.push_str(&line[..ind]);
        insert.push_str(&added);
        insert.push_str(&rest[removed..]);
        old_at += line.len() + 1;
    }

    // Where a position ends up. At the very start of a line's text, a
    // cursor goes after a new prefix, while a selection's start stays put.
    let map = |pos: usize, after_prefix: bool| {
        let &(old, _, new, ind, removed, added) = changes
            .iter()
            .find(|(old, len, ..)| pos >= *old && pos <= old + len)
            .unwrap_or(&changes[changes.len() - 1]);
        let rel = pos - old;
        let moved = if rel < ind || (rel == ind && !after_prefix) {
            rel
        } else if rel <= ind + removed {
            ind + added
        } else {
            rel - removed + added
        };
        new + moved
    };
    let select = match start == end {
        true => (map(start, true), map(start, true)),
        false => (map(start, false), map(end, true)),
    };
    Edit { start: from, end: to, select, insert }
}

/// A JS (UTF-16) offset into `text` as a byte offset.
pub fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut counted = 0;
    for (i, c) in text.char_indices() {
        if counted >= units {
            return i;
        }
        counted += c.len_utf16();
    }
    text.len()
}

/// A byte offset into `text` as a JS (UTF-16) one.
pub fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text.get(..byte).map_or_else(|| text.encode_utf16().count(), |head| head.encode_utf16().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a button on `marked`, where `[` and `]` mark the selection (or
    /// `|` the cursor), and returns the result marked the same way.
    fn run(marked: &str, format: Format) -> String {
        let (text, start, end) = unmark(marked);
        let edit = format_edit(&text, start, end, format);
        let out = edit.apply(&text);
        let (a, b) = edit.select;
        if a == b { format!("{}|{}", &out[..a], &out[a..]) } else { format!("{}[{}]{}", &out[..a], &out[a..b], &out[b..]) }
    }

    fn unmark(marked: &str) -> (String, usize, usize) {
        if let Some(at) = marked.find('|') {
            return (marked.replacen('|', "", 1), at, at);
        }
        let start = marked.find('[').unwrap();
        let end = marked.find(']').unwrap() - 1;
        (marked.replacen('[', "", 1).replacen(']', "", 1), start, end)
    }

    #[test]
    fn bold_wraps_and_unwraps() {
        assert_eq!(run("a [word] b", Format::Bold), "a **[word]** b");
        assert_eq!(run("a **[word]** b", Format::Bold), "a [word] b");
        assert_eq!(run("a [**word**] b", Format::Bold), "a [word] b");
        assert_eq!(run("a[ word ]b", Format::Bold), "a **[word]** b");
        assert_eq!(run("a |b", Format::Bold), "a **|**b");
    }

    #[test]
    fn italic_and_inline_code_wrap() {
        assert_eq!(run("[x]", Format::Italic), "_[x]_");
        assert_eq!(run("run [cargo test]", Format::Code), "run `[cargo test]`");
        assert_eq!(run("|", Format::Code), "`|`");
    }

    #[test]
    fn code_over_lines_is_a_fenced_block() {
        assert_eq!(run("[a\nb]", Format::Code), "```\n[a\nb]\n```");
        assert_eq!(run("[```\na\nb\n```]", Format::Code), "[a\nb]");
    }

    #[test]
    fn headings_toggle_and_replace_each_other() {
        assert_eq!(run("Ti|tle", Format::H1), "# Ti|tle");
        assert_eq!(run("# Ti|tle", Format::H1), "Ti|tle");
        assert_eq!(run("# Ti|tle", Format::H2), "## Ti|tle");
        assert_eq!(run("|", Format::H2), "## |");
        assert_eq!(run("one\nt|wo\nthree", Format::H1), "one\n# t|wo\nthree");
    }

    #[test]
    fn lists_cover_every_line_selected() {
        assert_eq!(run("[a\nb]", Format::Bullets), "[- a\n- b]");
        assert_eq!(run("[- a\n- b]", Format::Bullets), "[a\nb]");
        assert_eq!(run("[a\n\nb]", Format::Bullets), "[- a\n\n- b]");
        assert_eq!(run("[- a\nb]", Format::Bullets), "[- a\n- b]");
        assert_eq!(run("  in|dented", Format::Bullets), "  - in|dented");
    }

    #[test]
    fn checklists_turn_bullets_into_tasks_and_back() {
        assert_eq!(run("- bu|y milk", Format::Checklist), "- [ ] bu|y milk");
        assert_eq!(run("- [x] bu|y milk", Format::Checklist), "bu|y milk");
        assert_eq!(run("- [ ] bu|y milk", Format::Bullets), "- bu|y milk");
        assert_eq!(run("|", Format::Checklist), "- [ ] |");
    }

    #[test]
    fn quotes_toggle() {
        assert_eq!(run("[said]", Format::Quote), "[> said]");
        assert_eq!(run("> sa|id", Format::Quote), "sa|id");
        // The cursor in the removed prefix lands at the line's start.
        assert_eq!(run(">| said", Format::Quote), "|said");
    }

    #[test]
    fn a_selection_ending_at_a_line_break_skips_the_next_line() {
        assert_eq!(run("[a\n]b", Format::Quote), "[> a\n]b");
    }

    #[test]
    fn links_select_what_to_type_next() {
        assert_eq!(run("see [docs] now", Format::Link), "see [docs]([https://]) now");
        assert_eq!(run("|", Format::Link), "[[link text]](https://)");
        assert_eq!(run("[https://x.dev]", Format::Link), "[[link text]](https://x.dev)");
    }

    #[test]
    fn offsets_convert_between_js_and_rust() {
        let text = "é😀a";
        // é is 1 UTF-16 unit and 2 bytes; 😀 is 2 units and 4 bytes.
        assert_eq!(utf16_to_byte(text, 0), 0);
        assert_eq!(utf16_to_byte(text, 1), 2);
        assert_eq!(utf16_to_byte(text, 3), 6);
        assert_eq!(utf16_to_byte(text, 4), 7);
        assert_eq!(utf16_to_byte(text, 99), 7);
        assert_eq!(byte_to_utf16(text, 6), 3);
        assert_eq!(byte_to_utf16(text, 7), 4);
    }

    #[test]
    fn non_ascii_text_formats_on_boundaries() {
        assert_eq!(run("é [😀] a", Format::Bold), "é **[😀]** a");
        assert_eq!(run("é|😀", Format::H1), "# é|😀");
    }

    #[test]
    fn the_newer_formats() {
        assert_eq!(run("[gone]", Format::Strike), "~~[gone]~~");
        assert_eq!(run(r"area [\pi r^2]", Format::Equation), r"area $[\pi r^2]$");
        assert_eq!(run("Ti|tle", Format::H3), "### Ti|tle");
        assert_eq!(run("[a\nb]", Format::Numbered), "[1. a\n1. b]");
        assert_eq!(run("1. on|e", Format::Numbered), "on|e");
        // A bullet becomes a number, not both.
        assert_eq!(run("- on|e", Format::Numbered), "1. on|e");
        assert_eq!(run("12) on|e", Format::Bullets), "- on|e");
    }
}
