//! The editor's menus: `/` commands, emoji after `:`, the link picker
//! (`/link`, `/embed`) and formatting (right-click, Ctrl/Cmd+B, I, K, E).
//! What each lists and what choosing does (`commands`, `format`, `emoji`)
//! are worked out here; the editor draws the menus and makes the edits
//! (`js/src/markdown/menu.js`).
//!
//! The editor sends the text a choice works on: in the page, the
//! paragraphs around the cursor; in a table, the cell's text. Offsets both
//! ways are UTF-16 units, as JS counts them.

use dioxus::{document::Eval, prelude::*};
use serde::{Deserialize, Serialize};

use models::item::LinkTarget;

use crate::{
    components::{emoji, item_links::LinkSource},
    sleep,
};

use super::super::{
    commands::{self, Action, Applied, Command},
    format::{Format, byte_to_utf16, format_edit, utf16_to_byte},
    templates::{TemplateChoice, TemplateSource},
};
use super::{LINK_SEARCH_MS, MAX_LINK_SEARCH, ToJs};

/// The formatting a right-click on selected text offers.
const FORMATS: &[Format] = &[
    Format::Bold,
    Format::Italic,
    Format::Strike,
    Format::Code,
    Format::Link,
    Format::Equation,
    Format::H1,
    Format::H2,
    Format::H3,
    Format::Quote,
    Format::Bullets,
    Format::Numbered,
    Format::Checklist,
];

/// The formatting in a table's cell: one line, so nothing that takes lines.
const CELL_FORMATS: &[Format] =
    &[Format::Bold, Format::Italic, Format::Strike, Format::Code, Format::Link, Format::Equation];

/// A cell's text, but for the `/` and query at `slash..caret`, is empty:
/// it can be made a checkbox.
fn cell_rest_empty(text: &str, slash: usize, caret: usize) -> bool {
    text.get(..slash).is_some_and(|before| before.trim().is_empty())
        && text.get(caret..).is_none_or(|after| after.trim().is_empty())
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Slash,
    Emoji,
    /// Things to link to, found by what's typed after an `@`.
    Link,
    /// The same, to show in place.
    Embed,
    /// Templates, found by what's typed after an `@`.
    Template,
    Format,
}

/// A menu, for the editor to draw.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Menu {
    pub title: &'static str,
    pub items: Vec<Item>,
    /// What to say when there's nothing in it (the link picker).
    pub empty: Option<&'static str>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Item {
    pub label: String,
    pub hint: Option<String>,
    /// An emoji, shown big before its name.
    pub emoji: Option<String>,
}

/// What this editor can offer: links under a `LinkSource` that can write
/// them, pictures under a `PictureTarget`, templates under a
/// `TemplateSource`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Offers {
    pub links: bool,
    pub pictures: bool,
    pub templates: bool,
}

impl Offers {
    fn offers(self, command: &Command) -> bool {
        (self.links || !command.action.links())
            && (self.pictures || command.action != Action::Image)
            && (self.templates || command.action != Action::Template)
    }
}

/// Where a choice was made: the text (`text`) and the trigger and cursor
/// in it (`from`, `to`), or for formatting the selection.
#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct Place {
    pub text: String,
    pub from: usize,
    pub to: usize,
    /// In a table's cell.
    #[serde(default)]
    pub cell: bool,
}

impl Place {
    /// `from..to` as bytes, on character boundaries and in order.
    fn bytes(&self) -> (usize, usize) {
        let from = utf16_to_byte(&self.text, self.from);
        let to = utf16_to_byte(&self.text, self.to).max(from);
        (from, to)
    }

    /// What's typed after the trigger (`/`, `:`, `@`).
    pub fn query(&self) -> &str {
        let (from, to) = self.bytes();
        self.text.get(from + 1..to).unwrap_or("")
    }
}

