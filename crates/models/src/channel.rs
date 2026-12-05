//! A board's channels, Discord style: text channels to chat in, and voice
//! channels to talk in. Only members see them; the board's owner makes and
//! removes them. A text channel can be for chosen members only (`members`),
//! and a chat is one without a name, among a few members, that any of them
//! can start (`is_chat`), as in Slack.
//!
//! Direct messages are chats too: a chat between two people that isn't on
//! any board (`board_id` is `None`; see `conversation` for what's only
//! theirs, the message request). Everything here works the same in both.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::{Invalid, filled};
use uuid::Uuid;

use super::{
    user::{PublicUser, User, link_domain},
    work_item::{WorkItemInput, WorkItemState},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "channel_kind", rename_all = "lowercase"))]
pub enum ChannelKind {
    Text,
    Voice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Uuid,
    /// `None` for a direct chat. (Apps from before those never see one:
    /// only a board's channels are listed to them.)
    pub board_id: Option<Uuid>,
    pub kind: ChannelKind,
    /// For a chat, what its members named it, or empty to go by who's in
    /// it (`Channel::title`).
    pub name: String,
    /// Only these members see it, in the order they were added; `None` for
    /// a channel the whole board sees.
    #[serde(default)]
    pub members: Option<Vec<Uuid>>,
    /// A chat among `members`: any of them can add people or leave.
    #[serde(default)]
    pub is_chat: bool,
    /// Who made it, if they still have an account.
    #[serde(default)]
    pub created_by: Option<Uuid>,
}

impl Channel {
    pub const MAX_NAME: usize = 60;
    /// The most members a members-only channel or chat may have.
    pub const MAX_MEMBERS: usize = 1000;

    /// What to call it: `#name`'s name, or for a chat, who else is in it,
    /// named by `name_of` (just you, if nobody else is left).
    pub fn title(&self, me: Option<Uuid>, name_of: impl Fn(Uuid) -> Option<String>) -> String {
        if !self.is_chat {
            return self.name.clone();
        }
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let others: Vec<String> = self
            .members
            .iter()
            .flatten()
            .filter(|id| Some(**id) != me)
            .map(|id| name_of(*id).unwrap_or_else(|| "someone who left".to_owned()))
            .collect();
        Self::people_title(&others)
    }

    /// What a chat without a name is called: the `others` in it ("Ana,
    /// Ben", "Ana, Ben and 3 others").
    pub fn people_title(others: &[String]) -> String {
        match others.len() {
            0 => "Just you".to_owned(),
            1..=3 => others.join(", "),
            n => format!("{}, {} and {} others", others[0], others[1], n - 2),
        }
    }

