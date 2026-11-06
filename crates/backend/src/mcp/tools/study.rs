//! Study spaces' flash card decks: listing and reading them, making them,
//! including one in another, adding, changing and deleting cards; and decks' saved quizzes, to
//! list, read, write, combine, include in one another, change, trash and
//! restore. Renaming decks and their trash
//! are in `docs.rs`; study notes are pages.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, live_space, object, refused, space_id, spaces_of, uuid};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    space::SpaceKind,
    study::{
        CardInput as StudyCard, MAX_BACK, MAX_BULK, MAX_CHOICE, MAX_CHOICES, MAX_EXPLANATION, MAX_FRONT,
        MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, QuizInput, QuizQuestion,
    },
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_decks",
        run: handler!(list_decks),
        title: "List flash card decks",
        description: "The flash card decks in a board's study spaces (or one of them), with how many cards each has (its own and those of the decks it includes) and how many decks it includes.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("Only this study space.") }), &["board_id"])
        },
    },
    Tool {
        name: "get_deck",
        run: handler!(get_deck),
        title: "Get a deck",
        description: "A flash card deck with all its cards (front and back): its own, then those of the decks it includes (`includes`), each of those saying which included deck it comes `from`. Change a card in the deck it comes from.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id.") }), &["board_id", "deck_id"])
        },
    },
    Tool {
        name: "create_deck",
        run: handler!(create_deck),
        title: "Make a flash card deck",
        description: "Adds a deck to a study space, with cards if given. Each side of a card is Markdown (lists, `code`, $math$).",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The study space."),
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "cards": cards_schema(),
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "include_deck",
        run: handler!(include_deck),
        title: "Include a deck in another",
        description: "Puts one deck inside another, like Python, Rust and Lua inside Programming Languages: the larger deck then has the smaller one's cards as well as its own, the same cards (studying one counts for both), and keeps up as they change. \
A deck can be in any number of others, but never inside itself, however far down. Including one already there does nothing.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "deck_id": uuid("The deck to include it in."),
                    "included_deck_id": uuid("The deck to include."),
                }),
                &["board_id", "deck_id", "included_deck_id"],
            )
        },
    },
    Tool {
        name: "remove_included_deck",
        run: handler!(remove_included_deck),
        title: "Stop including a deck",
        description: "Takes an included deck out of another. Its cards stay in their own deck; only the larger one stops having them.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "deck_id": uuid("The deck it's included in."),
                    "included_deck_id": uuid("The included deck."),
                }),
                &["board_id", "deck_id", "included_deck_id"],
            )
        },
    },
    Tool {
        name: "add_cards",
        run: handler!(add_cards),
        title: "Add flash cards",
        description: "Adds cards to the end of a deck, in order. Each side is Markdown (lists, `code`, $math$).",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "deck_id": uuid("The deck's id."), "cards": cards_schema() }),
                &["board_id", "deck_id", "cards"],
            )
        },
    },
    Tool {
        name: "update_card",
        run: handler!(update_card),
        title: "Change a flash card",
        description: "Gives a card a new front and back.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "card_id": uuid("The card's id."), "front": { "type": "string" }, "back": { "type": "string" } }),
                &["board_id", "card_id", "front", "back"],
            )
        },
    },
    Tool {
        name: "delete_card",
        run: handler!(delete_card),
        title: "Delete a flash card",
        description: "Deletes a card for good, with everyone's progress on it.",
        writes: true,
        destructive: true,
        schema: || {
            object(json!({ "board_id": board_id(), "card_id": uuid("The card's id.") }), &["board_id", "card_id"])
        },
    },
    Tool {
        name: "list_quizzes",
        run: handler!(list_quizzes),
        title: "List a deck's quizzes",
        description: "The quizzes saved on a flash card deck (list_decks gives decks' ids), with how many questions each asks (its included quizzes' too), how many quizzes it includes, and how often it's been taken.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id.") }), &["board_id", "deck_id"])
        },
    },
    Tool {
        name: "get_quiz",
        run: handler!(get_quiz),
        title: "Get a quiz",
        description: "A saved quiz with its own questions, their choices and which is right, and the quizzes it includes (`includes`), whose questions are asked after its own.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "quiz_id": uuid("The quiz's id, from list_quizzes.") }),
                &["board_id", "quiz_id"],
            )
        },
    },
    Tool {
        name: "create_quiz",
        run: handler!(create_quiz),
        title: "Write a quiz",
        description: "Saves a quiz on a flash card deck, for the board's members to take on the deck's Quizzes page. \
Each question is Markdown (lists, `code`, $math$) with its choices: two to six for multiple choice, or just one for an answer to type. \
Write questions that test understanding, with plausible wrong choices, and an explanation of the right answer where it helps.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "deck_id": uuid("The deck it's for (list_decks gives decks' ids)."),
                    "title": { "type": "string", "maxLength": MAX_QUIZ_TITLE },
                    "questions": questions_schema(),
                }),
                &["board_id", "deck_id", "title", "questions"],
            )
        },
    },
    Tool {
        name: "update_quiz",
        run: handler!(update_quiz),
        title: "Change a quiz",
        description: "Gives a saved quiz a new title, or new questions (the whole list, replacing what's there: get_quiz first to change some), or both.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "quiz_id": uuid("The quiz's id."),
                    "title": { "type": "string", "maxLength": MAX_QUIZ_TITLE },
                    "questions": questions_schema(),
                }),
                &["board_id", "quiz_id"],
            )
        },
    },
    Tool {
        name: "combine_quizzes",
        run: handler!(combine_quizzes),
        title: "Combine quizzes into one",
        description: "Makes a new quiz on a deck that includes other saved quizzes on the board (from any deck): taking it asks each one's questions in turn, as they are and as they change. \
It has no questions of its own; add some with update_quiz.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "deck_id": uuid("The deck to save it on."),
                    "title": { "type": "string" },
                    "quiz_ids": { "type": "array", "items": uuid("A quiz to include."), "minItems": 1, "description": "The quizzes, in the order they're asked." },
                }),
                &["board_id", "deck_id", "title", "quiz_ids"],
            )
        },
    },
    Tool {
        name: "include_quiz",
        run: handler!(include_quiz),
        title: "Include a quiz in another",
        description: "Puts one saved quiz inside another: taking the larger one asks the smaller one's questions after its own. A quiz can be in any number of others, but never inside itself, however far down. Including one already there does nothing.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "quiz_id": uuid("The quiz to include it in."),
                    "included_quiz_id": uuid("The quiz to include."),
                }),
                &["board_id", "quiz_id", "included_quiz_id"],
            )
        },
    },
    Tool {
        name: "remove_included_quiz",
        run: handler!(remove_included_quiz),
        title: "Stop including a quiz",
        description: "Takes an included quiz out of another. The included quiz itself is untouched.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "quiz_id": uuid("The quiz it's included in."),
                    "included_quiz_id": uuid("The included quiz."),
                }),
                &["board_id", "quiz_id", "included_quiz_id"],
            )
        },
    },
    Tool {
        name: "trash_quiz",
        run: handler!(trash_quiz),
        title: "Move a quiz to the trash",
        description: "Moves a saved quiz to the board's trash, where members can restore it (restore_quiz). Scores people got on it stay in the deck's progress.",
        writes: true,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "quiz_id": uuid("The quiz's id.") }), &["board_id", "quiz_id"])
        },
    },
    Tool {
        name: "restore_quiz",
        run: handler!(restore_quiz),
        title: "Restore a quiz from the trash",
        description: "Takes a saved quiz out of the board's trash, back onto its deck.",
        writes: true,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "quiz_id": uuid("The quiz's id, from list_trash.") }), &["board_id", "quiz_id"])
        },
    },
];

