//! Compiling a page's Typst (`markup`) into a PDF.
//!
//! Typst only sees what's given here: the page's source, its fetched
//! pictures and the PDF of its equations LaTeX set, if the app sent one,
//! with the fonts bundled in `typst-assets` and an emoji font of ours. No
//! files, no packages, no network.
//!
//! If Typst fails on an equation or a picture (one it can't decode, an
//! equation it won't lay out), that one is turned off, shown as its LaTeX
//! or alt text, and the page compiled again; failing that, all of them. An
//! equation placed from LaTeX's PDF is set by Typst instead, first.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use anyhow::anyhow;
use base64::{Engine, engine::general_purpose::STANDARD};
use models::pdf::{MAX_EQUATIONS_PDF, PdfRequest};
use typst::{
    Library, LibraryExt, World, WorldExt,
    diag::{FileError, FileResult, SourceDiagnostic},
    ecow::EcoVec,
    foundations::{Bytes, Datetime, Duration},
    syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot},
    text::{Font, FontBook},
    utils::LazyHash,
};
use typst_layout::PagedDocument;

use crate::markup::{self, Document};

/// Tries before turning every equation and picture off. At least one, so
/// the fallback knows how many pieces there are.
const ATTEMPTS: usize = 4;
const _: () = assert!(ATTEMPTS > 0);

/// Emoji, in black and white (Noto Emoji, SIL Open Font License,
/// `fonts/NotoEmoji-OFL.txt`): `typst-assets` has none.
const EMOJI_FONT: &[u8] = include_bytes!("../fonts/NotoEmoji.ttf");

/// Loaded once: the standard library and the fonts, `typst-assets`' and
/// ours.
static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::default()));
static FONTS: LazyLock<(LazyHash<FontBook>, Vec<Font>)> = LazyLock::new(|| {
    let fonts: Vec<Font> =
        typst_assets::fonts().chain([EMOJI_FONT]).flat_map(|data| Font::iter(Bytes::new(data))).collect();
    (LazyHash::new(FontBook::from_fonts(&fonts)), fonts)
});

/// Loads the fonts now, so the first export isn't the slow one.
pub fn warm_up() {
    LazyLock::force(&LIBRARY);
    LazyLock::force(&FONTS);
}

/// The page as a PDF, with `pictures` (fetched, by address).
pub fn render(request: &PdfRequest, pictures: Vec<(String, Bytes)>) -> anyhow::Result<Vec<u8>> {
    let by_url: HashMap<String, usize> = pictures.iter().enumerate().map(|(i, (url, _))| (url.clone(), i)).collect();
    let files: Vec<Bytes> = pictures.into_iter().map(|(_, data)| data).collect();
    // The equations LaTeX set, if their PDF is one; else they're set here.
    let set = request
        .equations
        .as_ref()
        .and_then(|set| STANDARD.decode(&set.pdf).ok())
        .filter(|pdf| pdf.len() <= MAX_EQUATIONS_PDF && pdf.starts_with(b"%PDF-"))
        .map(Bytes::new);
    let mut request = Cow::Borrowed(request);
    if set.is_none() && request.equations.is_some() {
        request.to_mut().equations = None;
    }

    let mut off = HashSet::new();
    // Every try has the same pieces, whichever are off.
    let mut pieces_count = 0;
    for _ in 0..ATTEMPTS {
        let document = markup::document(&request, &by_url, &off);
        pieces_count = document.pieces.len();
        let pieces = document.pieces.clone();
        let placed = document.placed.clone();
        let page = Page::new(document, &files, set.as_ref());
        match compile(&page) {
            Ok(pdf) => return Ok(pdf),
            Err(errors) => {
                let failed: Vec<usize> = errors
                    .iter()
                    .filter(|error| error.span.id() == Some(page.main.id()))
                    .filter_map(|error| page.range(error.span))
                    .flat_map(|range| {
                        pieces
                            .iter()
                            .enumerate()
                            .filter(move |(_, piece)| {
                                piece.start < range.end.max(range.start + 1) && range.start < piece.end
                            })
                            .map(|(i, _)| i)
                    })
                    .filter(|i| !off.contains(i))
                    .collect();
                tracing::info!(errors = ?messages(&errors), turned_off = failed.len(), "PDF didn't compile");
                if failed.is_empty() {
                    break;
                }
                // An equation placed from LaTeX's PDF is set here instead;
                // anything else is turned off.
                let pages: HashSet<u32> = failed.iter().filter_map(|i| placed.get(i)).copied().collect();
                if !pages.is_empty()
                    && let Some(set) = request.to_mut().equations.as_mut()
                {
                    set.boxes.retain(|set| !pages.contains(&set.page));
                }
                off.extend(failed.into_iter().filter(|i| !placed.contains_key(i)));
            }
        }
    }

    // Everything that could fail, off.
    let all = (0..pieces_count).collect();
    let page = Page::new(markup::document(&request, &by_url, &all), &files, None);
    compile(&page).map_err(|errors| anyhow!("Typst failed: {:?}", messages(&errors)))
}