    /// A chat's name as typed, trimmed and with runs of spaces made one.
    /// Unlike a text channel's, it keeps its capitals and spaces.
    pub fn normalize_chat_name(name: &str) -> String {
        name.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Checks a chat name that's been through `normalize_chat_name`. Empty
    /// is fine: the chat goes by who's in it.
    pub fn validate_chat_name(name: &str) -> Result<(), Invalid> {
        if name.is_empty() {
            return Ok(());
        }
        filled(name, Self::MAX_NAME, "the chat's name")?;
        check_text(name, "chat name")
    }

    /// Text channel names are written the way Discord shows them: lowercase,
    /// with dashes for spaces ("Level design" is `#level-design`). Voice
    /// channels keep what was typed. Trims either way.
    pub fn normalize_name(kind: ChannelKind, name: &str) -> String {
        let name = name.trim();
        match kind {
            ChannelKind::Voice => name.to_owned(),
            ChannelKind::Text => {
                let mut out = String::new();
                for word in name.split_whitespace() {
                    if !out.is_empty() {
                        out.push('-');
                    }
                    out.push_str(&word.to_lowercase());
                }
                out
            }
        }
    }

    /// Checks a name that's already been through `normalize_name`.
    pub fn validate_name(name: &str) -> Result<(), Invalid> {
        filled(name, Self::MAX_NAME, "the channel's name")?;
        check_text(name, "channel name")
    }

    /// Checks who's chosen for a members-only channel (beside whoever
    /// chooses): not too many.
    pub fn validate_members(members: &[Uuid]) -> Result<(), Invalid> {
        if members.len() > Self::MAX_MEMBERS {
            return Err("that's too many members for one channel".into());
        }
        Ok(())
    }

    /// Who a new chat `me` starts is with: `members` without `me`, each
    /// once. There must be someone, and room for `me` too.
    pub fn chat_members(me: Uuid, members: Vec<Uuid>) -> Result<Vec<Uuid>, Invalid> {
        let mut members: Vec<Uuid> = members.into_iter().filter(|member| *member != me).collect();
        members.sort_unstable();
        members.dedup();
        if members.is_empty() {
            return Err("choose who to chat with".into());
        }
        // `<`, not `<=`: the starter joins too, and isn't in `members`.
        if members.len() >= Self::MAX_MEMBERS {
            return Err(Self::too_many_in_chat());
        }
        Ok(members)
    }

    /// Checks adding `adding` people to a chat `already` this many are in.
    pub fn validate_chat_growth(already: usize, adding: usize) -> Result<(), Invalid> {
        if already + adding > Self::MAX_MEMBERS {
            return Err(Self::too_many_in_chat());
        }
        Ok(())
    }

    fn too_many_in_chat() -> Invalid {
        "that's too many people for one chat".into()
    }
}

/// A message in a text channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelMessage {
    pub id: Uuid,
    pub channel_id: Uuid,
    pub author: PublicUser,
    /// May be empty when it has `files`.
    pub body: String,
    pub created_at: DateTime<Utc>,
    /// What was sent with it, in the order it was attached.
    #[serde(default)]
    pub files: Vec<ChannelFile>,
    /// Its emoji reactions, in the order they were first given.
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    /// When its author last changed it, if they have.
    #[serde(default)]
    pub edited_at: Option<DateTime<Utc>>,
    /// For a reply in a thread, the message it's under.
    #[serde(default)]
    pub thread_id: Option<Uuid>,
    /// For a message with replies: how many, and the latest.
    #[serde(default)]
    pub thread: Option<ThreadSummary>,
    /// Deleted by its author while it had replies: shown as gone, its
    /// thread still under it. Its text and files are gone.
    #[serde(default)]
    pub deleted: bool,
    /// When it was pinned to the channel, if it is.
    #[serde(default)]
    pub pinned_at: Option<DateTime<Utc>>,
    /// Who pinned it, if they still have an account.
    #[serde(default)]
    pub pinned_by: Option<Uuid>,
    /// Sent by an app through a webhook, not by a person.
    #[serde(default)]
    pub from_app: bool,
}

/// A thread: the message it's under, and its replies, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelThread {
    pub root: ChannelMessage,
    pub replies: Vec<ChannelMessage>,
}

/// A chat as it opens, in one answer: when you'd last read it before now
/// (where its "New" line goes), its newest page of messages, newest first,
/// and the thread asked for with it (a link to one), if it's there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatOpen {
    pub read_at: Option<DateTime<Utc>>,
    pub messages: Vec<ChannelMessage>,
    #[serde(default)]
    pub thread: Option<ChannelThread>,
}

/// The replies under a message, as the channel shows them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadSummary {
    pub count: i64,
    pub last_at: DateTime<Utc>,
    /// Who replied last, most recent first, at most `THREAD_FACES`.
    pub people: Vec<PublicUser>,
}

/// How many of a thread's people show beside its reply count.
pub const THREAD_FACES: usize = 3;

/// Someone counts as typing for this long after their box last said so,
/// in seconds.
pub const TYPING_SECS: i64 = 6;

/// How often the box says you're still typing, in seconds: well within
/// `TYPING_SECS`.
pub const TYPING_PING_SECS: i64 = 3;

/// The most messages a channel can have pinned.
pub const MAX_PINS: i64 = 50;

/// What the server says when a channel has `MAX_PINS` already.
pub fn too_many_pins() -> String {
    format!("a channel can have at most {MAX_PINS} pinned messages; unpin one first")
}

/// Searching a chat's messages (`api::chats::search_chat`).
pub struct ChatSearch;

impl ChatSearch {
    /// The most messages one search finds, newest first.
    pub const LIMIT: i64 = 50;
    pub const MAX_TEXT: usize = 200;