/// What a choice does to the text it was given: `start..end` becomes
/// `insert`, then `select` (in the new text) is selected. `then` is what
/// opens next.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub insert: String,
    pub select: (usize, usize),
    pub then: Option<Then>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Then {
    /// The emoji menu, from the `:` at `at`.
    Emoji {
        at: usize,
    },
    /// The link picker, from the `@` at `at`.
    Link {
        at: usize,
    },
    Embed {
        at: usize,
    },
    /// The template picker, from the `@` at `at`.
    Template {
        at: usize,
    },
    /// The file box for a picture, which goes in where the cursor is.
    Picture,
    /// The table starting at `at`, opened at its first cell.
    Grid {
        at: usize,
    },
}

/// The `/` commands what's typed after the `/` finds here; in a cell,
/// what fits in one.
pub fn commands_at(place: &Place, offers: Offers) -> Vec<&'static Command> {
    let query = place.query();
    match place.cell {
        true => {
            let (from, to) = place.bytes();
            commands::find_in_cell(query, cell_rest_empty(&place.text, from, to), offers.links)
        }
        false => commands::find(query, offers.links).into_iter().filter(|command| offers.offers(command)).collect(),
    }
}

pub fn formats(cell: bool) -> &'static [Format] {
    if cell { CELL_FORMATS } else { FORMATS }
}

pub fn command_menu(place: &Place, offers: Offers) -> Menu {
    let items = commands_at(place, offers)
        .into_iter()
        .map(|command| Item { label: command.label.to_owned(), hint: Some(command.hint.to_owned()), emoji: None })
        .collect();
    Menu { title: "Commands", items, empty: None }
}

pub fn emoji_menu(query: &str) -> Menu {
    let items = match emoji::is_query(query) {
        true => emoji::find(query, emoji::MENU_LIMIT)
            .into_iter()
            .map(|found| Item {
                label: found.name().to_owned(),
                hint: found.shortcode().map(|code| format!(":{code}:")),
                emoji: Some(found.as_str().to_owned()),
            })
            .collect(),
        false => Vec::new(),
    };
    Menu { title: "Emoji", items, empty: None }
}

pub fn format_menu(cell: bool) -> Menu {
    let items = formats(cell)
        .iter()
        .map(|format| Item {
            label: format.label().to_owned(),
            hint: format.shortcut().map(str::to_owned),
            emoji: None,
        })
        .collect();
    Menu { title: "Format", items, empty: None }
}

/// The link picker's finds. `answered`: the search is done, so finding
/// nothing is said.
pub fn link_menu(targets: &[LinkTarget], embed: bool, answered: bool) -> Menu {
    let items = targets
        .iter()
        .map(|target| Item {
            label: target.shown_title().to_owned(),
            hint: Some(match &target.board_name {
                // Public, on another board of yours.
                Some(board) => format!("{} · {board}", target.item.kind.label()),
                None => target.item.kind.label().to_owned(),
            }),
            emoji: None,
        })
        .collect();
    let empty = match (answered && targets.is_empty(), embed) {
        (true, false) => Some("Nothing by that name you can link to here"),
        (true, true) => Some("Nothing by that name you can embed here"),
        _ => None,
    };
    Menu { title: if embed { "Embed" } else { "Link to" }, items, empty }
}

/// The templates found, by what's typed after the `@`.
pub fn template_menu(found: &[TemplateChoice]) -> Menu {
    let items = found
        .iter()
        .map(|choice| Item {
            label: models::page::display_title(&choice.title).to_owned(),
            hint: Some(choice.space.clone()),
            emoji: choice.emoji.clone(),
        })
        .collect();
    Menu {
        title: "Templates",
        items,
        empty: Some("No templates by that name. Mark any page as a template from its ⋯ menu."),
    }
}

