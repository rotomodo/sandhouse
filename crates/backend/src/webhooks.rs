//! What apps and services send to a webhook (`routes::webhooks`), made
//! into a chat message: Markdown, as people's are. Two shapes are taken,
//! so whatever already posts to Discord or Slack can post here:
//!
//! - **Discord's** (`/api/webhooks/<id>/<secret>`): `content`, already
//!   Markdown, and `embeds`, each a quote under its title, with its fields.
//! - **Slack's** (`…/slack`): `text`, `blocks` (sections, headers,
//!   context) and `attachments`, in Slack's own markup (`*bold*`,
//!   `<url|label>`), turned into Markdown.
//!
//! Either may add `thread_key`: messages with the same one go in one
//! thread (`db::webhooks::post`). What a message can't hold is dropped
//! (Discord's `username` and `avatar_url`, files, colors), and a message
//! too long is cut short.

use serde::Deserialize;

use models::channel::ChannelMessage;

/// A message made from what was sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Incoming {
    /// Markdown; may be empty, which posting refuses.
    pub body: String,
    /// As sent, not yet trimmed (`models::webhook::clean_thread_key`).
    pub thread_key: Option<String>,
}

/// A body in Discord's shape.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Discord {
    content: Option<String>,
    embeds: Vec<Embed>,
    thread_key: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Embed {
    author: Option<Named>,
    title: Option<String>,
    url: Option<String>,
    description: Option<String>,
    fields: Vec<EmbedField>,
    footer: Option<Footer>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Named {
    name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EmbedField {
    name: String,
    value: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Footer {
    text: Option<String>,
}

impl Discord {
    pub fn into_message(self) -> Incoming {
        let mut parts: Vec<String> = self.content.into_iter().collect();
        parts.extend(self.embeds.into_iter().map(Embed::into_markdown));
        Incoming { body: finish(parts), thread_key: self.thread_key }
    }
}

impl Embed {
    /// A quote: its author, its title (a link, if it has one), what it
    /// says, its fields and its footer, each a paragraph.
    fn into_markdown(self) -> String {
        let mut lines = Vec::new();
        if let Some(author) = self.author.and_then(|author| author.name) {
            lines.push(format!("*{}*", author.trim()));
        }
        if let Some(title) = self.title.filter(|title| !title.trim().is_empty()) {
            lines.push(match self.url {
                Some(url) => format!("**[{}]({})**", title.trim(), url.trim()),
                None => format!("**{}**", title.trim()),
            });
        }
        lines.extend(self.description);
        for field in self.fields {
            lines.push(format!("**{}**\n{}", field.name.trim(), field.value.trim()));
        }
        if let Some(footer) = self.footer.and_then(|footer| footer.text) {
            lines.push(format!("*{}*", footer.trim()));
        }
        quote(&lines.join("\n\n"))
    }
}

/// A body in Slack's shape.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Slack {
    text: Option<String>,
    blocks: Vec<Block>,
    attachments: Vec<Attachment>,
    thread_key: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<TextObject>,
    fields: Vec<TextObject>,
    elements: Vec<TextObject>,
}

/// Slack's text object; `mrkdwn` ones are in its markup, `plain_text`
/// ones aren't.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TextObject {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Attachment {
    fallback: Option<String>,
    pretext: Option<String>,
    author_name: Option<String>,
    title: Option<String>,
    title_link: Option<String>,
    text: Option<String>,
    fields: Vec<AttachmentField>,
    footer: Option<String>,
    blocks: Vec<Block>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AttachmentField {
    title: String,
    value: String,
}

impl Slack {
    pub fn into_message(self) -> Incoming {
        let mut parts = Vec::new();
        // With blocks, `text` is only what notifications say.
        if self.blocks.is_empty() {
            parts.extend(self.text.as_deref().map(from_mrkdwn));
        } else {
            parts.extend(blocks_to_markdown(&self.blocks));
        }
        parts.extend(self.attachments.iter().filter_map(Attachment::to_markdown));
        Incoming { body: finish(parts), thread_key: self.thread_key }
    }
}

impl TextObject {
    fn to_markdown(&self) -> Option<String> {
        let text = self.text.as_deref()?;
        Some(if self.kind == "plain_text" { text.to_owned() } else { from_mrkdwn(text) })
    }
}

/// The blocks Slack shows text from, each a paragraph: a header in bold, a
/// section's text and fields, a context's elements on one line. Others
/// (images, dividers, buttons) are left out.
fn blocks_to_markdown(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .filter_map(|block| match block.kind.as_str() {
            "header" => block.text.as_ref()?.to_markdown().map(|text| format!("**{}**", text.trim())),
            "section" => {
                let parts: Vec<String> =
                    block.text.iter().chain(&block.fields).filter_map(TextObject::to_markdown).collect();
                (!parts.is_empty()).then(|| parts.join("\n\n"))
            }
            "context" => {
                let parts: Vec<String> = block.elements.iter().filter_map(TextObject::to_markdown).collect();
                (!parts.is_empty()).then(|| format!("*{}*", parts.join(" · ")))
            }
            _ => None,
        })
        .collect()
}

impl Attachment {
    /// Its text before it, then a quote of the rest, as Slack shows it;
    /// only its fallback if that's all it has.
    fn to_markdown(&self) -> Option<String> {
        let mut lines = Vec::new();
        if let Some(author) = &self.author_name {
            lines.push(format!("*{}*", author.trim()));
        }
        if let Some(title) = self.title.as_deref().filter(|title| !title.trim().is_empty()) {
            lines.push(match &self.title_link {
                Some(url) => format!("**[{}]({})**", title.trim(), url.trim()),
                None => format!("**{}**", title.trim()),
            });
        }
        lines.extend(self.text.as_deref().map(from_mrkdwn));
        for field in &self.fields {
            lines.push(format!("**{}**\n{}", field.title.trim(), from_mrkdwn(&field.value)));
        }
        lines.extend(blocks_to_markdown(&self.blocks));
        if let Some(footer) = &self.footer {
            lines.push(format!("*{}*", footer.trim()));
        }
        if lines.is_empty() {
            lines.extend(self.fallback.clone());
        }
        let pretext = self.pretext.as_deref().map(from_mrkdwn);
        match (pretext, lines.is_empty()) {
            (None, true) => None,
            (Some(pretext), true) => Some(pretext),
            (None, false) => Some(quote(&lines.join("\n\n"))),
            (Some(pretext), false) => Some(format!("{pretext}\n\n{}", quote(&lines.join("\n\n")))),
        }
    }
}

/// Slack's markup as Markdown: `<url|label>` a link, `<url>` the address,
/// `<!here>` `@here`, `*bold*` and `~struck~` doubled, and `&amp;`, `&lt;`
/// and `&gt;` (which Slack wants escaped) as themselves. `_italic_`,
/// quotes, lists and code are the same in both; nothing in code changes.
pub fn from_mrkdwn(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        // Code passes through as it is: a block, then a span.
        if let Some(after) = rest.strip_prefix("```") {
            let end = after.find("```").map_or(after.len(), |end| end + 3);
            out.push_str("```");
            out.push_str(&unescape(&after[..end]));
            rest = &after[end..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            out.push('`');
            out.push_str(&unescape(&after[..=end]));
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('<')
            && let Some(end) = after.find('>')
        {
            out.push_str(&angle(&after[..end]));
            rest = &after[end + 1..];
            continue;
        }
        let ch = rest.chars().next().unwrap_or_default();
        if (ch == '*' || ch == '~')
            && let Some(len) = emphasis(out.chars().next_back(), rest, ch)
        {
            let marker = if ch == '*' { "**" } else { "~~" };
            out.push_str(marker);
            out.push_str(&from_mrkdwn(&rest[1..len - 1]));
            out.push_str(marker);
            rest = &rest[len..];
            continue;
        }
        let next = rest[ch.len_utf8()..].find(['`', '<', '*', '~']).map_or(rest.len(), |at| at + ch.len_utf8());
        out.push_str(&unescape(&rest[..next]));
        rest = &rest[next..];
    }
    out
}

/// What's between `<` and `>` in Slack's markup.
fn angle(inner: &str) -> String {
    let (target, label) = match inner.split_once('|') {
        Some((target, label)) => (target, Some(label)),
        None => (inner, None),
    };
    // `<!here>`, `<!channel>`, `<!everyone>`; `<!date^…|fallback>` shows
    // its fallback.
    if let Some(special) = target.strip_prefix('!') {
        return match (special, label) {
            ("here" | "channel" | "everyone", _) => format!("@{special}"),
            (_, Some(label)) => unescape(label),
            (_, None) => String::new(),
        };
    }
    // A Slack person or channel: its name if given, else nothing useful.
    if target.starts_with('@') || target.starts_with('#') {
        return label.map_or_else(|| target.to_owned(), |label| format!("{}{}", &target[..1], unescape(label)));
    }
    let target = unescape(target);
    match label {
        Some(label) => format!("[{}]({target})", unescape(label)),
        None => target,
    }
}

/// How long `*bold*` (or `~struck~`) at the start of `rest` is, markers
/// included, if it is one: the marker opens at the start of a word, with
/// something right after it, and closes on the same line, right after
/// something and not inside a word.
fn emphasis(before: Option<char>, rest: &str, marker: char) -> Option<usize> {
    if before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let inner = &rest[1..];
    if inner.starts_with(char::is_whitespace) || inner.starts_with(marker) {
        return None;
    }
    let line = &inner[..inner.find('\n').unwrap_or(inner.len())];
    let close = line.find(marker)?;
    if close == 0 || line[..close].ends_with(char::is_whitespace) {
        return None;
    }
    if line[close + 1..].starts_with(char::is_alphanumeric) {
        return None;
    }
    Some(close + 2)
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// `text` as a Markdown quote.
fn quote(text: &str) -> String {
    text.lines()
        .map(|line| if line.is_empty() { ">".to_owned() } else { format!("> {line}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The parts as one message, each a paragraph, cut to what a message
/// holds.
fn finish(parts: Vec<String>) -> String {
    let parts: Vec<&str> = parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect();
    truncate(parts.join("\n\n"), ChannelMessage::MAX_BODY)
}

/// `text`, cut to at most `max` characters with an ellipsis, if longer.
fn truncate(mut text: String, max: usize) -> String {
    if let Some((cut, _)) = text.char_indices().nth(max) {
        let keep = text[..cut].char_indices().nth(max - 1).map_or(cut, |(at, _)| at);
        text.truncate(keep);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discord(json: &str) -> Incoming {
        serde_json::from_str::<Discord>(json).unwrap().into_message()
    }

    fn slack(json: &str) -> Incoming {
        serde_json::from_str::<Slack>(json).unwrap().into_message()
    }

    #[test]
    fn discord_content_is_markdown_already() {
        let message = discord(r#"{"content": "**Deploy** finished", "username": "CI", "thread_key": "run-7"}"#);
        assert_eq!(message.body, "**Deploy** finished");
        assert_eq!(message.thread_key.as_deref(), Some("run-7"));
    }

    #[test]
    fn discord_embeds_are_quotes_under_the_content() {
        let message = discord(
            r#"{"content": "Heads up", "embeds": [{
                "title": "API down", "url": "https://status.example.com/1",
                "description": "Timeout after 30s",
                "fields": [{"name": "Region", "value": "eu-west"}],
                "footer": {"text": "Monitor 12"}, "color": 15158332
            }]}"#,
        );
        assert_eq!(
            message.body,
            "Heads up\n\n> **[API down](https://status.example.com/1)**\n>\n> Timeout after 30s\n>\n> **Region**\n> eu-west\n>\n> *Monitor 12*"
        );
    }

    #[test]
    fn an_empty_body_makes_an_empty_message() {
        assert_eq!(discord("{}").body, "");
        assert_eq!(slack(r#"{"text": "   "}"#).body, "");
    }

    #[test]
    fn slack_markup_becomes_markdown() {
        assert_eq!(
            from_mrkdwn("*Build* failed on <https://ci.example.com/7|main>"),
            "**Build** failed on [main](https://ci.example.com/7)"
        );
        assert_eq!(from_mrkdwn("~old~ and _new_"), "~~old~~ and _new_");
        assert_eq!(from_mrkdwn("<!here> see <https://example.com>"), "@here see https://example.com");
        assert_eq!(from_mrkdwn("a &lt;b&gt; &amp; c"), "a <b> & c");
        assert_eq!(from_mrkdwn("<@U123|fred> said hi"), "@fred said hi");
        assert_eq!(from_mrkdwn("<!date^1392734382^{date}|Feb 18>"), "Feb 18");
    }

    #[test]
    fn slack_markup_leaves_code_and_stray_markers_alone() {
        assert_eq!(from_mrkdwn("run `a*b*c` now"), "run `a*b*c` now");
        assert_eq!(from_mrkdwn("```*x* <y>```"), "```*x* <y>```");
        assert_eq!(from_mrkdwn("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(from_mrkdwn("snake*case*word"), "snake*case*word");
        assert_eq!(from_mrkdwn("*not\nbold*"), "*not\nbold*");
        assert_eq!(from_mrkdwn("x < y"), "x < y");
    }

    #[test]
    fn slack_blocks_take_the_place_of_text() {
        let message = slack(
            r#"{"text": "fallback", "blocks": [
                {"type": "header", "text": {"type": "plain_text", "text": "Incident"}},
                {"type": "section", "text": {"type": "mrkdwn", "text": "*API* is down"},
                 "fields": [{"type": "mrkdwn", "text": "*Since*\n10:02"}]},
                {"type": "divider"},
                {"type": "context", "elements": [{"type": "mrkdwn", "text": "eu-west"}, {"type": "image"}]}
            ]}"#,
        );
        assert_eq!(message.body, "**Incident**\n\n**API** is down\n\n**Since**\n10:02\n\n*eu-west*");
    }

    #[test]
    fn slack_attachments_are_quotes_after_their_pretext() {
        let message = slack(
            r#"{"text": "Deploy", "attachments": [{
                "pretext": "New release", "title": "v1.2", "title_link": "https://example.com/r",
                "text": "*3* changes", "fields": [{"title": "By", "value": "fred", "short": true}],
                "color": "good"
            }, {"fallback": "Only this"}]}"#,
        );
        assert_eq!(
            message.body,
            "Deploy\n\nNew release\n\n> **[v1.2](https://example.com/r)**\n>\n> **3** changes\n>\n> **By**\n> fred\n\n> Only this"
        );
    }

    #[test]
    fn long_messages_are_cut_short() {
        let message = discord(&format!(r#"{{"content": "{}"}}"#, "é".repeat(ChannelMessage::MAX_BODY + 10)));
        assert_eq!(message.body.chars().count(), ChannelMessage::MAX_BODY);
        assert!(message.body.ends_with('…'));
        assert_eq!(truncate("short".to_owned(), 10), "short");
    }
}
