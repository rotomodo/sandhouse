//! Suggesting who to @mention while writing in a channel
//! (`channel::ChannelView`): typing `@` and the start of a name lists the
//! channel's people whose username starts with it. Arrow keys move through
//! the list, Enter or Tab (or a click) puts the name in, Esc closes it. The
//! server works out who was mentioned from the text alone
//! (`models::channel::ChannelMessage::mentioned`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::components::Avatar;
use models::user::PublicUser;

/// The most names listed at once.
const LIMIT: usize = 6;

/// Where the cursor is in the box whose id is sent, in UTF-16 units as the
/// browser counts; -1 without the box.
const CARET: &str = "return document.getElementById(await dioxus.recv())?.selectionStart ?? -1;";

/// Puts the cursor of the box whose id is sent where it's told (UTF-16
/// units, sent next), once the new text is in.
const PUT_CARET: &str = "const id = await dioxus.recv();
const at = await dioxus.recv();
requestAnimationFrame(() => {
    const el = document.getElementById(id);
    if (el) { el.focus(); el.setSelectionRange(at, at); }
});";

/// Where the cursor is in the box `input` (its id), in UTF-16 units; -1
/// if it can't be told.
pub(super) async fn caret(input: &str) -> i64 {
    let eval = document::eval(CARET);
    if eval.send(input).is_err() {
        return -1;
    }
    eval.join::<i64>().await.unwrap_or(-1)
}

/// An `@name` being typed: where its `@` is and where the cursor is (byte
/// offsets into the text), and the name so far.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Typed {
    pub start: usize,
    pub end: usize,
    pub query: String,
}

/// The `@name` the cursor (`caret`, in UTF-16 units) is at the end of in
/// `text`, if it's at one: an `@` at the start or after a space or
/// punctuation, then only what a username is made of.
pub(super) fn typed(text: &str, caret: i64) -> Option<Typed> {
    let end = byte_at(text, usize::try_from(caret).ok()?);
    let before = &text[..end];
    let at = before.rfind('@')?;
    let query = &before[at + 1..];
    let fits = query.len() <= 30 && query.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let starts = before[..at].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '@'));
    (fits && starts).then(|| Typed { start: at, end, query: query.to_owned() })
}

/// The byte offset of the UTF-16 offset `units` in `text` (the end, past
/// it).
fn byte_at(text: &str, units: usize) -> usize {
    let mut counted = 0;
    for (at, c) in text.char_indices() {
        if counted >= units {
            return at;
        }
        counted += c.len_utf16();
    }
    text.len()
}

/// Who `query` could be: `people` with a username starting with it (any
/// case), but `me`, at most `LIMIT`, in the order given.
pub(super) fn candidates(people: &[PublicUser], query: &str, me: Uuid) -> Vec<PublicUser> {
    let query = query.to_ascii_lowercase();
    people
        .iter()
        .filter(|person| person.id != me)
        .filter(|person| person.username.as_deref().is_some_and(|name| name.to_ascii_lowercase().starts_with(&query)))
        .take(LIMIT)
        .cloned()
        .collect()
}

/// `text` with the `@name` being typed made `username`'s, and a space after;
/// and where the cursor goes, in UTF-16 units.
pub(super) fn complete(text: &str, typed: &Typed, username: &str) -> (String, usize) {
    let head = format!("{}@{username} ", &text[..typed.start]);
    let caret = head.encode_utf16().count();
    (format!("{head}{}", &text[typed.end..]), caret)
}

/// Moves the cursor of the box `input` (its id) to `caret` (UTF-16 units).
pub(super) fn put_caret(input: &str, caret: usize) {
    let eval = document::eval(PUT_CARET);
    let _ = eval.send(input);
    let _ = eval.send(caret);
}

/// The names to choose from, over the message box. Pressing one keeps the
/// box's focus.
#[component]
pub(super) fn MentionList(people: Vec<PublicUser>, picked: usize, onpick: EventHandler<usize>) -> Element {
    rsx! {
        ul { class: "ch-suggest", role: "listbox", "aria-label": "People to mention",
            for (i, person) in people.into_iter().enumerate() {
                li {
                    key: "{person.id}",
                    class: if i == picked { "ch-suggest-item ch-suggest-on" } else { "ch-suggest-item" },
                    role: "option",
                    "aria-selected": i == picked,
                    onmousedown: move |evt: MouseEvent| evt.prevent_default(),
                    onclick: move |_| onpick.call(i),
                    Avatar { user_id: person.id, url: person.avatar_url.clone(), size: 22 }
                    span { class: "ch-suggest-name", "{person.display_name()}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_being_typed_after_an_at_sign() {
        assert_eq!(typed("hi @an", 6), Some(Typed { start: 3, end: 6, query: "an".into() }));
        assert_eq!(typed("@", 1), Some(Typed { start: 0, end: 1, query: String::new() }));
        // The cursor's in the middle of the text.
        assert_eq!(typed("@an there", 3).map(|typed| typed.query), Some("an".into()));
        assert!(typed("hi @an there", 12).is_none());
        assert!(typed("ana@ex", 6).is_none());
        // UTF-16 units: the emoji is two.
        assert_eq!(typed("👋 @b", 5).map(|typed| (typed.start, typed.query)), Some((5, "b".into())));
    }

    #[test]
    fn completing_puts_the_name_in_with_a_space() {
        let text = "hi @an, see";
        let at = typed(text, 6).unwrap();
        assert_eq!(complete(text, &at, "Ana"), ("hi @Ana , see".to_owned(), 8));
    }

    #[test]
    fn candidates_start_with_what_was_typed() {
        let person = |id: u128, name: &str| PublicUser {
            id: Uuid::from_u128(id),
            username: Some(name.into()),
            avatar_url: None,
        };
        let people = [person(1, "Ana"), person(2, "andre"), person(3, "ben"), person(9, "anne")];
        let names = |found: Vec<PublicUser>| found.into_iter().map(|p| p.username.unwrap()).collect::<Vec<_>>();
        assert_eq!(names(candidates(&people, "AN", Uuid::from_u128(9))), ["Ana", "andre"]);
        assert_eq!(names(candidates(&people, "", Uuid::from_u128(1))).len(), 3);
    }
}