/// A template's text (`body`, filled in) in place of the `@` and what was
/// typed after it: in blocks of their own after what else was in the
/// paragraph, the cursor at their end.
pub fn template_edit(place: &Place, body: &str) -> Edit {
    let (at, caret) = place.bytes();
    let text = &place.text;
    let rest = format!("{}{}", &text[..at], &text[caret..]);
    let body = body.trim_end().to_owned();
    let end = body.len();
    let applied = match rest.trim().is_empty() {
        true => Applied { text: body, after: Vec::new(), focus: 0, select: (end, end), grid: false },
        false => Applied { text: rest.trim_end().to_owned(), after: vec![body], focus: 1, select: (end, end), grid: false },
    };
    whole(&place.text, applied, None)
}

/// The `/` command `command` chosen, with `/` and what was typed after it
/// at `place`.
pub fn command_edit(place: &Place, command: &Command) -> Edit {
    let (slash, caret) = place.bytes();
    let applied = commands::apply_slash(&place.text, slash, caret, command);
    let then = match command.action {
        Action::Emoji => Some(After::Emoji),
        Action::ItemLink => Some(After::Link),
        Action::ItemEmbed => Some(After::Embed),
        Action::Template => Some(After::Template),
        Action::Image => Some(After::Picture),
        _ => None,
    };
    whole(&place.text, applied, then)
}

/// `found` in place of the `:` and what was typed after it.
pub fn emoji_edit(place: &Place, found: &emojis::Emoji) -> Edit {
    let (colon, caret) = place.bytes();
    let at = colon + found.as_str().len();
    edit(&place.text, colon, caret, found.as_str().to_owned(), (at, at), None)
}

/// A whole shortcode closed with `:` (`:tada:`): its emoji, if it's one.
pub fn shortcode_edit(place: &Place) -> Option<Edit> {
    let code = place.query().strip_suffix(':')?;
    emoji::by_shortcode(code).map(|found| emoji_edit(place, found))
}

/// A link to `target` in place of the `@` and what was typed after it; an
/// embed in a paragraph of its own instead, after what else was there,
/// with the cursor in a fresh one after it.
pub fn link_edit(place: &Place, target: &LinkTarget, embed: bool) -> Edit {
    let (at, caret) = place.bytes();
    let text = &place.text;
    if embed && !place.cell {
        let rest = format!("{}{}", &text[..at], &text[caret..]);
        let embedded = target.item.embed_markdown();
        let (text, after) = match rest.trim().is_empty() {
            true => (embedded, vec![String::new()]),
            false => (rest.trim_end().to_owned(), vec![embedded, String::new()]),
        };
        let focus = after.len();
        return whole(&place.text, Applied { text, after, focus, select: (0, 0), grid: false }, None);
    }
    let link = target.item.markdown();
    let end = at + link.len();
    edit(text, at, caret, link, (end, end), None)
}

/// `format` on the selection at `place`.
pub fn format_edit_at(place: &Place, format: Format) -> Edit {
    let (start, end) = place.bytes();
    let made = format_edit(&place.text, start, end, format);
    let select = made.select;
    edit(&place.text, made.start, made.end, made.insert, select, None)
}

/// What opens after a command, before its place in the new text is known.
#[derive(Clone, Copy)]
enum After {
    Emoji,
    Link,
    Embed,
    Template,
    Picture,
}

/// `applied` (a block made over, with any blocks after it, a blank line
/// apart) in place of all of `text`.
fn whole(text: &str, applied: Applied, after: Option<After>) -> Edit {
    let mut joined = applied.text;
    let mut starts = vec![0];
    for block in applied.after {
        joined.push_str("\n\n");
        starts.push(joined.len());
        joined.push_str(&block);
    }
    let base = starts.get(applied.focus).copied().unwrap_or(0);
    let select = (base + applied.select.0, base + applied.select.1);
    // A `:` or `@` the command put just before the cursor.
    let mark = select.0.saturating_sub(1);
    let then = match (applied.grid, after) {
        (true, _) => Some(ThenAt::Grid(base)),
        (_, Some(After::Emoji)) => Some(ThenAt::Emoji(mark)),
        (_, Some(After::Link)) => Some(ThenAt::Link(mark)),
        (_, Some(After::Embed)) => Some(ThenAt::Embed(mark)),
        (_, Some(After::Template)) => Some(ThenAt::Template(mark)),
        (_, Some(After::Picture)) => Some(ThenAt::Picture),
        (_, None) => None,
    };
    edit(text, 0, text.len(), joined, select, then)
}