fn compile(page: &Page<'_>) -> Result<Vec<u8>, EcoVec<SourceDiagnostic>> {
    let compiled = typst::compile::<PagedDocument>(page).output;
    // Typst memoizes across compiles; keep only what recent ones used.
    typst::comemo::evict(10);
    let document = compiled?;
    typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
}

fn messages(errors: &[SourceDiagnostic]) -> Vec<String> {
    errors.iter().map(|error| error.message.to_string()).collect()
}

/// What Typst can see while compiling one page.
struct Page<'a> {
    main: Source,
    pictures: &'a [Bytes],
    equations: Option<&'a Bytes>,
}

impl<'a> Page<'a> {
    fn new(document: Document, pictures: &'a [Bytes], equations: Option<&'a Bytes>) -> Self {
        Self { main: Source::new(main_id(), document.source), pictures, equations }
    }
}

/// The page's own source, `/page.typ`.
fn main_id() -> FileId {
    RootedPath::new(VirtualRoot::Project, VirtualPath::new("/page.typ").expect("a valid path")).intern()
}

impl World for Page<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &FONTS.0
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() { Ok(self.main.clone()) } else { Err(not_found(id)) }
    }

    /// The pictures, at `/pictures/<n>`, and the equations LaTeX set, at
    /// `/equations.pdf`.
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if *id.root() != VirtualRoot::Project {
            return Err(not_found(id));
        }
        let path = id.vpath().get_with_slash();
        if path == "/equations.pdf" {
            return self.equations.cloned().ok_or_else(|| not_found(id));
        }
        path.strip_prefix("/pictures/")
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| self.pictures.get(n).cloned())
            .ok_or_else(|| not_found(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.1.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn not_found(id: FileId) -> FileError {
    FileError::NotFound(id.vpath().get_without_slash().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(body: &str) -> PdfRequest {
        PdfRequest {
            title: "A page".into(),
            byline: "Edited October 30, 2026 by Sam".into(),
            body: body.into(),
            wiki_links: Some(vec![("home".into(), "https://sandhouse.app/w/1/2".into())]),
            site: "https://sandhouse.app".into(),
            item_links: Vec::new(),
            equations: None,
            uploads: Vec::new(),
        }
    }

    #[test]
    fn a_page_with_everything_compiles() {
        let body = r#"# Heading

Some *emphasis*, **strong**, ~~struck~~, `code`, a [link](https://example.com), [[Home]] and [[Missing]].
Raw <b>html</b> and #hash and $5 and "quotes" and \backslash.

> A quote
> over two lines

1. One
2. Two
   - Nested
   - [x] Done
   - [ ] Not done

```rust
fn main() { println!("hi"); }
```

| Done | Task | Count |
|:---:|---|--:|
| [x] | Ship | 3 |
| [ ] | *Test* | 10 |

---

Inline $x^2 + \frac{a}{b}$ and display:

$$\sum_{i=1}^n i = \frac{n(n+1)}{2}$$

$$\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \begin{cases} 1 & x > 0 \\ 0 & \text{else} \end{cases}$$

$$\begin{aligned} a &= b \\ &= c \end{aligned}$$

A bad one: $\frac{$ and a picture ![a cat](https://example.com/cat.png).

- [ ] A task
- [x] Done 🎉

Emoji 😀 ✅ and an uploaded picture ![a dot](/api/card-images/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f).
"#;
        // On the first try: nothing turned off.
        let document = markup::document(&request(body), &HashMap::new(), &HashSet::new());
        let pdf = compile(&Page::new(document, &[], None)).map_err(|errors| messages(&errors)).expect("compiles");
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn a_picture_typst_cant_read_shows_its_alt_text() {
        // Says it's a PNG, but isn't one.
        let junk = Bytes::new(b"\x89PNG\r\n\x1a\n not really".to_vec());
        let pictures = vec![("https://example.com/cat.png".to_owned(), junk)];
        let pdf = render(&request("![a cat](https://example.com/cat.png) $x$"), pictures).expect("renders");
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn uploaded_pictures_are_laid_out() {
        let url = "/api/card-images/0b9c2f4e-6a51-4c1e-9f0e-3d2b1a0c9e8f";
        let png =
            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEUlEQVR4nGP4z8AARAxg8j8AG/ID/fPnS7EAAAAASUVORK5CYII=";
        let mut request = request(&format!("![a dot]({url})"));
        request.uploads = vec![models::pdf::PdfUpload { url: url.into(), data: png.into() }];
        let pictures = crate::pictures::uploaded(&request.uploads);
        let by_url = HashMap::from([(url.to_owned(), 0)]);
        assert!(markup::document(&request, &by_url, &HashSet::new()).source.contains("image(\"/pictures/0\""));
        let pdf = render(&request, pictures).expect("renders");
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn an_empty_page_compiles() {
        assert!(render(&request(""), Vec::new()).is_ok());
    }

    /// `request(body)` with `$a$` and `$$b$$` set in `pdf`, pages 1 and 2.
    fn with_set(body: &str, pdf: &[u8]) -> PdfRequest {
        let set = |tex: &str, display, page| models::pdf::EquationBox {
            tex: tex.into(),
            display,
            page,
            width: 20.0,
            height: 8.0,
            depth: 2.0,
        };
        PdfRequest {
            equations: Some(models::pdf::SetEquations {
                pdf: STANDARD.encode(pdf),
                boxes: vec![set("a", false, 1), set("b", true, 2)],
            }),
            ..request(body)
        }
    }

    #[test]
    fn equations_latex_set_are_placed() {
        // Two pages cut to an equation's size, as LaTeX's would be: made
        // with Typst here, there being no LaTeX in tests.
        let source = "#set page(width: 20pt, height: 10pt, margin: 0pt)\n$a$\n#pagebreak()\n$b$";
        let maker = Page { main: Source::new(main_id(), source.into()), pictures: &[], equations: None };
        let equations = compile(&maker).map_err(|errors| messages(&errors)).expect("equations compile");
        let request = with_set("In a line $a$, and on its own:\n\n$$b$$\n\nand $c$, set here.", &equations);
        let set = Bytes::new(equations);
        let document = markup::document(&request, &HashMap::new(), &HashSet::new());
        assert_eq!(document.placed.len(), 2);
        let pdf = compile(&Page::new(document, &[], Some(&set))).map_err(|errors| messages(&errors)).expect("compiles");
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn equations_whose_pdf_typst_cant_read_are_set_here() {
        // Says it's a PDF, but isn't one: each placed equation fails, and
        // Typst sets it instead.
        let pdf = render(&with_set("$a$ and $$b$$", b"%PDF-1.7 not really"), Vec::new()).expect("renders");
        assert!(pdf.starts_with(b"%PDF"));
        // Not even that: as if none had been sent.
        assert!(render(&with_set("$a$", b"junk"), Vec::new()).is_ok());
    }
}
