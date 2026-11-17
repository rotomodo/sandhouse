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

use serde_json::Value;

use super::diagram::{self, DiagramDoc};
use super::space_doc::{DocError, Field, Kind, Shape, parse_as, render_as};
use super::user::PublicUser;
use crate::text::Invalid;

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

/// Your standing on a deck, as its study space shows it: how many of its
/// cards you've studied and aren't due yet (the rest are to study), and
/// how many you've learned.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckStanding {
    pub deck: Uuid,
    pub waiting: i64,
    pub learned: i64,
}

/// Your latest score on a saved quiz, and how many times anyone has
/// finished it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuizScore {
    pub quiz: Uuid,
    /// As (right, out of).
    pub last_score: Option<(i16, i16)>,
    pub taken: i64,
}

/// What's kept of you in a study space beside its documents: your standing
/// on each deck and your quiz scores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceRecords {
    pub decks: Vec<DeckStanding>,
    pub quizzes: Vec<QuizScore>,
}

/// What's kept beside a deck's document: your progress on each card (by
/// its id; rows for cards since deleted too), how the board's members are
/// getting on, and your scores on its quizzes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckRecords {
    pub cards: Vec<(String, CardProgress)>,
    pub members: Vec<MemberProgress>,
    pub quizzes: Vec<QuizScore>,
}

/// A card. Each side is Markdown (pictures included, as links to
/// `card_image_url`s), and may have a drawing as well.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// Its id in its deck's document (`CardFile::id`).
    pub id: String,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub front_diagram: Option<DiagramDoc>,
    #[serde(default)]
    pub back_diagram: Option<DiagramDoc>,
    /// The viewer's progress: `None` if they haven't studied it.
    pub progress: Option<CardProgress>,
}

/// A card as it's written or changed: both sides, each Markdown and maybe
/// a drawing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardInput {
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub front_diagram: Option<DiagramDoc>,
    #[serde(default)]
    pub back_diagram: Option<DiagramDoc>,
}

impl CardInput {
    /// Just text, as a pasted list or an AI assistant writes it.
    pub fn text(front: impl Into<String>, back: impl Into<String>) -> Self {
        CardInput { front: front.into(), back: back.into(), ..Self::default() }
    }

    /// The text trimmed, and drawings with nothing in them dropped.
    pub fn trimmed(self) -> Self {
        let drawn = |doc: Option<DiagramDoc>| doc.filter(|doc| !doc.shapes.is_empty() || !doc.edges.is_empty());
        CardInput {
            front: self.front.trim().to_owned(),
            back: self.back.trim().to_owned(),
            front_diagram: drawn(self.front_diagram),
            back_diagram: drawn(self.back_diagram),
        }
    }

    /// Checks a trimmed card: each side needs text or a drawing, and
    /// neither can be too big. Both sides run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        let front = !self.front.is_empty() || self.front_diagram.is_some();
        let back = !self.back.is_empty() || self.back_diagram.is_some();
        if !front || !back {
            return Err("a card needs something on the front and the back".into());
        }
        check_lengths(&self.front, &self.back)?;
        for doc in [&self.front_diagram, &self.back_diagram].into_iter().flatten() {
            if doc.shapes.len() > MAX_CARD_SHAPES {
                return Err(Invalid(format!("a card's drawing holds at most {MAX_CARD_SHAPES} shapes")));
            }
            doc.validate()?;
        }
        Ok(())
    }

    pub fn into_card(self, id: String, progress: Option<CardProgress>) -> Card {
        Card {
            id,
            front: self.front,
            back: self.back,
            front_diagram: self.front_diagram,
            back_diagram: self.back_diagram,
            progress,
        }
    }
}

