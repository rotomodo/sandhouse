//! What the app sends the PDF service (`crates/pdf`, `ant-pdf`) to export
//! a page: the page's Markdown and what goes around it. The app checks who
//! may read the page and fills this in; the service only lays it out.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PdfRequest {
    /// The page's title, as shown (`Page::display_title`).
    pub title: String,
    /// The line under the title: when it was last edited, and by whom.
    pub byline: String,
    /// The page's Markdown.
    pub body: String,
    /// For a wiki page, where its `[[links]]` go: title keys and absolute
    /// addresses (`wiki::link_table`). `None` for other pages, whose
    /// `[[…]]` stays text, as on screen.
    pub wiki_links: Option<Vec<(String, String)>>,
    /// The site's address (`PUBLIC_URL`), for links within the site
    /// (`/boards/…`), which can't stay relative in a file.
    pub site: String,
    /// Where the page's links to other things go (`models::item`), looked
    /// up as on screen for whoever's exporting it. One that isn't here
    /// shows as its text, unlinked.
    #[serde(default)]
    pub item_links: Vec<PdfItemLink>,
    /// The page's equations as LaTeX itself set them (`backend::equations`),
    /// to place as they are; `None`, or one not among them, and the service
    /// sets it itself (`ant_pdf::math`).
    #[serde(default)]
    pub equations: Option<SetEquations>,
}

/// Most a page's set equations may come to (the PDF, before base64).
pub const MAX_EQUATIONS_PDF: usize = 8 * 1024 * 1024;

/// Equations set by LaTeX: one PDF with a page for each, cut to its size.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetEquations {
    /// The PDF, as standard base64.
    pub pdf: String,
    pub boxes: Vec<EquationBox>,
}

/// One equation in `SetEquations`: which it is, its page, and its size in
/// PDF points (1/72 inch), as TeX measured it (the page is exactly that
/// box).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EquationBox {
    /// Its LaTeX, as the page's Markdown has it.
    pub tex: String,
    /// On a line of its own (`$$…$$`).
    pub display: bool,
    /// 1-based.
    pub page: u32,
    pub width: f64,
    /// Above the baseline.
    pub height: f64,
    /// Below it.
    pub depth: f64,
}

/// One of a page's links to another thing (`item:<kind>/<id>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PdfItemLink {
    /// The link's address as written, `item:…`.
    pub href: String,
    /// Its title and absolute address, or `None` if it's gone or no longer
    /// visible to the page's readers.
    pub target: Option<(String, String)>,
}