    /// What to search for, trimmed, or why not.
    pub fn text(text: &str) -> Result<String, Invalid> {
        let text = text.trim();
        filled(text, Self::MAX_TEXT, "what to search for")?;
        Ok(text.to_owned())
    }
}

impl ChannelMessage {
    pub const MAX_BODY: usize = 4000;
    /// The most files one message can carry.
    pub const MAX_FILES: usize = 10;

    pub fn validate_body(body: &str) -> Result<(), Invalid> {
        filled(body, Self::MAX_BODY, "message")?;
        check_text(body, "message")
    }

    /// A message to send: some text, some files, or both.
    pub fn validate(body: &str, files: usize) -> Result<(), Invalid> {
        if files > Self::MAX_FILES {
            return Err(Invalid(format!("a message can carry at most {} files", Self::MAX_FILES)));
        }
        if files > 0 && body.is_empty() {
            return Ok(());
        }
        Self::validate_body(body)
    }
}

impl ChannelMessage {
    /// Whether `emoji` can go on the message: it's on it already, or there's
    /// room for another (`Reaction::MAX_PER_MESSAGE`).
    pub fn check_reaction(&self, emoji: &str) -> Result<(), Invalid> {
        let there = self.reactions.iter().any(|reaction| reaction.emoji == emoji);
        if there || self.reactions.len() < Reaction::MAX_PER_MESSAGE { Ok(()) } else { Err(Reaction::too_many()) }
    }

    /// Puts `user`'s `emoji` on the message (`on`), or takes it off: what
    /// the browser shows straight away, before the server has it. An emoji
    /// nobody's left on goes.
    pub fn set_reaction(&mut self, emoji: &str, user: Uuid, on: bool) {
        let at = self.reactions.iter().position(|reaction| reaction.emoji == emoji);
        match (at, on) {
            (Some(at), true) => {
                let users = &mut self.reactions[at].users;
                if !users.contains(&user) {
                    users.push(user);
                }
            }
            (None, true) => self.reactions.push(Reaction { emoji: emoji.to_owned(), users: vec![user] }),
            (Some(at), false) => {
                self.reactions[at].users.retain(|seen| *seen != user);
                if self.reactions[at].users.is_empty() {
                    self.reactions.remove(at);
                }
            }
            (None, false) => {}
        }
    }
}

/// Where the bare web addresses in `text` are (`https://…` or `http://…`,
/// not inside a word), as byte ranges: up to the next space or `<`, `>`,
/// `"`, less punctuation that ends the sentence rather than the address
/// (a `)` stays if the address opened one, as Wikipedia's do).
pub fn bare_urls(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("http").map(|at| at + from) {
        let rest = &text[at..];
        let scheme = ["https://", "http://"].into_iter().find(|scheme| rest.starts_with(scheme));
        let word_start = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let Some(scheme) = scheme.filter(|_| word_start) else {
            from = at + 4;
            continue;
        };
        let len = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).unwrap_or(rest.len());
        let mut url = &rest[..len];
        loop {
            let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~']);
            let trimmed = match trimmed.strip_suffix(')') {
                Some(shorter) if trimmed.matches('(').count() < trimmed.matches(')').count() => shorter,
                _ => trimmed,
            };
            if trimmed.len() == url.len() {
                break;
            }
            url = trimmed;
        }
        if url.len() > scheme.len() {
            found.push(at..at + url.len());
        }
        from = at + len.max(1);
    }
    found
}

/// Where the @mentions in `text` are (`@` and a username, not inside a
/// word or an email address), as byte ranges, `@` included.
pub fn mentions_in(text: &str) -> Vec<std::ops::Range<usize>> {
    let name_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        let before = text[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '@' || c == '/') {
            continue;
        }
        let rest = &text[at + 1..];
        let len = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        // A username can't end in `-`, but a sentence can ("@ana-").
        let name = rest[..len].trim_end_matches('-');
        if (User::MIN_USERNAME..=User::MAX_USERNAME).contains(&name.len()) {
            found.push(at..at + 1 + name.len());
        }
    }
    found
}