impl From<&Card> for CardInput {
    fn from(card: &Card) -> Self {
        CardInput {
            front: card.front.clone(),
            back: card.back.clone(),
            front_diagram: card.front_diagram.clone(),
            back_diagram: card.back_diagram.clone(),
        }
    }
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

/// A deck in full, as the app shows it: its document's cards, with the
/// viewer's progress on each, and how the board's members are getting on
/// with it (`DeckRecords`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub description: String,
    pub cards: Vec<Card>,
    /// Everyone who's studied it or taken its quiz, most learned first.
    pub members: Vec<MemberProgress>,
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

pub const MAX_DECK_TITLE: usize = 120;
pub const MAX_DECK_DESCRIPTION: usize = 2000;
pub const MAX_FRONT: usize = 5000;
pub const MAX_BACK: usize = 10000;
/// Shapes in one side's drawing, at most: a card is small.
pub const MAX_CARD_SHAPES: usize = 300;
/// The most cards a deck holds.
pub const MAX_CARDS: usize = 2000;
/// Pictures one person can put on cards in an hour.
pub const CARD_IMAGE_HOURLY_LIMIT: i64 = 60;
/// How big a card's picture is kept, on its longer side.
pub const CARD_IMAGE_SIDE: u32 = 1600;
/// Where a card's picture is served from; Markdown may show pictures from
/// here as well as from https (the `markdown` crate).
pub const CARD_IMAGE_PATH: &str = "/api/card-images/";

/// A picture `width` by `height` as it's kept (`CARD_IMAGE_SIDE` a side at
/// most, its shape kept), for the size its Markdown gives it before the
/// upload's done (`files::picture_size`).
pub fn card_image_size(width: u32, height: u32) -> (u32, u32) {
    let side = CARD_IMAGE_SIDE;
    if width <= side && height <= side {
        return (width, height);
    }
    let scale = f64::from(side) / f64::from(width.max(height));
    let fit = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

pub fn card_image_url(id: Uuid) -> String {
    format!("{CARD_IMAGE_PATH}{id}")
}

/// The picture a `/api/card-images/<id>` address is, written exactly so.
pub fn card_image_id(url: &str) -> Option<Uuid> {
    url.strip_prefix(CARD_IMAGE_PATH).filter(|id| id.len() == 36).and_then(|id| Uuid::parse_str(id).ok())
}

/// The uploaded pictures Markdown shows (`![](/api/card-images/<id>)`),
/// each once, in order.
pub fn card_images_in(markdown: &str) -> Vec<Uuid> {
    use pulldown_cmark::{Event, Parser, Tag};
    let mut ids: Vec<Uuid> = Vec::new();
    for event in Parser::new_ext(markdown, crate::wiki::MARKDOWN) {
        if let Event::Start(Tag::Image { dest_url, .. }) = event
            && let Some(id) = card_image_id(&dest_url)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}
/// Cards one paste can add.
pub const MAX_BULK: usize = 200;
/// Questions in a quiz made from the cards (a quick one, or one saved), unless
/// asked for another number.
pub const QUIZ_LENGTH: usize = 10;

/// Checks a trimmed deck title and description. Both sides run it.
/// A deck as a space document (`models::space_doc`), as it's read and
/// written whole: a `.sdek` file. Cards keep their ids (a card's progress
/// is kept by its id), so an edit is matched to the card it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeckFile {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub cards: Vec<CardFile>,
}

/// A card in a `DeckFile`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardFile {
    /// Given one if it hasn't (`space_doc::fill_ids`).
    pub id: String,
    #[serde(default)]
    pub front: String,
    #[serde(default)]
    pub back: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_diagram: Option<DiagramDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_diagram: Option<DiagramDoc>,
}

impl DeckFile {
    /// Adds copies of `from`'s cards that this deck doesn't have already
    /// (the same front, back and drawings) to its end, in order, each with
    /// an id of its own: how many. Progress on them isn't copied.
    pub fn copy_cards(&mut self, from: &DeckFile) -> usize {
        let mut copied = 0;
        for card in &from.cards {
            let input = card.input();
            if !self.cards.iter().any(|there| there.input() == input) {
                self.cards.push(CardFile { id: super::space_doc::new_id(), ..card.clone() });
                copied += 1;
            }
        }
        copied
    }
}

impl CardFile {
    pub fn input(&self) -> CardInput {
        CardInput {
            front: self.front.clone(),
            back: self.back.clone(),
            front_diagram: self.front_diagram.clone(),
            back_diagram: self.back_diagram.clone(),
        }
    }

    /// As `CardInput::trimmed`: the text trimmed, empty drawings dropped.
    pub fn trimmed(self) -> Self {
        let input = CardInput {
            front: self.front,
            back: self.back,
            front_diagram: self.front_diagram,
            back_diagram: self.back_diagram,
        };
        let CardInput { front, back, front_diagram, back_diagram } = input.trimmed();
        CardFile { id: self.id, front, back, front_diagram, back_diagram }
    }
}

static CARD_DRAWING: Shape = Shape {
    fields: &[
        ("shapes", Field::List { id: "id", max: MAX_CARD_SHAPES, item: &diagram::SHAPE_FIELDS }),
        ("edges", Field::List { id: "id", max: diagram::MAX_EDGES, item: &diagram::EDGE_FIELDS }),
    ],
};

static CARD_SHAPE: Shape = Shape {
    fields: &[
        ("front", Field::Text { max: MAX_FRONT }),
        ("back", Field::Text { max: MAX_BACK }),
        ("front_diagram", Field::Object(&CARD_DRAWING)),
        ("back_diagram", Field::Object(&CARD_DRAWING)),
    ],
};

static DECK_SHAPE: Shape = Shape {
    fields: &[
        ("title", Field::Text { max: MAX_DECK_TITLE }),
        ("description", Field::Text { max: MAX_DECK_DESCRIPTION }),
        ("cards", Field::List { id: "id", max: MAX_CARDS, item: &CARD_SHAPE }),
    ],
};

/// Decks, as a kind of space document.
pub struct DeckKind;

pub static DECK: DeckKind = DeckKind;

impl Kind for DeckKind {
    fn name(&self) -> &'static str {
        "deck"
    }

