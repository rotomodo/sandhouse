//! A table block as a grid of cells, for editing it like a sheet: its
//! Markdown read into rows, changed (a row added, a column gone…), and
//! written back as plain Markdown, `| a | b |` a row.
//!
//! A cell's text is its inline Markdown (`**bold**` stays as typed), with
//! the `\|` a cell needs for a literal `|` taken off here and put back on
//! the way out, so the grid shows `|`.

/// How a column's text lines up, from its `---` under the header.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

impl Align {
    fn parse(cell: &str) -> Option<Align> {
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.chars().all(|c| c == '-') {
            return None;
        }
        Some(match (cell.starts_with(':'), cell.ends_with(':')) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            (false, false) => Align::None,
        })
    }

    fn marks(self) -> &'static str {
        match self {
            Align::None => "---",
            Align::Left => ":---",
            Align::Center => ":---:",
            Align::Right => "---:",
        }
    }

    /// For the cell's `text-align`, `None` for the default.
    pub fn css(self) -> Option<&'static str> {
        match self {
            Align::None => None,
            Align::Left => Some("left"),
            Align::Center => Some("center"),
            Align::Right => Some("right"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Table {
    /// One per column.
    pub align: Vec<Align>,
    /// The header row first, then the body; every row one cell a column.
    pub rows: Vec<Vec<String>>,
}

/// What `/table` makes: three columns, a header and two rows, all empty.
pub const NEW: &str = "|  |  |  |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |";

impl Table {
    /// `text` as a table, if it's one: a header row, the `---` row under
    /// it with as many cells, then any rows. Rows short of cells get empty
    /// ones; cells past the header's are dropped, as renderers drop them.
    pub fn parse(text: &str) -> Option<Table> {
        let mut lines = text.lines();
        let header = cells(lines.next()?)?;
        let align = cells(lines.next()?)?.iter().map(|cell| Align::parse(cell)).collect::<Option<Vec<_>>>()?;
        if header.is_empty() || header.len() != align.len() {
            return None;
        }
        let width = align.len();
        let mut rows = vec![header];
        for line in lines {
            let mut row = cells(line)?;
            row.resize(width, String::new());
            rows.push(row);
        }
        Some(Table { align, rows })
    }

    pub fn to_markdown(&self) -> String {
        let line = |cells: &mut dyn Iterator<Item = String>| format!("| {} |", cells.collect::<Vec<_>>().join(" | "));
        let mut lines = Vec::with_capacity(self.rows.len() + 1);
        for (i, row) in self.rows.iter().enumerate() {
            lines.push(line(&mut row.iter().map(|cell| escape(cell))));
            if i == 0 {
                lines.push(line(&mut self.align.iter().map(|align| align.marks().to_owned())));
            }
        }
        lines.join("\n")
    }

    pub fn cols(&self) -> usize {
        self.align.len()
    }

    /// Nothing left: the last row or column deleted.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() || self.align.is_empty()
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        self.rows.get(row).and_then(|cells| cells.get(col)).map_or("", String::as_str)
    }

    /// Sets a cell's text, on one line (a cell can't hold a line break).
    pub fn set(&mut self, row: usize, col: usize, text: &str) {
        if let Some(cell) = self.rows.get_mut(row).and_then(|cells| cells.get_mut(col)) {
            *cell = text.replace(['\r', '\n'], " ");
        }
    }

    /// An empty row at `at`; at 0 it's the new header, the old one moving
    /// down into the body.
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.cols()]);
    }

    /// Deleting the header makes the next row the header.
    pub fn delete_row(&mut self, at: usize) {
        if at < self.rows.len() {
            self.rows.remove(at);
        }
    }

    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.cols());
        self.align.insert(at, Align::None);
        for row in &mut self.rows {
            row.insert(at, String::new());
        }
    }

    pub fn delete_col(&mut self, at: usize) {
        if at >= self.cols() {
            return;
        }
        self.align.remove(at);
        for row in &mut self.rows {
            row.remove(at);
        }
    }
}

/// A row's cells, or `None` if it isn't a row (doesn't start with `|`).
fn cells(line: &str) -> Option<Vec<String>> {
    let line = line.trim().strip_prefix('|')?;
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cell.push('|');
            }
            '|' => cells.push(std::mem::take(&mut cell).trim().to_owned()),
            _ => cell.push(c),
        }
    }
    // The last cell, when the row doesn't end with a `|`.
    if !cell.trim().is_empty() {
        cells.push(cell.trim().to_owned());
    }
    Some(cells)
}

fn escape(cell: &str) -> String {
    cell.replace('|', "\\|")
}

/// A change from the table's right-click menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableOp {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    /// The table's Markdown, in a text box, for the rest of the visit.
    AsMarkdown,
    DeleteTable,
}

pub const TABLE_OPS: &[TableOp] = &[
    TableOp::RowAbove,
    TableOp::RowBelow,
    TableOp::ColumnLeft,
    TableOp::ColumnRight,
    TableOp::DeleteRow,
    TableOp::DeleteColumn,
    TableOp::AsMarkdown,
    TableOp::DeleteTable,
];