fn questions_schema() -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "maxItems": MAX_QUIZ_QUESTIONS,
        "items": object(
            json!({
                "prompt": { "type": "string", "maxLength": MAX_FRONT, "description": "The question, in Markdown." },
                "choices": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_CHOICES,
                    "items": { "type": "string", "maxLength": MAX_CHOICE },
                    "description": "Markdown, all different. One alone is the answer, typed by whoever takes the quiz.",
                },
                "answer": { "type": "integer", "minimum": 0, "description": "Which choice is right, counting from 0." },
                "explanation": { "type": "string", "maxLength": MAX_EXPLANATION, "description": "Why it's right, shown once answered (optional)." },
            }),
            &["prompt", "choices", "answer"],
        ),
    })
}

fn cards_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_BULK,
        "items": object(
            json!({
                "front": { "type": "string", "maxLength": MAX_FRONT, "description": "Markdown." },
                "back": { "type": "string", "maxLength": MAX_BACK, "description": "Markdown." },
            }),
            &["front", "back"],
        ),
    })
}

#[derive(Deserialize)]
struct ListDecks {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_decks(ctx: &Ctx<'_>, args: ListDecks) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Study).await?;
    let mut decks = Vec::new();
    for space in spaces {
        for deck in db::study::decks(db, args.board_id, space, ctx.user()).await? {
            decks.push(json!({
                "id": deck.id,
                "space_id": deck.space_id,
                "title": deck.title,
                "description": deck.description,
                "cards": deck.cards,
                "includes_decks": deck.included,
            }));
        }
    }
    Ok(json!({ "decks": decks }))
}

#[derive(Deserialize)]
pub(super) struct DeckArgs {
    pub(super) board_id: Uuid,
    pub(super) deck_id: Uuid,
}

pub(super) async fn get_deck(ctx: &Ctx<'_>, args: DeckArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Deck(args.deck_id), Need::Read).await?;
    let Some(deck) = db::study::deck(&ctx.state.db, args.board_id, args.deck_id, ctx.user()).await? else {
        return refused("no such deck on this board");
    };
    Ok(json!({
        "id": deck.id,
        "space_id": deck.space_id,
        "title": deck.title,
        "description": deck.description,
        "in_trash": deck.trashed_at.is_some(),
        "includes": deck.includes.iter().map(|included| json!({
            "deck_id": included.id,
            "title": included.title,
            "cards": included.cards,
            "in_trash": included.trashed,
        })).collect::<Vec<_>>(),
        "cards": deck.cards.iter().map(|card| {
            let mut out = json!({
                "id": card.id,
                "front": card.front,
                "back": card.back,
                "front_has_drawing": card.front_diagram.is_some(),
                "back_has_drawing": card.back_diagram.is_some(),
            });
            if let Some(from) = card.from {
                out["from"] = json!(from);
            }
            out
        }).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/decks/{}", deck.board_id, deck.id)),
    }))
}

#[derive(Deserialize)]
struct IncludeArgs {
    board_id: Uuid,
    deck_id: Uuid,
    included_deck_id: Uuid,
}

async fn include_deck(ctx: &Ctx<'_>, args: IncludeArgs) -> ToolResult {
    actions::study::include_deck(&ctx.actor, args.board_id, args.deck_id, args.included_deck_id).await?;
    get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: args.deck_id }).await
}

