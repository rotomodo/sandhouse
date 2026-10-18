//! Study spaces' flash cards: decks of front-and-back cards anyone who can
//! edit adds to, studied by flipping through them or by quiz.
//!
//! Each member's progress is their own, Leitner style: a card you get right
//! moves up a box and waits longer before coming back (`interval`); one you
//! miss goes back to box 1, due again at once. "Review" studies what's due
//! (and what you haven't seen); "all" goes through every card.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{page::PageSummary, user::PublicUser};

/// The highest box; a card there counts as learned.
pub const TOP_BOX: i16 = 5;

/// How long a card waits after being got right into `box_`.
pub fn interval(box_: i16) -> Duration {
    match box_ {
        ..=1 => Duration::days(1),
        2 => Duration::days(3),
        3 => Duration::days(7),
        4 => Duration::days(16),
        _ => Duration::days(35),
    }
}

/// Where a card goes after an answer: up a box when it's right (or into
/// box 1 the first time), back to box 1 when not.
pub fn next_box(current: Option<i16>, right: bool) -> i16 {
    match (current, right) {
        (_, false) => 1,
        (None, true) => 2,
        (Some(box_), true) => (box_ + 1).min(TOP_BOX),
    }
}

/// When a card is next due: missed ones at once, so the session that
/// missed them comes back round to them.
pub fn due_after(box_: i16, right: bool, now: DateTime<Utc>) -> DateTime<Utc> {
    if right { now + interval(box_) } else { now }
}

/// A deck, as its study space lists it, with the viewer's progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub description: String,
    pub cards: i64,
    /// Cards the viewer has due, plus those they haven't seen.
    pub due: i64,
    /// Cards the viewer has in the top box.
    pub learned: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: Uuid,
    pub front: String,
    pub back: String,
    /// The viewer's progress: `None` if they haven't studied it.
    pub progress: Option<CardProgress>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardProgress {
    pub box_: i16,
    pub due_at: DateTime<Utc>,
    pub reviews: i32,
    pub lapses: i32,
}

impl Card {
    /// Whether it's up for review at `now`: never studied, or due.
    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.progress.is_none_or(|progress| progress.due_at <= now)
    }
}

/// A deck in full: its cards, with the viewer's progress on each, and how
/// the board's members are getting on with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub id: Uuid,
    pub board_id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub description: String,
    pub cards: Vec<Card>,
    /// Everyone who's studied it or taken its quiz, most learned first.
    pub members: Vec<MemberProgress>,
    pub created_by: Option<PublicUser>,
    pub updated_at: DateTime<Utc>,
    pub trashed_at: Option<DateTime<Utc>>,
}

/// How one member is getting on with a deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberProgress {
    pub user: PublicUser,
    /// Cards they've studied at least once.
    pub seen: i64,
    /// Cards in the top box.
    pub learned: i64,
    /// Their latest quiz, as (right, out of).
    pub last_quiz: Option<(i16, i16)>,
    pub last_studied: Option<DateTime<Utc>>,
}

/// A study space's front page: its decks and its notes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudySpace {
    pub decks: Vec<DeckSummary>,
    pub notes: Vec<PageSummary>,
}

/// A deck in the board's trash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedDeck {
    pub id: Uuid,
    pub title: String,
    pub cards: i64,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}

pub const MAX_DECK_TITLE: usize = 120;
pub const MAX_DECK_DESCRIPTION: usize = 2000;
pub const MAX_FRONT: usize = 1000;
pub const MAX_BACK: usize = 2000;
/// Cards one paste can add.
pub const MAX_BULK: usize = 200;
/// Questions in a quiz, at most.
pub const QUIZ_LENGTH: usize = 10;

/// Checks a trimmed deck title and description. Both sides run it.
pub fn validate_deck(title: &str, description: &str) -> Result<(), String> {
    if title.is_empty() {
        return Err("give the deck a title".into());
    }
    if title.chars().count() > MAX_DECK_TITLE {
        return Err(format!("titles are at most {MAX_DECK_TITLE} characters"));
    }
    if description.chars().count() > MAX_DECK_DESCRIPTION {
        return Err(format!("descriptions are at most {MAX_DECK_DESCRIPTION} characters"));
    }
    Ok(())
}

/// Checks a trimmed card. Both sides run it.
pub fn validate_card(front: &str, back: &str) -> Result<(), String> {
    if front.is_empty() || back.is_empty() {
        return Err("a card needs a front and a back".into());
    }
    if front.chars().count() > MAX_FRONT {
        return Err(format!("fronts are at most {MAX_FRONT} characters"));
    }
    if back.chars().count() > MAX_BACK {
        return Err(format!("backs are at most {MAX_BACK} characters"));
    }
    Ok(())
}