impl ChannelMessage {
    /// The usernames `body` @mentions, lowercased, once each.
    pub fn mentioned(body: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for range in mentions_in(body) {
            let name = body[range.start + 1..range.end].to_ascii_lowercase();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// A work item made from this message, to do: its first line for a
    /// title (cut to fit), and in the description the message quoted, its
    /// files, and where it came from (`place`, the channel or chat as it's
    /// named, at `link`).
    pub fn to_work_item(&self, place: &str, link: &str) -> WorkItemInput {
        let who = self.author.display_name();
        let title = match self.body.lines().map(title_of).find(|line| !line.is_empty()) {
            Some(line) => cut_title(line),
            None => format!("Files from {who}"),
        };
        let mut description = String::new();
        for line in self.body.trim().lines() {
            description.push_str(if line.trim().is_empty() { ">\n" } else { "> " });
            if !line.trim().is_empty() {
                description.push_str(line);
                description.push('\n');
            }
        }
        if !self.files.is_empty() {
            description.push('\n');
            for file in &self.files {
                description.push_str(&format!("- [{}]({})\n", link_text(&file.name), file.url()));
            }
        }
        if !description.is_empty() {
            description.push('\n');
        }
        description.push_str(&format!("From {} in [{}]({link})", link_text(who), link_text(place)));
        WorkItemInput { description, ..WorkItemInput::new(title, WorkItemState::Todo) }
    }

    /// The sites `body` links to, once each, for their icons
    /// (`user::link_domain`: https only).
    pub fn link_domains(body: &str) -> Vec<String> {
        let mut domains: Vec<String> = Vec::new();
        for range in bare_urls(body) {
            if let Some(domain) = link_domain(&body[range])
                && !domains.contains(&domain)
            {
                domains.push(domain);
            }
        }
        domains
    }
}

/// One emoji on a message, and who put it there, in the order they did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub users: Vec<Uuid>,
}

impl Reaction {
    /// The most different emoji one message can have, as in Discord.
    pub const MAX_PER_MESSAGE: usize = 20;

    /// Why a new emoji can't go on a message that has
    /// `MAX_PER_MESSAGE` already.
    pub fn too_many() -> Invalid {
        Invalid(format!("a message can have at most {} different reactions", Self::MAX_PER_MESSAGE))
    }

    /// Who reacted, for its tooltip: "Ana, Ben and you", "Ana and 4
    /// others". `name_of` names the others; one it can't is "someone who
    /// left".
    pub fn who(&self, me: Option<Uuid>, name_of: impl Fn(Uuid) -> Option<String>) -> String {
        const NAMED: usize = 3;
        let mine = me.is_some_and(|me| self.users.contains(&me));
        let others: Vec<String> = self
            .users
            .iter()
            .filter(|id| Some(**id) != me)
            .map(|id| name_of(*id).unwrap_or_else(|| "someone who left".to_owned()))
            .collect();
        let mut names: Vec<String> = others.iter().take(NAMED).cloned().collect();
        if mine {
            names.push("you".to_owned());
        }
        let rest = others.len().saturating_sub(NAMED);
        if rest > 0 {
            names.push(if rest == 1 { "1 other".to_owned() } else { format!("{rest} others") });
        }
        match names.split_last() {
            None => String::new(),
            Some((last, [])) => last.clone(),
            Some((last, first)) => format!("{} and {last}", first.join(", ")),
        }
    }
}

/// A file or picture sent in a text channel. Uploaded on its own first
/// (`api::chats::upload_chat_file`), then sent with a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelFile {
    pub id: Uuid,
    /// As it was called on the sender's computer (`clean_name`).
    pub name: String,
    pub content_type: String,
    /// In bytes, as stored: a picture is redrawn, so it may differ from
    /// what was sent.
    pub size: i64,
    /// Shown in the message, rather than offered as a download.
    pub is_image: bool,
    /// A picture's size in pixels, so the message has room for it before
    /// it loads.
    #[serde(default)]
    pub width: Option<i32>,
    #[serde(default)]
    pub height: Option<i32>,
}

impl ChannelFile {
    /// The biggest file that can be sent: 10 MB.
    pub const MAX_BYTES: usize = 10 * 1024 * 1024;
    pub const MAX_NAME: usize = 200;
    /// Files one person may upload in an hour.
    pub const HOURLY_LIMIT: i64 = 100;

    /// Where it's served from, to those who see its channel.
    pub fn url(&self) -> String {
        Self::url_of(self.id)
    }