async fn remove_included_deck(ctx: &Ctx<'_>, args: IncludeArgs) -> ToolResult {
    actions::study::remove_include(&ctx.actor, args.board_id, args.deck_id, args.included_deck_id).await?;
    Ok(json!({ "deck_id": args.deck_id, "no_longer_includes": args.included_deck_id }))
}

#[derive(Deserialize)]
struct CardInput {
    front: String,
    back: String,
}

/// The cards as the app's `CardInput`, for `actions::study::checked_cards`.
fn study_cards(cards: &[CardInput]) -> Vec<StudyCard> {
    cards.iter().map(|card| StudyCard::text(card.front.as_str(), card.back.as_str())).collect()
}

#[derive(Deserialize)]
struct CreateDeck {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    cards: Vec<CardInput>,
}

async fn create_deck(ctx: &Ctx<'_>, args: CreateDeck) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Study]).await?;
    let deck = actions::study::create_deck(
        &ctx.actor,
        args.board_id,
        args.space_id,
        &args.title,
        &args.description,
        &study_cards(&args.cards),
    )
    .await?;
    get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: deck }).await
}

#[derive(Deserialize)]
struct AddCards {
    board_id: Uuid,
    deck_id: Uuid,
    cards: Vec<CardInput>,
}

async fn add_cards(ctx: &Ctx<'_>, args: AddCards) -> ToolResult {
    ctx.within(args.board_id, Holder::Deck(args.deck_id), Need::Write(Permission::Edit)).await?;
    let cards = actions::study::checked_cards(&study_cards(&args.cards))?;
    if cards.is_empty() {
        return refused("give at least one card");
    }
    let added = actions::study::add_cards(&ctx.actor, args.board_id, args.deck_id, &cards).await?;
    Ok(
        json!({ "added": added.iter().map(|card| json!({ "id": card.id, "front": card.front, "back": card.back })).collect::<Vec<_>>() }),
    )
}