    fn extension(&self) -> &'static str {
        "sdek"
    }

    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        &[crate::space::SpaceKind::Study]
    }

    fn shape(&self) -> &'static Shape {
        &DECK_SHAPE
    }

    fn parse(&self, value: Value) -> Result<Value, DocError> {
        parse_as(value, |deck: &mut DeckFile| {
            deck.title = deck.title.trim().to_owned();
            deck.description = deck.description.trim().to_owned();
            validate_deck(&deck.title, &deck.description)?;
            if deck.cards.len() > MAX_CARDS {
                return Err(Invalid(format!("a deck holds at most {MAX_CARDS} cards")));
            }
            deck.cards = std::mem::take(&mut deck.cards).into_iter().map(CardFile::trimmed).collect();
            deck.cards.iter().try_for_each(|card| card.input().validate())
        })
    }

    fn render(&self, value: &Value) -> String {
        render_as::<DeckFile>(value)
    }

    fn title(&self, value: &Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    fn plain_text(&self, value: &Value) -> String {
        let mut text = vec![value["title"].as_str(), value["description"].as_str()];
        for card in value["cards"].as_array().into_iter().flatten() {
            text.extend([card["front"].as_str(), card["back"].as_str()]);
        }
        text.into_iter().flatten().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    fn item_ids(&self, value: &Value) -> Vec<String> {
        let cards = value["cards"].as_array().into_iter().flatten();
        cards.filter_map(|card| card["id"].as_str().map(str::to_owned)).collect()
    }

    fn size(&self, value: &Value) -> i32 {
        value["cards"].as_array().map_or(0, |cards| i32::try_from(cards.len()).unwrap_or(i32::MAX))
    }
}

pub fn validate_deck(title: &str, description: &str) -> Result<(), Invalid> {
    if title.is_empty() {
        return Err("give the deck a title".into());
    }
    if title.chars().count() > MAX_DECK_TITLE {
        return Err(Invalid(format!("titles are at most {MAX_DECK_TITLE} characters")));
    }
    if description.chars().count() > MAX_DECK_DESCRIPTION {
        return Err(Invalid(format!("descriptions are at most {MAX_DECK_DESCRIPTION} characters")));
    }
    Ok(())
}

/// Checks a trimmed card with only text on it. Both sides run it.
pub fn validate_card(front: &str, back: &str) -> Result<(), Invalid> {
    if front.is_empty() || back.is_empty() {
        return Err("a card needs a front and a back".into());
    }
    check_lengths(front, back)
}

fn check_lengths(front: &str, back: &str) -> Result<(), Invalid> {
    if front.chars().count() > MAX_FRONT {
        return Err(Invalid(format!("fronts are at most {MAX_FRONT} characters")));
    }
    if back.chars().count() > MAX_BACK {
        return Err(Invalid(format!("backs are at most {MAX_BACK} characters")));
    }
    Ok(())
}

/// Cards from pasted text, one per line: the front, then a tab, ` - `,
/// ` – `, ` — ` or `: `, then the back (the first of those on the line, so
/// a back can have more). Blank lines are skipped; lines with no separator
/// are the errors, by line number.
pub fn parse_bulk(text: &str) -> Result<Vec<(String, String)>, Invalid> {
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
            Some((front, back)) if validate_card(front, back).is_ok() => {
                cards.push((front.to_owned(), back.to_owned()))
            }
            _ => bad.push(n + 1),
        }
    }
    if !bad.is_empty() {
        let lines: Vec<String> = bad.iter().take(5).map(usize::to_string).collect();
        let more = if bad.len() > 5 { "…" } else { "" };
        return Err(Invalid(format!(
            "line {}{more} needs a front and a back, split by a tab or \" - \"",
            lines.join(", ")
        )));
    }
    if cards.is_empty() {
        return Err("paste at least one card".into());
    }
    if cards.len() > MAX_BULK {
        return Err(Invalid(format!("at most {MAX_BULK} cards at a time")));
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

/// A quiz from the deck's cards: up to `length` of them, those the viewer
/// knows least first, each a card's front with its back among up to three
/// other cards' backs. Cards whose back is the same as another's only
/// offer distinct choices; cards whose back is only a drawing are left
/// out, having no text to choose. `None` with fewer than two distinct
/// backs, which can't make a question.
pub fn quiz(cards: &[Card], seed: u64, length: usize) -> Option<Vec<QuizQuestion>> {
    let cards: Vec<&Card> = cards.iter().filter(|card| !card.back.is_empty()).collect();
    let mut backs: Vec<&str> = cards.iter().map(|card| card.back.as_str()).collect();
    backs.sort_unstable();
    backs.dedup();
    if backs.len() < 2 {
        return None;
    }
    let mut picked: Vec<&Card> = cards;
    shuffle(&mut picked, seed);
    // Least known first: unseen and box 1 before what's learned.
    picked.sort_by_key(|card| card.progress.map_or(0, |progress| progress.box_));
    picked.truncate(length);

    let mut questions = Vec::with_capacity(picked.len());
    for (n, card) in picked.into_iter().enumerate() {
        let mut others: Vec<&str> = backs.iter().copied().filter(|back| *back != card.back).collect();
        shuffle(&mut others, seed.wrapping_add(n as u64 * 7919));
        others.truncate(3);
        let mut choices: Vec<String> = others.into_iter().map(str::to_owned).collect();
        choices.push(card.back.clone());
        shuffle(&mut choices, seed.wrapping_mul(31).wrapping_add(n as u64));
        let answer = choices.iter().position(|choice| *choice == card.back).unwrap_or(0);
        questions.push(QuizQuestion {
            prompt: card.front.clone(),
            prompt_diagram: card.front_diagram.clone(),
            choices,
            answer,
            explanation: String::new(),
        });
    }
    Some(questions)
}

/// Questions in a saved quiz, at most.
pub const MAX_QUIZ_QUESTIONS: usize = 100;

/// Checks a finished quiz's score, `correct` of `total`: for a saved quiz
/// (`saved`), up to `MAX_QUIZ_QUESTIONS` questions; for a quick one made
/// from the cards, up to `QUIZ_LENGTH`.
pub fn validate_score(saved: bool, correct: i16, total: i16) -> Result<(), Invalid> {
    let most = if saved { MAX_QUIZ_QUESTIONS } else { QUIZ_LENGTH };
    let fits = total > 0 && total as usize <= most && (0..=total).contains(&correct);
    if fits { Ok(()) } else { Err("that isn't a score this quiz could have".into()) }
}
pub const MAX_QUIZ_TITLE: usize = 120;
/// Choices a question offers, at most.
pub const MAX_CHOICES: usize = 6;
pub const MAX_CHOICE: usize = 1000;
pub const MAX_EXPLANATION: usize = 2000;
/// Questions a saved quiz made from a deck's cards asks, unless asked for
/// another number.
pub const GENERATED_QUIZ_LENGTH: usize = 10;
/// An imported quiz's title, when what's imported doesn't give one.
pub const IMPORTED_QUIZ_TITLE: &str = "Imported quiz";

/// One question of a quiz. The prompt and each choice are Markdown. With
/// two or more choices it's multiple choice (or the answer typed, if the
/// person would rather); with one, that's the answer, to be typed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuizQuestion {
    pub prompt: String,
    #[serde(default)]
    pub prompt_diagram: Option<DiagramDoc>,
    pub choices: Vec<String>,
    /// Which choice is right.
    #[serde(default)]
    pub answer: usize,
    /// Why, shown once it's answered. May be empty.
    #[serde(default)]
    pub explanation: String,
}