/// `Then`, at a byte offset in the new text.
#[derive(Clone, Copy)]
enum ThenAt {
    Emoji(usize),
    Link(usize),
    Embed(usize),
    Template(usize),
    Picture,
    Grid(usize),
}

/// The edit `start..end` (bytes) of `text` to `insert`, `select` and
/// `then` being bytes in the new text, in UTF-16 units.
fn edit(text: &str, start: usize, end: usize, insert: String, select: (usize, usize), then: Option<ThenAt>) -> Edit {
    let new = format!("{}{}{}", &text[..start], insert, &text[end..]);
    let units = |at: usize| byte_to_utf16(&new, at.min(new.len()));
    Edit {
        start: byte_to_utf16(text, start),
        end: byte_to_utf16(text, end),
        select: (units(select.0), units(select.1)),
        then: then.map(|then| match then {
            ThenAt::Emoji(at) => Then::Emoji { at: units(at) },
            ThenAt::Link(at) => Then::Link { at: units(at) },
            ThenAt::Embed(at) => Then::Embed { at: units(at) },
            ThenAt::Template(at) => Then::Template { at: units(at) },
            ThenAt::Picture => Then::Picture,
            ThenAt::Grid(at) => Then::Grid { at: units(at) },
        }),
        insert,
    }
}

/// What an editor's menus can offer, and what they keep between showing a
/// menu and its pick: the link picker's latest finds (`targets`) and the
/// search they're for (`searching`). `error` says why a template couldn't
/// be used.
#[derive(Clone, Copy)]
pub(super) struct Menus {
    pub(super) offers: Offers,
    pub(super) links: Option<LinkSource>,
    pub(super) templates: Option<TemplateSource>,
    pub(super) targets: Signal<Vec<LinkTarget>>,
    pub(super) searching: Signal<u64>,
    pub(super) error: Signal<Option<String>>,
}

/// Answers the editor's ask (`seq`) for a `kind` menu at `place`: at once,
/// or, for the link picker, once typing pauses and the search is in (only
/// the latest search answers). Nothing, for a menu it doesn't offer.
pub(super) fn menu_for(menus: Menus, eval: Eval, seq: u64, kind: Kind, place: Place) {
    let Menus { offers, links, templates, mut targets, mut searching, .. } = menus;
    let menu = match kind {
        Kind::Slash => command_menu(&place, offers),
        Kind::Emoji => emoji_menu(place.query()),
        Kind::Format => format_menu(place.cell),
        Kind::Template => match templates {
            Some(templates) => template_menu(&templates.find(place.query())),
            None => return,
        },
        Kind::Link | Kind::Embed => {
            let embed = kind == Kind::Embed;
            let query = place.query().trim().to_owned();
            searching.set(seq);
            let Some(links) = links else {
                return;
            };
            if query.chars().count() > MAX_LINK_SEARCH {
                let _ = eval.send(ToJs::Menu { seq, menu: link_menu(&[], embed, false) });
                return;
            }
            spawn(async move {
                sleep(LINK_SEARCH_MS).await;
                if *searching.peek() != seq {
                    return;
                }
                let found = links.find(query).await;
                if *searching.peek() == seq {
                    let menu = link_menu(&found, embed, true);
                    targets.set(found);
                    let _ = eval.send(ToJs::Menu { seq, menu });
                }
            });
            return;
        }
    };
    let _ = eval.send(ToJs::Menu { seq, menu });
}

