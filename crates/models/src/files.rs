//! Files and pictures as text, wherever they're named for people: a
//! picture's alt text (`![photo.jpg](…)`), a chat file's size, a LaTeX
//! file's. Only the file's own name and, at most, its size: never the
//! folders it came from, the bucket it's kept in or its storage key.

/// File types a picture's name ends in, to spot a name in a description.
const PICTURE_TYPES: &[&str] =
    &["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "heic", "heif", "bmp", "tif", "tiff", "ico"];

/// Alt text is cut to this many characters.
pub const MAX_ALT: usize = 120;

/// The last part of a path (`users/123/files/photo.jpg`, `C:\me\plan.pdf`):
/// the file's own name. Empty if there's none.
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// `bytes` for people: "812 bytes", "34 KB", "2.4 MB".
pub fn size_label(bytes: i64) -> String {
    const KB: f64 = 1024.0;
    let n = bytes.max(0) as f64;
    if n < KB {
        format!("{bytes} bytes")
    } else if n < KB * KB {
        format!("{:.0} KB", n / KB)
    } else {
        format!("{:.1} MB", n / (KB * KB))
    }
}

/// A picture's alt text, from its file name or whatever describes it: the
/// picture's own name (`photo.jpg`) and, if the text gave one, its size
/// (`photo.jpg · 4.2 MB`). A description with no file name in it is kept,
/// but any path in it shortened to its last part. Nothing that would end
/// the brackets of `![…]`, and on one line.
///
/// So `Bucket: dropbox-files, Key: users/123/files/photo.jpg, Size: 4.2 MB`
/// reads `photo.jpg · 4.2 MB`, and `A chart of sales` stays as it is. A
/// size in pixels at the end (`picture_size`) isn't part of it.
pub fn picture_alt(text: &str) -> String {
    let text = picture_size(text).0;
    let flat: String = text.chars().map(|c| if matches!(c, '[' | ']') || c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = flat.split_whitespace().collect();
    let trim = |word: &str| {
        word.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '(' | ')' | '`')).to_owned()
    };

    let name = words.iter().map(|word| trim(word)).find_map(|word| {
        let name = base_name(&word).trim_end_matches('.');
        let (stem, ext) = name.rsplit_once('.')?;
        (!stem.is_empty() && PICTURE_TYPES.contains(&ext.to_ascii_lowercase().as_str())).then(|| name.to_owned())
    });
    let alt = match name {
        Some(name) => match size_in(&words) {
            Some(size) => format!("{name} · {size}"),
            None => name,
        },
        None => {
            let shortened: Vec<String> = words
                .iter()
                .map(|word| {
                    if word.contains(['/', '\\']) && !word.contains("://") {
                        base_name(&trim(word)).to_owned()
                    } else {
                        (*word).to_owned()
                    }
                })
                .filter(|word| !word.is_empty())
                .collect();
            shortened.join(" ")
        }
    };
    cut(&alt, MAX_ALT)
}

/// The Markdown that shows a picture at `url`, its alt text from `name`
/// (`picture_alt`), and its `size` in pixels if known (`picture_size`).
pub fn picture_markdown(name: &str, url: &str, size: Option<(u32, u32)>) -> String {
    let alt = picture_alt(name);
    match size {
        Some((width, height)) => format!("![{alt}|{width}x{height}]({url})"),
        None => format!("![{alt}]({url})"),
    }
}

/// A picture's size in pixels as its alt text ends with it, Obsidian's way
/// (`photo.jpg|800x600`), and the alt text before it: so a page can keep
/// its place before it loads, and never moves when it does.
pub fn picture_size(alt: &str) -> (&str, Option<(u32, u32)>) {
    let parsed = alt.rsplit_once('|').and_then(|(before, size)| {
        let (width, height) = size.trim().split_once('x')?;
        let digits = |s: &str| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(width) || !digits(height) {
            return None;
        }
        let (width, height) = (width.parse().ok()?, height.parse().ok()?);
        (width > 0 && height > 0).then_some((before.trim_end(), (width, height)))
    });
    match parsed {
        Some((before, size)) => (before, Some(size)),
        None => (alt, None),
    }
}