impl QuizQuestion {
    /// Text trimmed, empty choices dropped (the answer still pointing at
    /// the same one), and an empty drawing dropped.
    pub fn trimmed(self) -> Self {
        let mut answer = self.answer;
        let mut choices = Vec::with_capacity(self.choices.len());
        for (n, choice) in self.choices.into_iter().enumerate() {
            let choice = choice.trim().to_owned();
            if choice.is_empty() {
                if n < self.answer {
                    answer = answer.saturating_sub(1);
                }
                continue;
            }
            choices.push(choice);
        }
        QuizQuestion {
            prompt: self.prompt.trim().to_owned(),
            prompt_diagram: self.prompt_diagram.filter(|doc| !doc.shapes.is_empty() || !doc.edges.is_empty()),
            choices,
            answer,
            explanation: self.explanation.trim().to_owned(),
        }
    }

    /// Checks a trimmed question.
    pub fn validate(&self) -> Result<(), Invalid> {
        if self.prompt.is_empty() && self.prompt_diagram.is_none() {
            return Err("a question needs something to ask".into());
        }
        if self.prompt.chars().count() > MAX_FRONT {
            return Err(Invalid(format!("questions are at most {MAX_FRONT} characters")));
        }
        if self.choices.is_empty() {
            return Err("a question needs an answer".into());
        }
        if self.choices.len() > MAX_CHOICES {
            return Err(Invalid(format!("a question has at most {MAX_CHOICES} choices")));
        }
        if self.choices.iter().any(|choice| choice.chars().count() > MAX_CHOICE) {
            return Err(Invalid(format!("choices are at most {MAX_CHOICE} characters")));
        }
        if self.answer >= self.choices.len() {
            return Err("say which choice is right".into());
        }
        let mut distinct: Vec<&str> = self.choices.iter().map(String::as_str).collect();
        distinct.sort_unstable();
        distinct.dedup();
        if distinct.len() < self.choices.len() {
            return Err("two choices are the same".into());
        }
        if self.explanation.chars().count() > MAX_EXPLANATION {
            return Err(Invalid(format!("explanations are at most {MAX_EXPLANATION} characters")));
        }
        if let Some(doc) = &self.prompt_diagram {
            if doc.shapes.len() > MAX_CARD_SHAPES {
                return Err(Invalid(format!("a question's drawing holds at most {MAX_CARD_SHAPES} shapes")));
            }
            doc.validate()?;
        }
        Ok(())
    }

    /// Whether the answer is typed: there's nothing else to choose.
    pub fn is_typed(&self) -> bool {
        self.choices.len() < 2
    }

    /// The right answer's text.
    pub fn right_answer(&self) -> &str {
        self.choices.get(self.answer).map_or("", String::as_str)
    }
}

/// A quiz as it's written, imported or changed; and as a space document
/// (`QUIZ`), its `.squiz` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuizInput {
    pub title: String,
    pub questions: Vec<QuizQuestion>,
}

impl QuizInput {
    pub fn trimmed(self) -> Self {
        QuizInput {
            title: self.title.trim().to_owned(),
            questions: self.questions.into_iter().map(QuizQuestion::trimmed).collect(),
        }
    }

    /// Checks a trimmed quiz; a bad question is named by its number. Both
    /// sides run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_quiz_title(&self.title)?;
        if self.questions.is_empty() {
            return Err("a quiz needs at least one question".into());
        }
        if self.questions.len() > MAX_QUIZ_QUESTIONS {
            return Err(Invalid(format!("a quiz has at most {MAX_QUIZ_QUESTIONS} questions")));
        }
        for (n, question) in self.questions.iter().enumerate() {
            question.validate().map_err(|err| format!("question {}: {err}", n + 1))?;
        }
        Ok(())
    }
}

static QUIZ_SHAPE: Shape = Shape { fields: &[("title", Field::Text { max: MAX_QUIZ_TITLE })] };

/// A deck's saved quizzes, as a kind of space document. Each belongs to
/// its deck (`space_docs.parent_id`). Its questions change as a whole, as
/// the quiz editor saves them: the last save wins.
pub struct QuizKind;

pub static QUIZ: QuizKind = QuizKind;

impl Kind for QuizKind {
    fn name(&self) -> &'static str {
        "quiz"
    }

    fn extension(&self) -> &'static str {
        "squiz"
    }

    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        &[crate::space::SpaceKind::Study]
    }

    fn parent(&self) -> Option<&'static str> {
        Some("deck")
    }

    fn shape(&self) -> &'static Shape {
        &QUIZ_SHAPE
    }

    fn parse(&self, value: Value) -> Result<Value, DocError> {
        parse_as(value, |quiz: &mut QuizInput| {
            *quiz = std::mem::take(quiz).trimmed();
            quiz.validate()
        })
    }

    fn render(&self, value: &Value) -> String {
        render_as::<QuizInput>(value)
    }

    fn title(&self, value: &Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    fn plain_text(&self, value: &Value) -> String {
        let mut text = vec![value["title"].as_str().unwrap_or_default().to_owned()];
        for question in value["questions"].as_array().into_iter().flatten() {
            text.push(question["prompt"].as_str().unwrap_or_default().to_owned());
            let choices = question["choices"].as_array().into_iter().flatten().filter_map(Value::as_str);
            text.extend(choices.map(str::to_owned));
        }
        text.retain(|text| !text.is_empty());
        text.join("\n\n")
    }

    fn size(&self, value: &Value) -> i32 {
        value["questions"].as_array().map_or(0, |questions| i32::try_from(questions.len()).unwrap_or(i32::MAX))
    }
}