impl TableOp {
    pub fn label(self) -> &'static str {
        match self {
            TableOp::RowAbove => "Add row above",
            TableOp::RowBelow => "Add row below",
            TableOp::ColumnLeft => "Add column left",
            TableOp::ColumnRight => "Add column right",
            TableOp::DeleteRow => "Delete row",
            TableOp::DeleteColumn => "Delete column",
            TableOp::AsMarkdown => "Edit as Markdown",
            TableOp::DeleteTable => "Delete table",
        }
    }

    /// What it does to `table`, from the cell at `row`, `col`, and the cell
    /// to go to after; `None` for the two that aren't edits to the grid.
    pub fn apply(self, table: &mut Table, row: usize, col: usize) -> Option<(usize, usize)> {
        let to = match self {
            TableOp::RowAbove => {
                table.insert_row(row);
                (row, col)
            }
            TableOp::RowBelow => {
                table.insert_row(row + 1);
                (row + 1, col)
            }
            TableOp::ColumnLeft => {
                table.insert_col(col);
                (row, col)
            }
            TableOp::ColumnRight => {
                table.insert_col(col + 1);
                (row, col + 1)
            }
            TableOp::DeleteRow => {
                table.delete_row(row);
                (row.min(table.rows.len().saturating_sub(1)), col)
            }
            TableOp::DeleteColumn => {
                table.delete_col(col);
                (row, col.min(table.cols().saturating_sub(1)))
            }
            TableOp::AsMarkdown | TableOp::DeleteTable => return None,
        };
        Some(to)
    }
}

/// Where row `row`'s line starts in the table's Markdown, for the cursor
/// when it's shown as text (the `---` line is the second).
pub fn row_start(text: &str, row: usize) -> usize {
    let line = if row == 0 { 0 } else { row + 1 };
    text.split_inclusive('\n').take(line).map(str::len).sum::<usize>().min(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::components::markdown::to_html;

    #[test]
    fn tables_read_and_write_back() {
        let text = "| Name | Age |\n| :--- | ---: |\n| Ann | 3 |\n| Bo |  |";
        let table = Table::parse(text).unwrap();
        assert_eq!(table.align, [Align::Left, Align::Right]);
        assert_eq!(table.rows, [["Name", "Age"], ["Ann", "3"], ["Bo", ""]]);
        assert_eq!(table.to_markdown(), "| Name | Age |\n| :--- | ---: |\n| Ann | 3 |\n| Bo |  |");
        assert_eq!(Table::parse(&table.to_markdown()), Some(table));
    }

    #[test]
    fn rows_are_evened_out_and_odd_ones_kept_as_text() {
        let table = Table::parse("|a|b|\n|-|-|\n| 1\n| 1 | 2 | 3 |").unwrap();
        assert_eq!(table.rows, [["a", "b"], ["1", ""], ["1", "2"]]);
        // Not tables: no `---` row, one that doesn't match the header, a
        // row without its `|`.
        assert_eq!(Table::parse("| a | b |"), None);
        assert_eq!(Table::parse("| a | b |\n| --- |"), None);
        assert_eq!(Table::parse("| a |\n| x |"), None);
        assert_eq!(Table::parse("| a |\n| --- |\nplain"), None);
    }

    #[test]
    fn pipes_in_cells_are_escaped() {
        let mut table = Table::parse("| a \\| b | c |\n| --- | --- |").unwrap();
        assert_eq!(table.cell(0, 0), "a | b");
        table.set(0, 1, "x|y\nz");
        assert_eq!(table.to_markdown(), "| a \\| b | x\\|y z |\n| --- | --- |");
    }

    #[test]
    fn the_new_table_renders_as_one() {
        let table = Table::parse(NEW).unwrap();
        assert_eq!((table.rows.len(), table.cols()), (3, 3));
        assert_eq!(table.to_markdown(), NEW);
        assert!(to_html(NEW).contains("<table>"));
    }

    #[test]
    fn rows_and_columns_come_and_go() {
        let mut table = Table::parse("| a | b |\n| --- | :-: |\n| 1 | 2 |").unwrap();
        assert_eq!(TableOp::RowBelow.apply(&mut table, 0, 1), Some((1, 1)));
        assert_eq!(table.rows, [["a", "b"], ["", ""], ["1", "2"]]);
        assert_eq!(TableOp::ColumnLeft.apply(&mut table, 2, 1), Some((2, 1)));
        assert_eq!(table.align, [Align::None, Align::None, Align::Center]);
        assert_eq!(table.rows[2], ["1", "", "2"]);
        assert_eq!(TableOp::DeleteColumn.apply(&mut table, 2, 2), Some((2, 1)));
        assert_eq!(table.rows[2], ["1", ""]);
        // The header deleted: the next row takes its place.
        assert_eq!(TableOp::DeleteRow.apply(&mut table, 0, 0), Some((0, 0)));
        assert_eq!(table.rows, [["", ""], ["1", ""]]);
        assert_eq!(TableOp::DeleteRow.apply(&mut table, 1, 0), Some((0, 0)));
        assert_eq!(TableOp::DeleteRow.apply(&mut table, 0, 0), Some((0, 0)));
        assert!(table.is_empty());
        assert_eq!(TableOp::AsMarkdown.apply(&mut table, 0, 0), None);
    }

    #[test]
    fn rows_start_on_their_lines() {
        let text = "| a |\n| --- |\n| 1 |\n| 2 |";
        assert_eq!(&text[row_start(text, 0)..][..5], "| a |");
        assert_eq!(&text[row_start(text, 1)..][..5], "| 1 |");
        assert_eq!(&text[row_start(text, 2)..], "| 2 |");
    }
}