    pub fn url_of(id: Uuid) -> String {
        format!("/api/channel-files/{id}")
    }

    /// A file's name made safe to keep and to offer back as a download:
    /// no folders, no control characters, at most `MAX_NAME` characters
    /// (its extension kept), and "file" if nothing's left.
    pub fn clean_name(name: &str) -> String {
        let base = crate::files::base_name(name);
        let cleaned: String = base.chars().filter(|c| !c.is_control() && *c != '"').collect();
        let cleaned = cleaned.trim().trim_start_matches('.').trim();
        if cleaned.is_empty() {
            return "file".to_owned();
        }
        if cleaned.chars().count() <= Self::MAX_NAME {
            return cleaned.to_owned();
        }
        let ext = cleaned.rsplit_once('.').map(|(_, ext)| ext).filter(|ext| ext.chars().count() <= 16).unwrap_or("");
        let keep = Self::MAX_NAME - if ext.is_empty() { 0 } else { ext.chars().count() + 1 };
        let stem: String = cleaned.chars().take(keep).collect();
        if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
    }

    /// Its size for people: "812 bytes", "34 KB", "2.4 MB".
    pub fn size_label(&self) -> String {
        size_label(self.size)
    }
}

pub use crate::files::size_label;

/// Someone in a voice channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceMember {
    pub channel_id: Uuid,
    pub user: PublicUser,
    pub muted: bool,
    pub joined_at: DateTime<Utc>,
    /// What they're in it from ("Mac app", "Chrome on Windows"; empty if
    /// it didn't say): for your own row, where else you're connected.
    #[serde(default)]
    pub device: String,
    /// Which app or tab of yours is in it (`VoiceDevice::session`): only
    /// on your own row, so this one can tell whether it's the one.
    #[serde(default)]
    pub session: Option<Uuid>,
}

/// How long, in seconds, a voice channel counts someone as in it after the
/// browser last checked in. The browser checks in well inside it (see
/// `ui::shell`'s voice state), so only a tab that's gone drops out.
pub const VOICE_TIMEOUT_SECS: i64 = 30;

/// A line of a message as a title: without the Markdown that starts a
/// heading, quote or list item.
fn title_of(line: &str) -> &str {
    let line = line.trim();
    let line = line.trim_start_matches('#').trim_start_matches('>').trim_start();
    line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).unwrap_or(line).trim()
}

/// `title` cut to fit a work item's, with an ellipsis if it was.
fn cut_title(title: &str) -> String {
    if title.chars().count() <= WorkItemInput::MAX_TITLE {
        return title.to_owned();
    }
    let mut cut: String = title.chars().take(WorkItemInput::MAX_TITLE - 1).collect();
    cut.push('…');
    cut
}

