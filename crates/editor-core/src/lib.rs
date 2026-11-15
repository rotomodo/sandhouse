//! The Markdown editor's Rust, called from its JS (`crates/ui/js/src/
//! markdown/editor.js`) as wasm in the same page: answers come back in the
//! same call, so the editor draws a picture or a link to something on the
//! board as it draws its line, never a moment later, and a table changes
//! as you click. The app's own Rust (Loro, the document, menus that ask the
//! server) stays behind the bridge (`ui::components::editor::code`).

use markdown::{ItemLinks, piece_html, table::run_op};
use wasm_bindgen::prelude::*;

/// One editor's pieces: rendered as `markdown::piece_html` renders them,
/// with its links to other things as the app has them looked up.
#[wasm_bindgen]
#[derive(Default)]
pub struct Pieces {
    /// `None`: links to other things show as their own words (an editor
    /// in an embed, which goes one deep).
    items: Option<ItemLinks>,
}

#[wasm_bindgen]
impl Pieces {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Pieces {
        Pieces::default()
    }

    /// The links to other things, as JSON (`ItemLinks`), or null; anything
    /// that doesn't read as that counts as null.
    #[wasm_bindgen(js_name = setItems)]
    pub fn set_items(&mut self, json: Option<String>) {
        self.items = json.and_then(|json| serde_json::from_str(&json).ok());
    }

    /// `src` as HTML: an equation, a picture, a link to something.
    pub fn render(&self, src: &str) -> String {
        piece_html(src, self.items.as_ref())
    }
}

/// Table `src` changed by op `slug` from the cell at `row`, `col` (or
/// `move_row` to row `to`): `[markdown, row, col]` as JSON (empty Markdown:
/// the table's gone), or nothing if the op does nothing (`run_op`).
#[wasm_bindgen(js_name = tableOp)]
pub fn table_op(src: &str, slug: &str, row: usize, col: usize, to: Option<usize>) -> Option<String> {
    let (src, row, col) = run_op(src, slug, row, col, to)?;
    serde_json::to_string(&(src, row, col)).ok()
}
