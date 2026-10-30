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
}