/// A size written in `words` ("4.2 MB", "34KB", "812 bytes"), as written.
fn size_in(words: &[&str]) -> Option<String> {
    const UNITS: &[&str] = &["b", "bytes", "kb", "kib", "mb", "mib", "gb", "gib"];
    let is_number = |s: &str| {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') && s.chars().any(|c| c.is_ascii_digit())
    };
    let unit = |s: &str| {
        let s = s.trim_end_matches([',', ';', ')', '.']);
        UNITS.contains(&s.to_ascii_lowercase().as_str()).then(|| s.to_owned())
    };
    for (i, word) in words.iter().enumerate() {
        let word = word.trim_start_matches('(');
        // "4.2 MB"
        if is_number(word.trim_end_matches(',')) {
            if let Some(unit) = words.get(i + 1).and_then(|next| unit(next)) {
                return Some(format!("{} {unit}", word.trim_end_matches(',')));
            }
            continue;
        }
        // "4.2MB"
        let split = word.find(|c: char| c.is_ascii_alphabetic())?;
        if split > 0
            && is_number(&word[..split])
            && let Some(unit) = unit(&word[split..])
        {
            return Some(format!("{} {unit}", &word[..split]));
        }
    }
    None
}

/// At most `max` characters, ending in "…" when cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_named_without_where_they_are_kept() {
        assert_eq!(
            picture_alt("Bucket: dropbox-files, Key: users/123/files/photo.jpg, Size: 4.2 MB"),
            "photo.jpg · 4.2 MB"
        );
        assert_eq!(picture_alt("users/123/files/photo.JPG"), "photo.JPG");
        assert_eq!(picture_alt("C:\\Users\\me\\Big plan [v2].png"), "Big plan v2 .png");
        assert_eq!(picture_alt("diagram.png (34KB)"), "diagram.png · 34 KB");
        assert_eq!(picture_alt("photo.jpg"), "photo.jpg");
    }

    #[test]
    fn descriptions_without_a_file_stay_but_lose_their_paths() {
        assert_eq!(picture_alt(" A [chart]\nof sales "), "A chart of sales");
        assert_eq!(picture_alt("from uploads/2024/scan"), "from scan");
        assert_eq!(picture_alt("see https://example.com/x"), "see https://example.com/x");
        assert_eq!(picture_alt(""), "");
        assert_eq!(picture_alt(&"x".repeat(300)).chars().count(), MAX_ALT);
    }

    #[test]
    fn picture_markdown_uses_the_name() {
        assert_eq!(picture_markdown("photo.jpg", "/api/card-images/x", None), "![photo.jpg](/api/card-images/x)");
        assert_eq!(
            picture_markdown("photo.jpg", "/api/card-images/x", Some((800, 600))),
            "![photo.jpg|800x600](/api/card-images/x)"
        );
    }

    #[test]
    fn a_size_ends_the_alt_text() {
        assert_eq!(picture_size("photo.jpg|800x600"), ("photo.jpg", Some((800, 600))));
        assert_eq!(picture_size("a | b"), ("a | b", None));
        assert_eq!(picture_size("x|0x5"), ("x|0x5", None));
        assert_eq!(picture_size("x|800x"), ("x|800x", None));
        assert_eq!(picture_alt("photo.jpg|800x600"), "photo.jpg");
    }

    #[test]
    fn sizes_read_for_people() {
        assert_eq!(size_label(812), "812 bytes");
        assert_eq!(size_label(34 * 1024), "34 KB");
        assert_eq!(size_label(2_516_582), "2.4 MB");
        assert_eq!(base_name("a/b\\c.txt"), "c.txt");
    }
}