/// Checks a trimmed quiz title, renaming it or as part of the quiz.
pub fn validate_quiz_title(title: &str) -> Result<(), Invalid> {
    if title.is_empty() {
        return Err("give the quiz a title".into());
    }
    if title.chars().count() > MAX_QUIZ_TITLE {
        return Err(Invalid(format!("titles are at most {MAX_QUIZ_TITLE} characters")));
    }
    Ok(())
}

/// A quiz, as its deck's Quizzes page lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuizSummary {
    pub id: Uuid,
    pub deck_id: Uuid,
    pub title: String,
    pub questions: i64,
    pub updated_at: DateTime<Utc>,
    /// Who made it, if they're still around.
    pub created_by: Option<Uuid>,
    /// The viewer's latest score on it, as (right, out of).
    pub last_score: Option<(i16, i16)>,
    /// How many times anyone has finished it.
    pub taken: i64,
}

/// A quiz in full, to take or change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quiz {
    pub id: Uuid,
    pub deck_id: Uuid,
    pub title: String,
    pub questions: Vec<QuizQuestion>,
    pub updated_at: DateTime<Utc>,
    /// In the trash on its own (not with its deck) since then.
    #[serde(default)]
    pub trashed_at: Option<DateTime<Utc>>,
}

/// A quiz from pasted text or JSON, for importing; `title` when it
/// doesn't give one. Checked (`QuizInput::validate`).
///
/// JSON is `{"title": …, "questions": [{"prompt": …, "choices": […],
/// "answer": 1, "explanation": …}]}` (or just the list), where `answer` is
/// the right choice's place (from 0), its letter or its text; `question`
/// and `options` do for `prompt` and `choices`.
///
/// Text is one question a paragraph, blank lines between:
///
/// ```text
/// # Cell biology            (a title, if wanted)
///
/// 1. What makes most of a cell's ATP?
/// a) The nucleus
/// b) The mitochondria *
/// c) The ribosome
/// Explanation: respiration happens there.
///
/// Q: What's the powerhouse of the cell?
/// A: The mitochondria
/// ```
///
/// The right choice is marked with a `*` (before or after it), `[x]`, or an
/// `Answer: b` line; a question with only an `Answer:` (or `A:`) line has
/// that answer typed.
pub fn parse_quiz(text: &str, title: &str) -> Result<QuizInput, Invalid> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("paste a quiz to import".into());
    }
    let mut quiz = if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_quiz_json(trimmed)?
    } else {
        parse_quiz_text(trimmed)?
    };
    if quiz.title.trim().is_empty() {
        title.clone_into(&mut quiz.title);
    }
    let quiz = quiz.trimmed();
    quiz.validate()?;
    Ok(quiz)
}

fn parse_quiz_json(text: &str) -> Result<QuizInput, Invalid> {
    use serde_json::Value;
    const NO_LIST: &str = "the JSON needs a \"questions\" list";
    let value: Value = serde_json::from_str(text).map_err(|err| format!("that isn't JSON we can read ({err})"))?;
    let (title, list) = match &value {
        Value::Array(list) => (String::new(), list.clone()),
        Value::Object(map) => {
            let title = map.get("title").and_then(Value::as_str).unwrap_or_default().to_owned();
            (title, map.get("questions").and_then(Value::as_array).cloned().ok_or(NO_LIST)?)
        }
        _ => return Err(NO_LIST.into()),
    };
    let text_of = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    let mut questions = Vec::with_capacity(list.len());
    for (n, item) in list.iter().enumerate() {
        let field = |names: &[&str]| names.iter().find_map(|name| item.get(*name));
        let prompt = field(&["prompt", "question", "q"]).map(text_of).unwrap_or_default();
        let mut choices: Vec<String> = field(&["choices", "options"])
            .and_then(Value::as_array)
            .map(|list| list.iter().map(text_of).collect())
            .unwrap_or_default();
        let answer = match field(&["answer", "correct", "a"]) {
            Some(Value::Number(n)) => n.as_u64().map(|n| n as usize),
            Some(Value::String(text)) => match choices.iter().position(|choice| choice.trim() == text.trim()) {
                Some(at) => Some(at),
                None if choices.is_empty() => {
                    choices.push(text.clone());
                    Some(0)
                }
                None => letter_index(text).filter(|at| *at < choices.len()),
            },
            _ => None,
        };
        let Some(answer) = answer else {
            return Err(Invalid(format!("question {}: say which choice is right (\"answer\")", n + 1)));
        };
        let explanation = field(&["explanation", "why"]).map(text_of).unwrap_or_default();
        questions.push(QuizQuestion { prompt, prompt_diagram: None, choices, answer, explanation });
    }
    Ok(QuizInput { title, questions })
}

