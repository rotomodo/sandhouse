//! Folders: a space document (`FOLDER`) holding nothing but its name.
//! What's in one sits under it (`space_docs.parent_id`), as a page sits
//! under a page; any document space can have them, nested as deep as
//! wanted. To assistants a folder is a directory (MCP's `list_files`),
//! and its text is its name.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    space::SpaceKind,
    space_doc::{DocError, Field, Kind, Shape, err},
    user::PublicUser,
};

/// The longest a folder's name may be.
pub const MAX_TITLE: usize = 200;

/// A new folder's name, until it's renamed.
pub const NEW_TITLE: &str = "New folder";

/// A folder's JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderFile {
    pub title: String,
}

/// A trimmed name, or why it won't do.
pub fn validate_title(title: &str) -> Result<(), String> {
    match title.chars().count() {
        0 => Err("give the folder a name".into()),
        n if n > MAX_TITLE => Err(format!("folder names are at most {MAX_TITLE} characters")),
        _ => Ok(()),
    }
}

/// A folder in the board's trash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedFolder {
    pub id: Uuid,
    pub space_id: Uuid,
    pub space_title: String,
    pub title: String,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}

static FOLDER_SHAPE: Shape = Shape { fields: &[("title", Field::Text { max: MAX_TITLE })] };

/// Folders, as a kind of space document.
pub struct FolderKind;

pub static FOLDER: FolderKind = FolderKind;

impl Kind for FolderKind {
    fn name(&self) -> &'static str {
        "folder"
    }

    /// Not a file's: a folder lists as a directory.
    fn extension(&self) -> &'static str {
        "folder"
    }

    /// Every space that holds documents.
    fn spaces(&self) -> &'static [SpaceKind] {
        &[SpaceKind::Pages, SpaceKind::Wiki, SpaceKind::Study, SpaceKind::Diagram, SpaceKind::Slides, SpaceKind::Latex]
    }

    fn nests(&self) -> bool {
        true
    }

    fn shape(&self) -> &'static Shape {
        &FOLDER_SHAPE
    }

    fn guide(&self) -> &'static str {
        "A folder's text is its name."
    }

    fn parse(&self, value: Value) -> Result<Value, DocError> {
        let mut folder: FolderFile = serde_json::from_value(value).map_err(|e| err(e.to_string()))?;
        folder.title = folder.title.trim().to_owned();
        validate_title(&folder.title).map_err(DocError)?;
        serde_json::to_value(&folder).map_err(|e| err(e.to_string()))
    }

    fn render(&self, value: &Value) -> String {
        self.title(value)
    }

    fn unrender(&self, text: &str) -> Result<Value, DocError> {
        Ok(json!({ "title": text.trim() }))
    }

    fn title(&self, value: &Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    /// Nothing to search.
    fn plain_text(&self, _value: &Value) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space_doc::{self, kind};

    #[test]
    fn a_folder_is_its_name() {
        let value = FOLDER.parse(FOLDER.unrender("  Plans \n").unwrap()).unwrap();
        assert_eq!(value, json!({ "title": "Plans" }));
        assert_eq!(FOLDER.render(&value), "Plans");
        assert_eq!(FOLDER.title(&value), "Plans");
        assert_eq!(FOLDER.plain_text(&value), "");
    }

    #[test]
    fn names_must_be_there_and_fit() {
        assert!(FOLDER.parse(json!({ "title": "  " })).is_err());
        assert!(FOLDER.parse(json!({ "title": "x".repeat(MAX_TITLE + 1) })).is_err());
        assert!(FOLDER.parse(json!({ "title": "Plans", "body": "" })).is_err());
    }

    #[test]
    fn folders_go_wherever_documents_do() {
        assert!(kind("folder").is_some_and(|kind| kind.nests() && kind.parent().is_none() && !kind.record()));
        for other in space_doc::kinds().iter().filter(|kind| !kind.record()) {
            for space in other.spaces() {
                assert!(FOLDER.spaces().contains(space), "{} in {space:?}", other.name());
            }
        }
        assert!(!FOLDER.spaces().contains(&SpaceKind::Todo));
    }

    #[test]
    fn what_goes_under_what() {
        use crate::{
            diagram::DIAGRAM,
            page::PAGE,
            study::{DECK, QUIZ},
            work_item::WORK_ITEM,
        };
        use space_doc::goes_under;
        assert!(goes_under(&PAGE, &FOLDER));
        assert!(goes_under(&DECK, &FOLDER));
        assert!(goes_under(&FOLDER, &FOLDER));
        assert!(goes_under(&PAGE, &PAGE));
        assert!(!goes_under(&FOLDER, &PAGE));
        assert!(!goes_under(&DIAGRAM, &DIAGRAM));
        assert!(!goes_under(&DECK, &PAGE));
        assert!(!goes_under(&QUIZ, &FOLDER));
        assert!(!goes_under(&WORK_ITEM, &FOLDER));
    }

    #[test]
    fn a_folder_writes_into_a_document() {
        let doc = space_doc::new_doc();
        let value = FOLDER.parse(json!({ "title": "Plans" })).unwrap();
        space_doc::check_value(FOLDER.shape(), &value).unwrap();
        space_doc::write(&doc, FOLDER.shape(), &value).unwrap();
        assert_eq!(space_doc::read(&doc), value);
    }
}
