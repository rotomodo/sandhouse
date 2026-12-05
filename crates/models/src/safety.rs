//! Blocking, reporting and the admin review of reports.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::text::{Invalid, at_most};
use crate::{slug::slug_enum, user::PublicUser};

slug_enum! {
    /// What a report is about. `Comment` has no Report button yet (comments have
    /// no UI yet) but the server takes it. Serde uses the variant names; the
    /// slugs are the database's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "report_target", rename_all = "lowercase")
    )]
    pub enum ReportTarget {
        User = "user" { label: "Profile" },
        Post = "post" { label: "Post" },
        Comment = "comment" { label: "Comment" },
        Message = "message" { label: "Message" },
    }
}

slug_enum! {
    /// Why something was reported. The slug is the value a form's <select>
    /// sends, and the database's; serde uses the variant names.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "report_reason", rename_all = "lowercase")
    )]
    pub enum ReportReason {
        Spam = "spam" { label: "Spam or scam" },
        Harassment = "harassment" { label: "Harassment or bullying" },
        Inappropriate = "inappropriate" { label: "Inappropriate or explicit" },
        Impersonation = "impersonation" { label: "Pretending to be someone else" },
        Other = "other" { label: "Something else" },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "report_status", rename_all = "lowercase"))]
pub enum ReportStatus {
    Open,
    Dismissed,
    Actioned,
}

/// The longest note a reporter can add.
pub const REPORT_NOTE_MAX: usize = 1000;
/// Reports one person can file per hour, to keep the queue usable.
pub const REPORTS_PER_HOUR: i64 = 20;

/// Checks a reporter's note; blank becomes `None`.
pub fn clean_note(note: &str) -> Result<Option<String>, Invalid> {
    let note = note.trim();
    at_most(note, REPORT_NOTE_MAX, "notes are")?;
    Ok(Some(note.to_owned()).filter(|note| !note.is_empty()))
}

/// One open report, as the admin page lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportView {
    pub id: Uuid,
    pub target_kind: ReportTarget,
    pub target_id: Uuid,
    pub reason: ReportReason,
    pub note: Option<String>,
    /// The reported text as it was when reported.
    pub excerpt: String,
    pub reporter: PublicUser,
    /// Whose content it is; `None` if that account is gone.
    pub subject: Option<PublicUser>,
    pub subject_suspended: bool,
    /// How many people have reported the same thing, this report included.
    pub same_target_count: i64,
    pub created_at: DateTime<Utc>,
}

/// The objectionable-content filter App Review asks for (guideline 1.2):
/// turns away `text` with slurs, sexual content or things like "kill
/// yourself", so it's never posted. Everyday swearing gets through, as do
/// words that only look bad ("Scunthorpe", "homo sapiens"); reports catch
/// the rest. `what` names the text in the error ("post", "message").
///
/// Server only (the `server` feature): the word lists would add to the
/// wasm, so the browser lets it through and the server's answer shows the
/// error. Spelling tricks ("f4ggot", "n i g g e r") count, through
/// rustrict. It also blocks a few phrases it shouldn't ("rape crisis
/// center"), so the error says to reword rather than accuse.
pub fn check_text(text: &str, what: &str) -> Result<(), Invalid> {
    #[cfg(feature = "server")]
    if is_objectionable(text) {
        return Err(Invalid(format!(
            "that {what} has language SandHouse doesn't allow (see the Terms of service); try rewording it"
        )));
    }
    #[cfg(not(feature = "server"))]
    let _ = (text, what);
    Ok(())
}

#[cfg(feature = "server")]
fn is_objectionable(text: &str) -> bool {
    use std::sync::LazyLock;

    use rustrict::{Censor, Trie, Type};

    /// rustrict's words, plus phrases it reads wrongly across a space: "the
    /// entailment" holds "he entai", and "# Entailment" (a heading) "#entai",
    /// with `#` as an h.
    static WORDS: LazyLock<Trie> = LazyLock::new(|| {
        let mut words = Trie::default();
        for safe in ["he entail", "# entail", "#entail"] {
            words.set(safe, Type::SAFE);
        }
        words
    });

    // Severe only: moderate takes in "breast cancer" and "Moby Dick".
    let blocked = Type::OFFENSIVE & Type::SEVERE | Type::SEXUAL & Type::SEVERE | Type::MEAN & Type::SEVERE;
    let hits = |text: &str| Censor::from_str(text).with_trie(&WORDS).analyze().is(blocked);
    // Reading digits as letters ("p0rn") also spells words out of numbers
    // and what's beside them: "(500 ms" is "coom", "GPU (1.5B e" "pube".
    // So a hit counts only if it's still there with the numbers taken out.
    hits(text) && hits(&without_numbers(text))
}

/// `text` without its numbers, words like "500", "1.5B", "(~200" or "$10k":
/// two digits or more, before any letters. Leetspeak keeps its letters in
/// front ("n1gg3r") or has one digit ("5lut"), so it stays.
#[cfg(feature = "server")]
fn without_numbers(text: &str) -> String {
    fn is_number(word: &str) -> bool {
        let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
        let unit = word.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
        let digits = word[..word.len() - unit.len()].bytes().filter(u8::is_ascii_digit).count();
        digits >= 2 && !unit.contains(|c: char| c.is_ascii_digit())
    }
    text.split_whitespace().filter(|word| !is_number(word)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs_round_trip() {
        round_trips::<ReportTarget>();
        round_trips::<ReportReason>();
    }

    #[test]
    fn wire_names_are_unchanged() {
        // Both go over the wire by their Rust names.
        serializes_as(ReportTarget::User, "\"User\"");
        serializes_as(ReportReason::Spam, "\"Spam\"");
        serializes_as(ReportReason::Impersonation, "\"Impersonation\"");
    }

    #[test]
    fn notes() {
        assert_eq!(clean_note("   "), Ok(None));
        assert_eq!(clean_note(" spam link ").unwrap().as_deref(), Some("spam link"));
        assert!(clean_note(&"x".repeat(REPORT_NOTE_MAX + 1)).is_err());
    }

    #[cfg(feature = "server")]
    #[test]
    fn filter_blocks_slurs_and_sexual_content() {
        for text in [
            "you f4ggot",
            "n i g g e r",
            "n1gg3r",
            "go kill yourself",
            "send nudes",
            "free p0rn here",
            "the hentai site",
            "hentai at 100 fps",
        ] {
            assert!(check_text(text, "post").is_err(), "{text:?} got through");
        }
    }

    #[cfg(feature = "server")]
    #[test]
    fn filter_lets_ordinary_text_through() {
        for text in [
            "this fucking bug again",
            "Scunthorpe United fan board",
            "homo sapiens and the history of Nazi Germany",
            "an analysis of Moby Dick",
            "breast cancer research",
            "kill the process, then execute the script",
            "fn main() { let ass_ptr = 0; }",
            // Numbers read as letters, and words across a space.
            "LLM judges are too slow (500 ms–3 s)",
            "a single GPU (1.5B entailment + lightweight retrieval)",
            "the entailment model",
            "## Entailment results",
        ] {
            assert_eq!(check_text(text, "post"), Ok(()), "{text:?} was blocked");
        }
    }
}