fn parse_quiz_text(text: &str) -> Result<QuizInput, Invalid> {
    let mut title = String::new();
    let mut blocks: Vec<Vec<&str>> = vec![Vec::new()];
    for (n, line) in text.lines().map(str::trim).enumerate() {
        if line.is_empty() {
            if blocks.last().is_some_and(|block| !block.is_empty()) {
                blocks.push(Vec::new());
            }
            continue;
        }
        // A heading first of all is the title.
        if n == 0
            && let Some(heading) = line.strip_prefix("# ")
        {
            heading.trim().clone_into(&mut title);
            continue;
        }
        if let Some(block) = blocks.last_mut() {
            block.push(line);
        }
    }
    let questions = blocks
        .into_iter()
        .filter(|block| !block.is_empty())
        .enumerate()
        .map(|(n, block)| parse_block(&block).map_err(|err| format!("question {}: {err}", n + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(QuizInput { title, questions })
}

/// One question's lines.
fn parse_block(lines: &[&str]) -> Result<QuizQuestion, Invalid> {
    let mut prompt: Vec<&str> = Vec::new();
    let mut choices: Vec<String> = Vec::new();
    let mut marked: Option<usize> = None;
    let mut answer_line: Option<&str> = None;
    let mut explanation: Vec<&str> = Vec::new();
    for (i, line) in lines.iter().copied().enumerate() {
        if let Some(rest) = strip_label(line, &["answer:", "a:", "correct:"]) {
            answer_line = Some(rest);
        } else if let Some(rest) = strip_label(line, &["explanation:", "why:"]) {
            explanation.push(rest);
        } else if !explanation.is_empty() {
            explanation.push(line);
        } else if let Some((choice, right)) = (i > 0).then(|| choice_line(line)).flatten() {
            if right {
                marked = Some(choices.len());
            }
            choices.push(choice);
        } else if choices.is_empty() {
            prompt.push(if i == 0 { strip_number(line) } else { line });
        } else {
            return Err(Invalid(format!("\"{line}\" isn't a choice: start choices with a), b), … or -")));
        }
    }
    let answer = match (marked, answer_line) {
        (Some(at), _) => at,
        (None, Some(text)) if choices.is_empty() => {
            choices.push(text.to_owned());
            0
        }
        (None, Some(text)) => choices
            .iter()
            .position(|choice| choice.eq_ignore_ascii_case(text))
            .or_else(|| letter_index(text).filter(|at| *at < choices.len()))
            .ok_or_else(|| format!("\"{text}\" isn't one of the choices"))?,
        (None, None) => return Err("mark the right choice with a *, or add an \"Answer:\" line".into()),
    };
    Ok(QuizQuestion {
        prompt: prompt.join("\n"),
        prompt_diagram: None,
        choices,
        answer,
        explanation: explanation.join("\n"),
    })
}

/// The rest of `line` after one of `labels` (any case), trimmed.
fn strip_label<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    labels.iter().find_map(|label| {
        let head = line.get(..label.len())?;
        head.eq_ignore_ascii_case(label).then(|| line[label.len()..].trim())
    })
}

/// "1. What…", "Q: What…", "Question: What…" → "What…".
fn strip_number(line: &str) -> &str {
    if let Some(rest) = strip_label(line, &["q:", "question:"]) {
        return rest;
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    match line[digits..].strip_prefix(['.', ')']) {
        Some(rest) if digits > 0 => rest.trim(),
        _ => line,
    }
}

/// A choice's text, and whether it's marked right: `a) …`, `B. …`, `- …`,
/// `[ ] …`; `* …` and `[x] …` are marked, as is one ending in `*` or
/// `(correct)`, or `*b) …`.
fn choice_line(line: &str) -> Option<(String, bool)> {
    let (line, starred) = match line.strip_prefix('*') {
        // "*b) …", but not "* …", which is a list item marked right.
        Some(rest) if !rest.starts_with(' ') => (rest, true),
        _ => (line, false),
    };
    let (rest, mut right) = if let Some(rest) = line.strip_prefix("[x]").or_else(|| line.strip_prefix("[X]")) {
        (rest, true)
    } else if let Some(rest) = line.strip_prefix("[ ]") {
        (rest, false)
    } else if let Some(rest) = line.strip_prefix("* ") {
        (rest, true)
    } else if let Some(rest) = line.strip_prefix("- ") {
        (rest, false)
    } else {
        let mut chars = line.chars();
        let (letter, mark) = (chars.next()?, chars.next()?);
        let rest = chars.as_str();
        if !letter.is_ascii_alphabetic() || !matches!(mark, ')' | '.') || !rest.starts_with(' ') {
            return None;
        }
        (rest, false)
    };
    let mut rest = rest.trim();
    if let Some(before) = rest.strip_suffix("(correct)").or_else(|| rest.strip_suffix('*')) {
        rest = before.trim_end();
        right = true;
    }
    (!rest.is_empty()).then(|| (rest.to_owned(), right || starred))
}

/// "b", "B)", "(c)" → its place in the alphabet, from 0.
fn letter_index(text: &str) -> Option<usize> {
    let letter = text.trim().trim_matches(['(', ')', '.']);
    let mut chars = letter.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some((c.to_ascii_lowercase() as u8 - b'a') as usize),
        _ => None,
    }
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

    /// Moves on to the next card without answering this one, which goes
    /// to the back of what's left.
    pub fn next(&mut self) {
        if !self.queue.is_empty() {
            self.queue.rotate_left(1);
        }
    }

    /// Back to the card before, the last of what's left: `next` undone.
    pub fn previous(&mut self) {
        if !self.queue.is_empty() {
            self.queue.rotate_right(1);
        }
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

    #[test]
    fn a_score_fits_its_quiz() {
        assert!(validate_score(false, 7, QUIZ_LENGTH as i16).is_ok());
        assert!(validate_score(false, 7, QUIZ_LENGTH as i16 + 1).is_err(), "longer than a quick quiz");
        assert!(validate_score(true, 50, MAX_QUIZ_QUESTIONS as i16).is_ok());
        assert!(validate_score(true, 3, 2).is_err(), "more right than asked");
        assert!(validate_score(true, 0, 0).is_err(), "no questions");
    }

    #[test]
    fn copying_cards_adds_only_those_missing_with_ids_of_their_own() {
        let card = |id: &str, front: &str| CardFile {
            id: id.into(),
            front: front.into(),
            back: "b".into(),
            front_diagram: None,
            back_diagram: None,
        };
        let from =
            DeckFile { title: "A".into(), description: String::new(), cards: vec![card("a", "1"), card("b", "2")] };
        let mut to = DeckFile { title: "B".into(), description: String::new(), cards: vec![card("c", "2")] };
        assert_eq!(to.copy_cards(&from), 1);
        assert_eq!(to.cards.iter().map(|card| card.front.as_str()).collect::<Vec<_>>(), ["2", "1"]);
        assert!(to.cards[1].id != "a" && !to.cards[1].id.is_empty());
        assert_eq!(to.copy_cards(&from), 0, "nothing twice");
    }

    #[test]
    fn card_images_are_found_in_markdown() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        let md = format!(
            "![x]({}) ![y]({}) ![again]({}) `![](/api/card-images/{b})` [not a picture]({}) ![](/api/card-images/nope)",
            card_image_url(a),
            card_image_url(b),
            card_image_url(a),
            card_image_url(b),
        );
        assert_eq!(card_images_in(&md), vec![a, b]);
        assert_eq!(card_image_id(&format!("{}?x", card_image_url(a))), None);
    }

    fn card(n: u128, front: &str, back: &str, box_: Option<i16>) -> Card {
        Card {
            id: format!("c{n}"),
            front: front.into(),
            back: back.into(),
            front_diagram: None,
            back_diagram: None,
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
        let cards =
            parse_bulk("mitosis - cell division\n\nATP\tenergy - the cell's currency\nosmosis: water moving").unwrap();
        assert_eq!(
            cards,
            [
                ("mitosis".to_owned(), "cell division".to_owned()),
                ("ATP".to_owned(), "energy - the cell's currency".to_owned()),
                ("osmosis".to_owned(), "water moving".to_owned()),
            ]
        );
        assert!(parse_bulk("no separator\nok - fine").unwrap_err().0.contains("line 1"));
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
        let questions = quiz(&cards, 7, QUIZ_LENGTH).unwrap();
        assert_eq!(questions.len(), 5);
        assert_eq!(questions[0].prompt, "b");
        assert_eq!(questions.last().unwrap().prompt, "a");
        for question in &questions {
            assert_eq!(question.choices.len(), 4);
            let card = cards.iter().find(|card| card.front == question.prompt).unwrap();
            assert_eq!(question.choices[question.answer], card.back);
        }
        assert!(quiz(&[card(1, "a", "same", None), card(2, "b", "same", None)], 1, QUIZ_LENGTH).is_none());
        let two = quiz(&[card(1, "a", "A", None), card(2, "b", "B", None)], 1, QUIZ_LENGTH).unwrap();
        assert_eq!(two[0].choices.len(), 2);
    }

    #[test]
    fn cards_need_text_or_a_drawing_on_each_side() {
        use crate::diagram::{Shape, ShapeKind};
        let drawing = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Rect, 0.0, 0.0, 40.0, 20.0)], edges: vec![] };
        assert!(CardInput::text("front", "back").validate().is_ok());
        assert!(CardInput::text("front", "").validate().is_err());
        let drawn = CardInput { back_diagram: Some(drawing.clone()), ..CardInput::text("What's this?", "") };
        assert!(drawn.validate().is_ok());
        // An empty drawing doesn't count, once trimmed.
        let empty = CardInput { back_diagram: Some(DiagramDoc::default()), ..CardInput::text(" q ", "  ") }.trimmed();
        assert_eq!((empty.front.as_str(), empty.back_diagram.is_none()), ("q", true));
        assert!(empty.validate().is_err());
        assert!(CardInput::text("x".repeat(MAX_FRONT + 1), "b").validate().is_err());
        let big =
            DiagramDoc { shapes: (0..=MAX_CARD_SHAPES).map(|_| drawing.shapes[0].clone()).collect(), edges: vec![] };
        assert!(CardInput { front_diagram: Some(big), ..CardInput::text("f", "b") }.validate().is_err());
    }

    #[test]
    fn quizzes_leave_out_cards_with_only_a_drawing_on_the_back() {
        let mut cards = vec![card(1, "a", "A", None), card(2, "b", "B", None), card(3, "c", "", None)];
        cards[2].back_diagram = Some(DiagramDoc::default());
        let questions = quiz(&cards, 3, QUIZ_LENGTH).unwrap();
        assert_eq!(questions.len(), 2);
        assert!(questions.iter().all(|question| question.choices.iter().all(|choice| !choice.is_empty())));
    }

    #[test]
    fn quizzes_import_from_text() {
        let text = "# Cells\n\n1. What makes most of a cell's ATP?\na) The nucleus\nb) The mitochondria *\nc) The ribosome\n\
                    Explanation: respiration happens there.\n\nQ: Powerhouse of the cell?\nA: Mitochondria\n\n\
                    Which is a sugar?\n- Glucose\n- Lysine\nAnswer: a\n\nPick one\n[ ] no\n[x] yes\n\nAnd\n*b) starred\na) not";
        let quiz = parse_quiz(text, "Fallback").unwrap();
        assert_eq!(quiz.title, "Cells");
        assert_eq!(quiz.questions.len(), 5);
        let first = &quiz.questions[0];
        assert_eq!(first.prompt, "What makes most of a cell's ATP?");
        assert_eq!(
            (first.right_answer(), first.explanation.as_str()),
            ("The mitochondria", "respiration happens there.")
        );
        assert_eq!(quiz.questions[1].prompt, "Powerhouse of the cell?");
        assert!(quiz.questions[1].is_typed());
        assert_eq!(quiz.questions[1].right_answer(), "Mitochondria");
        assert_eq!(quiz.questions[2].right_answer(), "Glucose");
        assert_eq!(quiz.questions[3].right_answer(), "yes");
        assert_eq!(quiz.questions[4].right_answer(), "starred");

        assert_eq!(
            parse_quiz("Q?\na) x\nb) y", "T").unwrap_err().0,
            "question 1: mark the right choice with a *, or add an \"Answer:\" line"
        );
        assert!(parse_quiz("Q?\na) x *\nstray line", "T").unwrap_err().0.contains("isn't a choice"));
        assert_eq!(parse_quiz("Q?\nA: yes", "Untitled").unwrap().title, "Untitled");
        assert!(parse_quiz("  ", "T").is_err());
    }

    #[test]
    fn quizzes_import_from_json() {
        let json = r#"{"title": "Verbs", "questions": [
            {"prompt": "ser, yo", "choices": ["soy", "eres"], "answer": 0, "explanation": "irregular"},
            {"question": "estar, tú", "options": ["estoy", "estás"], "answer": "estás"},
            {"q": "ir, él", "answer": "va"},
            {"question": "tener, yo", "options": ["tengo", "tienes"], "answer": "A"}
        ]}"#;
        let quiz = parse_quiz(json, "T").unwrap();
        assert_eq!(quiz.title, "Verbs");
        let answers: Vec<&str> = quiz.questions.iter().map(QuizQuestion::right_answer).collect();
        assert_eq!(answers, ["soy", "estás", "va", "tengo"]);
        assert_eq!(quiz.questions[0].explanation, "irregular");
        assert!(parse_quiz(r#"[{"prompt": "x", "choices": ["a", "b"]}]"#, "T").unwrap_err().0.contains("question 1"));
        assert!(
            parse_quiz(r#"[{"prompt": "x", "choices": ["a", "b"], "answer": 5}]"#, "T")
                .unwrap_err()
                .0
                .contains("which choice")
        );
        assert!(parse_quiz("{not json", "T").is_err());
    }

    #[test]
    fn quiz_questions_are_trimmed_and_checked() {
        let question = QuizQuestion {
            prompt: " q ".into(),
            choices: vec!["".into(), " a ".into(), "b".into()],
            answer: 2,
            ..QuizQuestion::default()
        }
        .trimmed();
        assert_eq!((question.choices.len(), question.right_answer()), (2, "b"));
        assert!(question.validate().is_ok());
        let same =
            QuizQuestion { prompt: "q".into(), choices: vec!["a".into(), "a".into()], ..QuizQuestion::default() };
        assert!(same.validate().unwrap_err().0.contains("same"));
        let too_many = QuizQuestion {
            prompt: "q".into(),
            choices: (0..=MAX_CHOICES).map(|n| n.to_string()).collect(),
            ..QuizQuestion::default()
        };
        assert!(too_many.validate().is_err());
        assert!(QuizInput { title: "T".into(), questions: vec![] }.validate().is_err());
        assert!(QuizInput { title: "".into(), questions: vec![question.clone()] }.validate().is_err());
        assert!(QuizInput { title: "T".into(), questions: vec![question] }.validate().is_ok());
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

    #[test]
    fn sessions_step_through_cards_without_answering() {
        let now = Utc::now();
        let cards: Vec<Card> = (0..3).map(|n| card(n, "f", "b", None)).collect();
        let mut session = Session::new(&cards, true, now);
        session.next();
        assert_eq!(session.current(), Some(1));
        session.next();
        session.next();
        // Round the end and back to the first.
        assert_eq!(session.current(), Some(0));
        session.previous();
        assert_eq!(session.current(), Some(2));
        session.next();
        // Skipping isn't answering: nothing's done or missed.
        assert_eq!((session.done(), session.misses(), session.queue.len()), (0, 0, 3));
        session.answer(true);
        session.next();
        session.previous();
        assert_eq!((session.current(), session.done()), (Some(1), 1));

        let mut empty = Session::new(&[], true, now);
        empty.next();
        empty.previous();
        assert!(empty.is_over());
    }

    #[test]
    fn deck_files_are_saved_as_they_were_checked() {
        let value = DECK
            .parse(serde_json::json!({
                "title": "  Cells \n",
                "description": " Parts of a cell. ",
                "cards": [{ "id": "a", "front": " q ", "back": "a\n", "back_diagram": { "shapes": [], "edges": [] } }],
            }))
            .unwrap();
        let deck: DeckFile = serde_json::from_value(value).unwrap();
        assert_eq!((deck.title.as_str(), deck.description.as_str()), ("Cells", "Parts of a cell."));
        assert_eq!((deck.cards[0].front.as_str(), deck.cards[0].back.as_str()), ("q", "a"));
        assert_eq!(deck.cards[0].back_diagram, None);

        // Blank is nothing, once trimmed.
        assert!(DECK.parse(serde_json::json!({ "title": "   " })).is_err());
        let blank = serde_json::json!({ "title": "x", "cards": [{ "id": "a", "front": "   ", "back": "a" }] });
        assert!(DECK.parse(blank).is_err());
    }

    #[test]
    fn quiz_files_are_saved_as_they_were_checked() {
        let value = QUIZ
            .parse(serde_json::json!({
                "title": " Cells ",
                "questions": [{ "prompt": " What? ", "choices": ["", " a ", "b"], "answer": 1, "explanation": " so " }],
            }))
            .unwrap();
        let quiz: QuizInput = serde_json::from_value(value).unwrap();
        assert_eq!(quiz.title, "Cells");
        let question = &quiz.questions[0];
        assert_eq!((question.prompt.as_str(), question.explanation.as_str()), ("What?", "so"));
        assert_eq!((question.choices.clone(), question.answer), (vec!["a".to_owned(), "b".to_owned()], 0));
    }
}
