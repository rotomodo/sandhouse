//! Personal access tokens: what an MCP client (an AI assistant, an editor,
//! a script) sends to act as you on your boards. Made and revoked on the
//! account page; shown once. What a token can do is the least of what it
//! says (`TokenAccess`, its boards), what the board allows (MCP turned on),
//! and what your role there allows. See docs/guides/mcp.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::slug::slug_enum;
use crate::text::{Invalid, at_most, required, trim_in_place};

slug_enum! {
    /// Whether a token may change things, or only read.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum TokenAccess {
        #[default]
        Read = "read" {
            label: "Read only",
            description: "Reads pages, work items, decks and meetings.",
        },
        Write = "write" {
            label: "Read and write",
            description: "Also writes pages, adds and changes work items and cards, and makes spaces, within what your role allows.",
        },
    }
}

/// A token, as its owner's list shows it. Never the token itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: Uuid,
    pub name: String,
    /// Its first characters, to tell tokens apart.
    pub prefix: String,
    pub access: TokenAccess,
    /// The boards it may touch; `None` for all of yours.
    pub boards: Option<Vec<TokenBoard>>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl ApiToken {
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }
}

/// A board a token is limited to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenBoard {
    pub id: Uuid,
    /// `None` if the board has since been deleted.
    pub name: Option<String>,
}

/// What someone fills in to make a token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewToken {
    pub name: String,
    pub access: TokenAccess,
    /// `None` for all your boards.
    pub boards: Option<Vec<Uuid>>,
    /// How many days it lasts; `None` until revoked.
    pub expires_in_days: Option<i64>,
}

impl NewToken {
    pub const MAX_NAME: usize = 60;
    pub const MAX_BOARDS: usize = 50;
    /// What the form offers for how long a token lasts.
    pub const EXPIRY_CHOICES: [Option<i64>; 4] = [Some(30), Some(90), Some(365), None];

    /// Trims the name, and puts the boards in order, each once.
    fn normalize(&mut self) {
        trim_in_place(&mut self.name);
        if let Some(boards) = &mut self.boards {
            boards.sort_unstable();
            boards.dedup();
        }
    }

    /// `normalize`, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        self.normalize();
        self.validate()?;
        Ok(self)
    }

    /// Checks a trimmed input. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        required(&self.name, "give the token a name, like the tool you'll use it with")?;
        at_most(&self.name, Self::MAX_NAME, "names are")?;
        if let Some(boards) = &self.boards {
            if boards.is_empty() {
                return Err("pick at least one board, or all of them".into());
            }
            if boards.len() > Self::MAX_BOARDS {
                return Err(Invalid(format!("a token can name at most {} boards", Self::MAX_BOARDS)));
            }
        }
        if let Some(days) = self.expires_in_days
            && !(1..=3650).contains(&days)
        {
            return Err("pick how long it lasts".into());
        }
        Ok(())
    }
}

/// A token just made: shown once, then only its prefix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CreatedToken {
    pub token: ApiToken,
    pub secret: String,
}

/// How many live tokens one person can have.
pub const MAX_TOKENS: i64 = 20;

/// Why a token wasn't made when someone has `MAX_TOKENS` already.
pub fn too_many_tokens() -> String {
    format!("you can have at most {MAX_TOKENS} tokens; revoke one you don't use")
}

/// What a personal token looks like: `sh_pat_` and 43 URL-safe characters.
pub const TOKEN_PREFIX: &str = "sh_pat_";

/// How many characters of a token its list shows.
pub const SHOWN_PREFIX: usize = TOKEN_PREFIX.len() + 6;

/// What the form says for how long a token lasts.
pub fn expiry_label(days: Option<i64>) -> String {
    match days {
        None => "Never expires".into(),
        Some(365) => "1 year".into(),
        Some(days) => format!("{days} days"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    fn input(name: &str) -> NewToken {
        NewToken { name: name.into(), access: TokenAccess::Read, boards: None, expires_in_days: Some(30) }
    }

    #[test]
    fn tokens_need_a_name_and_sensible_limits() {
        assert!(input("Claude Code").validate().is_ok());
        assert!(input("").validate().is_err());
        assert!(input(&"x".repeat(NewToken::MAX_NAME + 1)).validate().is_err());
        assert!(NewToken { boards: Some(vec![]), ..input("x") }.validate().is_err());
        assert!(NewToken { boards: Some(vec![Uuid::nil()]), ..input("x") }.validate().is_ok());
        assert!(NewToken { expires_in_days: Some(0), ..input("x") }.validate().is_err());
        assert!(NewToken { expires_in_days: None, ..input("x") }.validate().is_ok());
    }

    #[test]
    fn a_token_is_trimmed_and_names_each_board_once() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut token = NewToken { boards: Some(vec![b, a, b]), ..input("  Claude Code ") };
        token.normalize();
        assert_eq!((token.name.as_str(), token.boards), ("Claude Code", Some(vec![a, b])));
    }

    #[test]
    fn access_slugs_round_trip_and_are_the_wire_names() {
        round_trips::<TokenAccess>();
        serde_is_slug::<TokenAccess>();
        serializes_as(TokenAccess::Write, "\"write\"");
    }
}