/// Answers a pick (`seq`) of the `index`th item in the `kind` menu at
/// `place` with what it does, or `None` for nothing: at once, or for a
/// template once its text is in.
pub(super) fn edit_for(menus: Menus, eval: Eval, seq: u64, kind: Kind, index: usize, place: Place) {
    let Menus { offers, links, templates, targets, mut error, .. } = menus;
    let edit = match kind {
        Kind::Slash => commands_at(&place, offers).get(index).map(|c| command_edit(&place, c)),
        Kind::Emoji if place.query().ends_with(':') => shortcode_edit(&place),
        Kind::Emoji => emoji::find(place.query(), emoji::MENU_LIMIT).get(index).map(|found| emoji_edit(&place, found)),
        Kind::Format => formats(place.cell).get(index).map(|f| format_edit_at(&place, *f)),
        Kind::Template => {
            let choice = templates.and_then(|t| t.find(place.query()).get(index).cloned());
            let (Some(templates), Some(choice)) = (templates, choice) else {
                let _ = eval.send(ToJs::Edit { seq, edit: None });
                return;
            };
            spawn(async move {
                let edit = match templates.text(choice.id).await {
                    Ok(body) => Some(template_edit(&place, &body)),
                    Err(err) => {
                        error.set(Some(format!("Couldn't use that template: {err}")));
                        None
                    }
                };
                let _ = eval.send(ToJs::Edit { seq, edit });
            });
            return;
        }
        Kind::Link | Kind::Embed => {
            let target = targets.peek().get(index).cloned();
            target.map(|target| {
                if let Some(links) = links {
                    links.picked(&target);
                }
                link_edit(&place, &target, kind == Kind::Embed)
            })
        }
    };
    let _ = eval.send(ToJs::Edit { seq, edit });
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::item::{ItemKind, ItemRef};
    use uuid::Uuid;

    const ALL: Offers = Offers { links: true, pictures: true, templates: true };

    fn place(text: &str, from: usize, to: usize) -> Place {
        Place { text: text.to_owned(), from, to, cell: false }
    }

    fn apply(text: &str, edit: &Edit) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut out = String::from_utf16(&units[..edit.start]).unwrap();
        out.push_str(&edit.insert);
        out.push_str(&String::from_utf16(&units[edit.end..]).unwrap());
        out
    }

    fn command(label: &str) -> &'static Command {
        commands::COMMANDS.iter().chain(commands::CELL_COMMANDS).find(|c| c.label == label).unwrap()
    }

    #[test]
    fn commands_are_found_by_what_follows_the_slash() {
        let found = commands_at(&place("intro /hea", 6, 10), ALL);
        assert_eq!(found.iter().map(|c| c.label).collect::<Vec<_>>(), ["Heading 1", "Heading 2", "Heading 3"]);
        // No pictures without somewhere to keep them, no links without a
        // source; in a cell, only what fits there.
        let none = Offers { links: false, pictures: false, templates: false };
        assert!(!commands_at(&place("/", 0, 1), none)
            .iter()
            .any(|c| c.action == Action::Image || c.action == Action::Template || c.action.links()));
        let cell = Place { cell: true, ..place("/che", 0, 4) };
        assert_eq!(commands_at(&cell, ALL).iter().map(|c| c.label).collect::<Vec<_>>(), ["Checkbox"]);
        let busy = Place { cell: true, ..place("Dune /che", 5, 9) };
        assert!(commands_at(&busy, ALL).is_empty());
    }

    #[test]
    fn a_command_makes_its_block_over() {
        let text = "Intro\n/h2";
        let edit = command_edit(&place(text, 6, 9), command("Heading 2"));
        assert_eq!(apply(text, &edit), "Intro\n## ");
        assert_eq!(edit.select, (9, 9));
        let code = command_edit(&place("Some text /code", 10, 15), command("Code block"));
        assert_eq!(apply("Some text /code", &code), "Some text\n\n```\n\n```");
        assert_eq!(code.select, (15, 15), "in the fence");
    }

    #[test]
    fn a_table_opens_as_a_grid_and_emoji_open_their_menu() {
        let edit = command_edit(&place("Fruit /table", 6, 12), command("Table"));
        let text = apply("Fruit /table", &edit);
        assert!(text.starts_with("Fruit\n\n|  |  |  |"), "{text}");
        assert_eq!(edit.then, Some(Then::Grid { at: 7 }));
        let edit = command_edit(&place("Party /emo", 6, 10), command("Emoji"));
        assert_eq!(apply("Party /emo", &edit), "Party :");
        assert_eq!(edit.then, Some(Then::Emoji { at: 6 }));
        let edit = command_edit(&place("/image", 0, 6), command("Image"));
        assert_eq!((apply("/image", &edit).as_str(), edit.then), ("", Some(Then::Picture)));
    }

    #[test]
    fn emoji_and_shortcodes() {
        let text = "Yay :tad";
        let tada = emoji::by_shortcode("tada").unwrap();
        let edit = emoji_edit(&place(text, 4, 8), tada);
        assert_eq!(apply(text, &edit), "Yay 🎉");
        // 🎉 is two UTF-16 units.
        assert_eq!(edit.select, (6, 6));
        let edit = shortcode_edit(&place("Yay :tada:", 4, 10)).unwrap();
        assert_eq!(apply("Yay :tada:", &edit), "Yay 🎉");
        assert!(shortcode_edit(&place("Yay :nope:", 4, 10)).is_none());
        assert!(emoji_menu("ta da").items.is_empty());
    }

    #[test]
    fn links_go_in_place_and_embeds_on_their_own() {
        let target = LinkTarget {
            item: ItemRef { kind: ItemKind::Page, id: Uuid::nil() },
            board_id: Uuid::nil(),
            space_id: Uuid::nil(),
            title: "Plan".into(),
            number: None,
            public: false,
            board_name: None,
        };
        let text = "See @pla here";
        let link = link_edit(&place(text, 4, 8), &target, false);
        assert_eq!(apply(text, &link), format!("See {} here", target.item.markdown()));
        let embed = link_edit(&place(text, 4, 8), &target, true);
        assert_eq!(apply(text, &embed), format!("See  here\n\n{}\n\n", target.item.embed_markdown()));
        assert_eq!(link_menu(&[], true, true).empty, Some("Nothing by that name you can embed here"));
        assert_eq!(link_menu(&[], false, false).empty, None, "still looking");
    }

    #[test]
    fn templates_open_their_picker_and_go_in_after_the_paragraph() {
        let edit = command_edit(&place("Notes /templ", 6, 12), command("Template"));
        assert_eq!(apply("Notes /templ", &edit), "Notes @");
        assert_eq!(edit.then, Some(Then::Template { at: 6 }));
        let body = "## Agenda\n\n- one\n";
        let text = "Notes @age";
        let edit = template_edit(&place(text, 6, 10), body);
        assert_eq!(apply(text, &edit), "Notes\n\n## Agenda\n\n- one");
        assert_eq!(edit.select, (23, 23), "at the end of the template");
        let alone = template_edit(&place("@", 0, 1), body);
        assert_eq!(apply("@", &alone), "## Agenda\n\n- one");
        assert!(template_menu(&[]).empty.is_some());
    }

    #[test]
    fn a_cell_with_only_the_command_is_empty() {
        assert!(cell_rest_empty("/che", 0, 4));
        assert!(cell_rest_empty("  /c ", 2, 4));
        assert!(!cell_rest_empty("Dune /che", 5, 9));
        assert!(!cell_rest_empty("/che more", 0, 4));
    }

    #[test]
    fn formats_toggle_on_the_selection() {
        let text = "a word here";
        let bold = format_edit_at(&place(text, 2, 6), Format::Bold);
        let made = apply(text, &bold);
        assert_eq!(made, "a **word** here");
        assert_eq!(bold.select, (4, 8));
        let unbold = format_edit_at(&place(&made, 4, 8), Format::Bold);
        assert_eq!(apply(&made, &unbold), text);
        assert_eq!(format_menu(true).items.len(), CELL_FORMATS.len());
    }
}