#[derive(Deserialize)]
struct UpdateCard {
    board_id: Uuid,
    card_id: Uuid,
    front: String,
    back: String,
}

async fn update_card(ctx: &Ctx<'_>, args: UpdateCard) -> ToolResult {
    let card =
        actions::study::update_card_text(&ctx.actor, args.board_id, args.card_id, &args.front, &args.back).await?;
    Ok(json!({ "id": args.card_id, "front": card.front, "back": card.back }))
}

#[derive(Deserialize)]
struct CardArgs {
    board_id: Uuid,
    card_id: Uuid,
}

async fn delete_card(ctx: &Ctx<'_>, args: CardArgs) -> ToolResult {
    actions::study::delete_card(&ctx.actor, args.board_id, args.card_id).await?;
    Ok(json!({ "deleted": args.card_id }))
}

#[derive(Deserialize)]
struct QuestionArgs {
    prompt: String,
    choices: Vec<String>,
    answer: usize,
    #[serde(default)]
    explanation: String,
}

impl From<QuestionArgs> for QuizQuestion {
    fn from(question: QuestionArgs) -> Self {
        QuizQuestion {
            prompt: question.prompt,
            prompt_diagram: None,
            choices: question.choices,
            answer: question.answer,
            explanation: question.explanation,
        }
    }
}

#[derive(Deserialize)]
struct QuizArgs {
    board_id: Uuid,
    quiz_id: Uuid,
}