/// Cards from pasted text, one per line: the front, then a tab, ` - `,
/// ` – `, ` — ` or `: `, then the back (the first of those on the line, so
/// a back can have more). Blank lines are skipped; lines with no separator
/// are the errors, by line number.
pub fn parse_bulk(text: &str) -> Result<Vec<(String, String)>, String> {
    const SEPARATORS: [&str; 5] = ["\t", " - ", " – ", " — ", ": "];
    let mut cards = Vec::new();
    let mut bad = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let split = SEPARATORS
            .iter()
            .filter_map(|sep| line.find(sep).map(|at| (at, sep.len())))
            .min_by_key(|(at, _)| *at)
            .map(|(at, len)| (line[..at].trim(), line[at + len..].trim()));
        match split {
            Some((front, back)) if validate_card(front, back).is_ok() => cards.push((front.to_owned(), back.to_owned())),
            _ => bad.push(n + 1),
        }
    }
    if !bad.is_empty() {
        let lines: Vec<String> = bad.iter().take(5).map(usize::to_string).collect();
        let more = if bad.len() > 5 { "…" } else { "" };
        return Err(format!(
            "line {}{more} needs a front and a back, split by a tab or \" - \"",
            lines.join(", ")
        ));
    }
    if cards.is_empty() {
        return Err("paste at least one card".into());
    }
    if cards.len() > MAX_BULK {
        return Err(format!("at most {MAX_BULK} cards at a time"));
    }
    Ok(cards)
}

/// Whether a typed answer matches: case, spaces and surrounding
/// punctuation don't count.
pub fn answer_matches(typed: &str, answer: &str) -> bool {
    let norm = |s: &str| -> String {
        let words: Vec<String> = s
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
            .filter(|word| !word.is_empty())
            .collect();
        words.join(" ")
    };
    let typed = norm(typed);
    !typed.is_empty() && typed == norm(answer)
}

/// A small, seedable shuffle (xorshift), so the browser can shuffle with
/// no randomness crate: good enough for card order, not for secrets.
pub fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed | 1;
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
}

/// One multiple-choice question: a card's front, and its back among up to
/// three other cards' backs.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub card: Uuid,
    pub prompt: String,
    pub choices: Vec<String>,
    /// Which choice is right.
    pub answer: usize,
}

/// A quiz from the deck's cards: up to `QUIZ_LENGTH` of them, those the
/// viewer knows least first, each with up to four choices. Cards whose
/// back is the same as another's only offer distinct choices. `None` with
/// fewer than two distinct backs, which can't make a question.
pub fn quiz(cards: &[Card], seed: u64) -> Option<Vec<Question>> {
    let mut backs: Vec<&str> = cards.iter().map(|card| card.back.as_str()).collect();
    backs.sort_unstable();
    backs.dedup();
    if backs.len() < 2 {
        return None;
    }
    let mut picked: Vec<&Card> = cards.iter().collect();
    shuffle(&mut picked, seed);
    // Least known first: unseen and box 1 before what's learned.
    picked.sort_by_key(|card| card.progress.map_or(0, |progress| progress.box_));
    picked.truncate(QUIZ_LENGTH);

    let mut questions = Vec::with_capacity(picked.len());
    for (n, card) in picked.into_iter().enumerate() {
        let mut others: Vec<&str> = backs.iter().copied().filter(|back| *back != card.back).collect();
        shuffle(&mut others, seed.wrapping_add(n as u64 * 7919));
        others.truncate(3);
        let mut choices: Vec<String> = others.into_iter().map(str::to_owned).collect();
        choices.push(card.back.clone());
        shuffle(&mut choices, seed.wrapping_mul(31).wrapping_add(n as u64));
        let answer = choices.iter().position(|choice| *choice == card.back).unwrap_or(0);
        questions.push(Question { card: card.id, prompt: card.front.clone(), choices, answer });
    }
    Some(questions)
}

/// How many cards later a missed card comes back round, studying.
pub const RETRY_GAP: usize = 3;

/// One go through a deck, flipping cards: what's left, in order, and how
/// it's gone. A missed card comes back `RETRY_GAP` cards later (or last),
/// until it's got right; the session's over when every card has been.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// Indexes into the deck's cards, the one showing first.
    queue: Vec<usize>,
    total: usize,
    done: usize,
    misses: usize,
    /// Cards missed at least once.
    missed: Vec<usize>,
}

impl Session {
    /// Every card with `all`, or else those due at `now` (and those not
    /// seen yet), in the deck's order.
    pub fn new(cards: &[Card], all: bool, now: DateTime<Utc>) -> Self {
        let queue: Vec<usize> = (0..cards.len()).filter(|&n| all || cards[n].is_due(now)).collect();
        Self { total: queue.len(), queue, ..Self::default() }
    }

    /// Puts what's left in a new order (the card showing too).
    pub fn shuffle(&mut self, seed: u64) {
        shuffle(&mut self.queue, seed);
    }

    /// Puts what's left back in the deck's order.
    pub fn unshuffle(&mut self) {
        self.queue.sort_unstable();
        self.queue.dedup();
    }

    /// The card showing, as an index into the deck's cards.
    pub fn current(&self) -> Option<usize> {
        self.queue.first().copied()
    }

    /// The card showing was got right, and is done with, or missed, and
    /// comes back round.
    pub fn answer(&mut self, right: bool) {
        if self.queue.is_empty() {
            return;
        }
        let card = self.queue.remove(0);
        if right {
            self.done += 1;
            return;
        }
        self.misses += 1;
        if !self.missed.contains(&card) {
            self.missed.push(card);
        }
        let at = RETRY_GAP.min(self.queue.len());
        self.queue.insert(at, card);
    }

