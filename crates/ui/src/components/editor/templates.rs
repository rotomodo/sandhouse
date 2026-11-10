//! The templates `/template` offers (`TemplateSource`, given by the page
//! being edited), and the maker's local time their placeholders are
//! filled in with (`local_now`), which the board's "New page from template"
//! uses too. A template is any page marked as one (`Page::is_template`).

use chrono::{NaiveDateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use models::page::{PageFile, TemplateFill, display_title};

use crate::device_docs::DeviceDocs;

/// A template to choose: a page marked as one.
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateChoice {
    pub id: Uuid,
    pub title: String,
    pub emoji: Option<String>,
    /// The space it's in, to tell templates with the same title apart.
    pub space: String,
}

/// What the editor's `/template` may offer: the templates on `board` that
/// the reader can see, and who's writing (for `{{me}}`). Given through
/// context by what's being edited (a page); without one, `/template`
/// isn't offered.
#[derive(Clone, Copy, PartialEq)]
pub struct TemplateSource {
    pub board: Uuid,
    /// Where the templates are read: the board's documents on this device.
    pub(crate) docs: DeviceDocs,
    pub choices: Memo<Vec<TemplateChoice>>,
    pub me: Memo<String>,
}

impl TemplateSource {
    /// The templates whose title ("Untitled" for none) has `query` in it,
    /// ignoring case, in their order.
    pub fn find(&self, query: &str) -> Vec<TemplateChoice> {
        let query = query.trim().to_lowercase();
        self.choices
            .read()
            .iter()
            .filter(|choice| display_title(&choice.title).to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    /// Template `id`'s text, its placeholders filled in for now and here.
    pub async fn text(self, id: Uuid) -> Result<String, String> {
        if !self.docs.fetch(self.board, id).await {
            return Err("the template isn't on this device, and the server can't be reached".to_owned());
        }
        let value = self.docs.peek_value(self.board, id).ok_or("that template is gone")?;
        let page: PageFile = serde_json::from_value(value).map_err(|err| err.to_string())?;
        let fill = TemplateFill::at(local_now().await, &self.me.peek());
        Ok(fill.fill(&page.body))
    }
}

/// The time where the user is, to the minute (the device's clock and time
/// zone); UTC if the page can't say.
pub async fn local_now() -> NaiveDateTime {
    let js = "const d = new Date(); const p = (n) => String(n).padStart(2, '0'); \
              return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;";
    let local = document::eval(js).join::<String>().await.ok();
    local
        .and_then(|text| NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M").ok())
        .unwrap_or_else(|| Utc::now().naive_utc())
}