async fn list_quizzes(ctx: &Ctx<'_>, args: DeckArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Deck(args.deck_id), Need::Read).await?;
    let quizzes = db::study::quizzes(&ctx.state.db, args.board_id, args.deck_id, ctx.user()).await?;
    Ok(json!({
        "quizzes": quizzes.iter().map(|quiz| json!({
            "id": quiz.id,
            "title": quiz.title,
            "questions": quiz.questions,
            "includes_quizzes": quiz.included,
            "times_taken": quiz.taken,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/decks/{}/quizzes", args.board_id, args.deck_id)),
    }))
}

async fn get_quiz(ctx: &Ctx<'_>, args: QuizArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Quiz(args.quiz_id), Need::Read).await?;
    let Some(quiz) = db::study::quiz(&ctx.state.db, args.board_id, args.quiz_id, ctx.user()).await? else {
        return refused("no such quiz on this board");
    };
    Ok(json!({
        "id": quiz.id,
        "deck_id": quiz.deck_id,
        "title": quiz.title,
        "in_trash": quiz.trashed_at.is_some(),
        "includes": quiz.includes.iter().map(|included| json!({
            "quiz_id": included.id,
            "title": included.title,
            "deck_id": included.deck_id,
            "deck_title": included.deck_title,
            "questions": included.questions.len(),
            "in_trash": included.trashed,
        })).collect::<Vec<_>>(),
        "questions": quiz.questions.iter().map(|question| json!({
            "prompt": question.prompt,
            "has_drawing": question.prompt_diagram.is_some(),
            "choices": question.choices,
            "answer": question.answer,
            "explanation": question.explanation,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/decks/{}/quizzes/{}", quiz.board_id, quiz.deck_id, quiz.id)),
    }))
}

#[derive(Deserialize)]
struct CreateQuiz {
    board_id: Uuid,
    deck_id: Uuid,
    title: String,
    questions: Vec<QuestionArgs>,
}

async fn create_quiz(ctx: &Ctx<'_>, args: CreateQuiz) -> ToolResult {
    let quiz = QuizInput { title: args.title, questions: args.questions.into_iter().map(QuizQuestion::from).collect() };
    let id = actions::study::create_quiz(&ctx.actor, args.board_id, args.deck_id, quiz).await?;
    get_quiz(ctx, QuizArgs { board_id: args.board_id, quiz_id: id }).await
}

#[derive(Deserialize)]
struct UpdateQuiz {
    board_id: Uuid,
    quiz_id: Uuid,
    title: Option<String>,
    questions: Option<Vec<QuestionArgs>>,
}

async fn update_quiz(ctx: &Ctx<'_>, args: UpdateQuiz) -> ToolResult {
    if args.title.is_none() && args.questions.is_none() {
        return refused("give a new title, new questions, or both");
    }
    ctx.within(args.board_id, Holder::Quiz(args.quiz_id), Need::Write(Permission::Edit)).await?;
    let Some(now) = db::study::quiz(&ctx.state.db, args.board_id, args.quiz_id, ctx.user()).await? else {
        return refused("no such quiz on this board");
    };
    let questions = match args.questions {
        None => now.questions,
        // A question asked as before keeps its drawing, which MCP can't
        // write.
        Some(questions) => questions
            .into_iter()
            .map(|question| {
                let mut question = QuizQuestion::from(question);
                question.prompt_diagram = now
                    .questions
                    .iter()
                    .find(|old| old.prompt.trim() == question.prompt.trim())
                    .and_then(|old| old.prompt_diagram.clone());
                question
            })
            .collect(),
    };
    let quiz = QuizInput { title: args.title.unwrap_or(now.title), questions };
    actions::study::update_quiz(&ctx.actor, args.board_id, args.quiz_id, quiz).await?;
    get_quiz(ctx, QuizArgs { board_id: args.board_id, quiz_id: args.quiz_id }).await
}

#[derive(Deserialize)]
struct CombineQuizzes {
    board_id: Uuid,
    deck_id: Uuid,
    title: String,
    quiz_ids: Vec<Uuid>,
}

async fn combine_quizzes(ctx: &Ctx<'_>, args: CombineQuizzes) -> ToolResult {
    let id = actions::study::combine_quizzes(&ctx.actor, args.board_id, args.deck_id, &args.title, &args.quiz_ids).await?;
    get_quiz(ctx, QuizArgs { board_id: args.board_id, quiz_id: id }).await
}

#[derive(Deserialize)]
struct IncludeQuizArgs {
    board_id: Uuid,
    quiz_id: Uuid,
    included_quiz_id: Uuid,
}

async fn include_quiz(ctx: &Ctx<'_>, args: IncludeQuizArgs) -> ToolResult {
    actions::study::include_quiz(&ctx.actor, args.board_id, args.quiz_id, args.included_quiz_id).await?;
    get_quiz(ctx, QuizArgs { board_id: args.board_id, quiz_id: args.quiz_id }).await
}

async fn remove_included_quiz(ctx: &Ctx<'_>, args: IncludeQuizArgs) -> ToolResult {
    actions::study::remove_quiz_include(&ctx.actor, args.board_id, args.quiz_id, args.included_quiz_id).await?;
    Ok(json!({ "quiz_id": args.quiz_id, "no_longer_includes": args.included_quiz_id }))
}

async fn trash_quiz(ctx: &Ctx<'_>, args: QuizArgs) -> ToolResult {
    actions::study::trash_quiz(&ctx.actor, args.board_id, args.quiz_id).await?;
    Ok(json!({ "trashed": args.quiz_id, "restore_with": "restore_quiz" }))
}

async fn restore_quiz(ctx: &Ctx<'_>, args: QuizArgs) -> ToolResult {
    actions::study::restore_quiz(&ctx.actor, args.board_id, args.quiz_id).await?;
    get_quiz(ctx, args).await
}