/// `text` safe inside a Markdown link's brackets.
fn link_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_search_text_is_trimmed_and_bounded() {
        assert_eq!(ChatSearch::text("  launch plan ").unwrap(), "launch plan");
        assert!(ChatSearch::text("   ").is_err());
        assert!(ChatSearch::text(&"a".repeat(ChatSearch::MAX_TEXT + 1)).is_err());
    }

    #[test]
    fn a_chat_is_with_others_once_each() {
        let (me, ana, ben) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        assert_eq!(Channel::chat_members(me, vec![ben, me, ana, ben]), Ok(vec![ana, ben]));
        assert!(Channel::chat_members(me, vec![me]).is_err(), "nobody else");
        let crowd: Vec<Uuid> = (10..10 + Channel::MAX_MEMBERS as u128).map(Uuid::from_u128).collect();
        assert!(Channel::chat_members(me, crowd).is_err(), "no room for the starter");
        assert!(Channel::validate_chat_growth(Channel::MAX_MEMBERS - 1, 1).is_ok());
        assert!(Channel::validate_chat_growth(Channel::MAX_MEMBERS, 1).is_err());
    }

    fn message(body: &str) -> ChannelMessage {
        ChannelMessage {
            id: Uuid::nil(),
            channel_id: Uuid::nil(),
            author: PublicUser { id: Uuid::nil(), username: Some("maya".into()), avatar_url: None },
            body: body.into(),
            created_at: DateTime::from_timestamp(1_760_000_000, 0).unwrap(),
            files: Vec::new(),
            reactions: Vec::new(),
            edited_at: None,
            thread_id: None,
            thread: None,
            deleted: false,
            pinned_at: None,
            pinned_by: None,
            from_app: false,
        }
    }

    #[test]
    fn a_message_becomes_a_work_item_to_do() {
        let item = message("## Fix the [login] bug\n\nIt fails on Safari.").to_work_item("#bugs", "/boards/b/c/c");
        assert_eq!(item.title, "Fix the [login] bug");
        assert_eq!(item.state, WorkItemState::Todo);
        assert_eq!(
            item.description,
            "> ## Fix the [login] bug\n>\n> It fails on Safari.\n\nFrom maya in [#bugs](/boards/b/c/c)"
        );
        assert!(item.validate().is_ok());

        let long = message(&"word ".repeat(100)).to_work_item("[team]", "/x");
        assert_eq!(long.title.chars().count(), WorkItemInput::MAX_TITLE);
        assert!(long.title.ends_with('…'));
        assert!(long.description.ends_with("in [\\[team\\]](/x)"));
        assert_eq!(message("").to_work_item("#a", "/x").title, "Files from maya");
    }

    #[test]
    fn text_channel_names_are_lowercase_and_dashed() {
        assert_eq!(Channel::normalize_name(ChannelKind::Text, "  Level   Design "), "level-design");
        assert_eq!(Channel::normalize_name(ChannelKind::Voice, "  Late Night Jam "), "Late Night Jam");
    }

    #[test]
    fn channel_names_need_something_and_must_fit() {
        assert!(Channel::validate_name("general").is_ok());
        assert!(Channel::validate_name("").is_err());
        assert!(Channel::validate_name(&"x".repeat(Channel::MAX_NAME + 1)).is_err());
    }

    #[test]
    fn chat_names_keep_their_case_and_may_be_empty() {
        assert_eq!(Channel::normalize_chat_name("  Launch   planning "), "Launch planning");
        assert!(Channel::validate_chat_name("").is_ok());
        assert!(Channel::validate_chat_name("Launch planning").is_ok());
        assert!(Channel::validate_chat_name(&"x".repeat(Channel::MAX_NAME + 1)).is_err());
    }

    #[test]
    fn unnamed_chats_go_by_who_else_is_in_them() {
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(Channel::people_title(&[]), "Just you");
        assert_eq!(Channel::people_title(&names(&["Ana", "Ben"])), "Ana, Ben");
        assert_eq!(Channel::people_title(&names(&["Ana", "Ben", "Chi", "Dee", "Eve"])), "Ana, Ben and 3 others");
    }

    #[test]
    fn messages_need_text_or_files() {
        assert!(ChannelMessage::validate("hi", 0).is_ok());
        assert!(ChannelMessage::validate("", 0).is_err());
        assert!(ChannelMessage::validate("", 1).is_ok());
        assert!(ChannelMessage::validate("", ChannelMessage::MAX_FILES + 1).is_err());
        assert!(ChannelMessage::validate(&"x".repeat(ChannelMessage::MAX_BODY + 1), 1).is_err());
    }

    #[test]
    fn bare_urls_are_found_without_the_punctuation_around_them() {
        let urls = |text: &str| bare_urls(text).into_iter().map(|range| text[range].to_owned()).collect::<Vec<_>>();
        assert_eq!(urls("see https://example.com."), ["https://example.com"]);
        assert_eq!(urls("(https://example.com/a)"), ["https://example.com/a"]);
        let wiki = "https://en.wikipedia.org/wiki/Rust_(language)";
        assert_eq!(urls(&format!("{wiki}, ok")), [wiki]);
        assert_eq!(urls("two: http://a.io/x?y=1 and <https://b.io>"), ["http://a.io/x?y=1", "https://b.io"]);
        assert_eq!(urls("[docs](https://docs.rs/sqlx)"), ["https://docs.rs/sqlx"]);
        assert!(urls("xhttps://nope.com https:// http").is_empty());
        assert_eq!(urls("héhttps://no.com é https://yes.com"), ["https://yes.com"]);
    }

    #[test]
    fn mentions_are_usernames_after_an_at_sign() {
        let found = |text: &str| mentions_in(text).into_iter().map(|range| text[range].to_owned()).collect::<Vec<_>>();
        assert_eq!(found("@ana, can you and @Ben_2 look?"), ["@ana", "@Ben_2"]);
        assert_eq!(found("(@ana-) and @x and ana@example.com"), ["@ana"]);
        assert_eq!(found("https://x.io/@ana @@ben é@chi"), Vec::<String>::new());
        assert_eq!(ChannelMessage::mentioned("@Ana and @ana and @ben"), ["ana", "ben"]);
    }

    #[test]
    fn messages_name_the_sites_they_link_to() {
        let body = "https://github.com/a and https://www.github.com/b, http://plain.org, https://docs.rs";
        assert_eq!(ChannelMessage::link_domains(body), ["github.com", "docs.rs"]);
    }

    #[test]
    fn reactions_go_on_and_come_off() {
        let (ana, ben) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut message = ChannelMessage {
            id: Uuid::nil(),
            channel_id: Uuid::nil(),
            author: PublicUser { id: ana, username: None, avatar_url: None },
            body: "hi".to_owned(),
            created_at: DateTime::from_timestamp(0, 0).unwrap(),
            files: Vec::new(),
            reactions: Vec::new(),
            edited_at: None,
            thread_id: None,
            thread: None,
            deleted: false,
            pinned_at: None,
            pinned_by: None,
            from_app: false,
        };
        message.set_reaction("👍", ana, true);
        message.set_reaction("👍", ana, true);
        message.set_reaction("🎉", ben, true);
        message.set_reaction("👍", ben, true);
        assert_eq!(
            message.reactions,
            [
                Reaction { emoji: "👍".to_owned(), users: vec![ana, ben] },
                Reaction { emoji: "🎉".to_owned(), users: vec![ben] },
            ]
        );
        message.set_reaction("🎉", ben, false);
        message.set_reaction("👍", ana, false);
        message.set_reaction("😀", ana, false);
        assert_eq!(message.reactions, [Reaction { emoji: "👍".to_owned(), users: vec![ben] }]);
    }

    #[test]
    fn reactions_say_who_gave_them() {
        let id = Uuid::from_u128;
        let names = ["Ana", "Ben", "Chi", "Dee", "Eve"];
        let name = |user: Uuid| names.get(user.as_u128() as usize - 1).map(|n| (*n).to_owned());
        let of = |users: &[u128]| Reaction { emoji: "👍".to_owned(), users: users.iter().map(|u| id(*u)).collect() };
        assert_eq!(of(&[1]).who(Some(id(9)), name), "Ana");
        assert_eq!(of(&[9]).who(Some(id(9)), name), "you");
        assert_eq!(of(&[1, 9, 2]).who(Some(id(9)), name), "Ana, Ben and you");
        assert_eq!(of(&[1, 2, 3, 4]).who(None, name), "Ana, Ben, Chi and 1 other");
        assert_eq!(of(&[1, 2, 3, 4, 5, 9]).who(Some(id(9)), name), "Ana, Ben, Chi, you and 2 others");
        assert_eq!(of(&[7]).who(None, name), "someone who left");
    }

    #[test]
    fn file_names_lose_folders_and_stay_short() {
        assert_eq!(ChannelFile::clean_name("C:\\Users\\me\\plan.pdf"), "plan.pdf");
        assert_eq!(ChannelFile::clean_name("../../etc/passwd"), "passwd");
        assert_eq!(ChannelFile::clean_name("  .hidden  "), "hidden");
        assert_eq!(ChannelFile::clean_name("a\u{0}b\n\"c\".txt"), "abc.txt");
        assert_eq!(ChannelFile::clean_name("///"), "file");
        let long = format!("{}.png", "x".repeat(300));
        let cleaned = ChannelFile::clean_name(&long);
        assert_eq!(cleaned.chars().count(), ChannelFile::MAX_NAME);
        assert!(cleaned.ends_with(".png"));
    }

    #[test]
    fn sizes_read_for_people() {
        assert_eq!(size_label(812), "812 bytes");
        assert_eq!(size_label(34 * 1024), "34 KB");
        assert_eq!(size_label(2_516_582), "2.4 MB");
    }
}