    /// Cards in the session.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Cards got right, and so done with.
    pub fn done(&self) -> usize {
        self.done
    }

    /// Times a card was missed.
    pub fn misses(&self) -> usize {
        self.misses
    }

    /// Cards got right the first time they came up.
    pub fn first_time(&self) -> usize {
        self.done.saturating_sub(self.missed.iter().filter(|card| !self.queue.contains(card)).count())
    }

    pub fn is_over(&self) -> bool {
        self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(n: u128, front: &str, back: &str, box_: Option<i16>) -> Card {
        Card {
            id: Uuid::from_u128(n),
            front: front.into(),
            back: back.into(),
            progress: box_.map(|box_| CardProgress { box_, due_at: Utc::now(), reviews: 1, lapses: 0 }),
        }
    }

    #[test]
    fn boxes_go_up_when_right_and_back_when_wrong() {
        assert_eq!(next_box(None, true), 2);
        assert_eq!(next_box(None, false), 1);
        assert_eq!(next_box(Some(3), true), 4);
        assert_eq!(next_box(Some(TOP_BOX), true), TOP_BOX);
        assert_eq!(next_box(Some(4), false), 1);
        let now = Utc::now();
        assert_eq!(due_after(1, false, now), now);
        assert!(due_after(3, true, now) > due_after(2, true, now));
    }

    #[test]
    fn pasted_cards_split_on_the_first_separator() {
        let cards = parse_bulk("mitosis - cell division\n\nATP\tenergy - the cell's currency\nosmosis: water moving").unwrap();
        assert_eq!(
            cards,
            [
                ("mitosis".to_owned(), "cell division".to_owned()),
                ("ATP".to_owned(), "energy - the cell's currency".to_owned()),
                ("osmosis".to_owned(), "water moving".to_owned()),
            ]
        );
        assert!(parse_bulk("no separator\nok - fine").unwrap_err().contains("line 1"));
        assert!(parse_bulk("  \n").is_err());
        assert!(parse_bulk(" - back only").is_err());
    }

    #[test]
    fn typed_answers_forgive_case_and_punctuation() {
        assert!(answer_matches("  Cell division. ", "cell division"));
        assert!(answer_matches("ATP!", "atp"));
        assert!(!answer_matches("", "atp"));
        assert!(!answer_matches("cell", "cell division"));
    }

    #[test]
    fn shuffles_keep_everything() {
        let mut items: Vec<u32> = (0..20).collect();
        shuffle(&mut items, 42);
        let mut sorted = items.clone();
        sorted.sort();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
        assert_ne!(items, sorted);
    }

    #[test]
    fn quizzes_ask_the_least_known_with_the_right_answer_among_the_choices() {
        let cards = vec![
            card(1, "a", "A", Some(TOP_BOX)),
            card(2, "b", "B", None),
            card(3, "c", "C", Some(1)),
            card(4, "d", "D", Some(3)),
            card(5, "e", "E", Some(2)),
        ];
        let questions = quiz(&cards, 7).unwrap();
        assert_eq!(questions.len(), 5);
        assert_eq!(questions[0].prompt, "b");
        assert_eq!(questions.last().unwrap().prompt, "a");
        for question in &questions {
            assert_eq!(question.choices.len(), 4);
            let card = cards.iter().find(|card| card.id == question.card).unwrap();
            assert_eq!(question.choices[question.answer], card.back);
        }
        assert!(quiz(&[card(1, "a", "same", None), card(2, "b", "same", None)], 1).is_none());
        let two = quiz(&[card(1, "a", "A", None), card(2, "b", "B", None)], 1).unwrap();
        assert_eq!(two[0].choices.len(), 2);
    }

    #[test]
    fn sessions_bring_missed_cards_back_round() {
        let now = Utc::now();
        let mut cards: Vec<Card> = (0..5).map(|n| card(n, "f", "b", None)).collect();
        // One not due yet: left out unless studying them all.
        cards[1].progress = Some(CardProgress { box_: 3, due_at: now + Duration::days(2), reviews: 2, lapses: 0 });
        assert_eq!(Session::new(&cards, true, now).total(), 5);
        let mut session = Session::new(&cards, false, now);
        assert_eq!((session.total(), session.current()), (4, Some(0)));

        session.answer(false);
        // Missed: back after three others.
        assert_eq!(session.queue, [2, 3, 4, 0]);
        session.answer(true);
        session.answer(false);
        assert_eq!(session.queue, [4, 0, 3]);
        for _ in 0..3 {
            session.answer(true);
        }
        assert!(session.is_over());
        assert_eq!((session.done(), session.misses(), session.first_time()), (4, 2, 2));

        // Shuffled and back, nothing's lost.
        let mut session = Session::new(&cards, true, now);
        session.shuffle(9);
        session.unshuffle();
        assert_eq!(session.queue, [0, 1, 2, 3, 4]);
        session.answer(false);
        assert_eq!(session.first_time(), 0);
    }
}
