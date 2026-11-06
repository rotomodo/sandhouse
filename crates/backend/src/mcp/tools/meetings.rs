//! Meetings: listing those coming up, and scheduling, changing, skipping,
//! cancelling and answering them. The changes are the app's own
//! (`actions::meetings`); around them, times come as RFC 3339 and voice
//! channels by name, and a change is partial: what isn't given stays as it
//! is.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{BoardArgs, Ctx, Tool, ToolError, ToolResult, board_id, enum_schema, object, one_of, refused, uuid};
use crate::{
    actions::{self, Need},
    db,
};
use models::{
    board::Permission,
    channel::ChannelKind,
    meeting::{Answer, MAX_DURATION, MAX_NOTES, MAX_TITLE, MIN_DURATION, Meeting, MeetingInput, Repeat},
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_meetings",
        run: handler!(list_meetings),
        title: "List upcoming meetings",
        description: "A board's meetings on now and coming up, soonest first, with their times in UTC.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    Tool {
        name: "create_meeting",
        run: handler!(create_meeting),
        title: "Schedule a meeting",
        description: "Schedules a meeting on a board, once or repeating weekly or every two weeks, optionally in one of the board's voice channels, and tells the board's members. \
Meetings are for the whole board; there's no invite list. Give starts_at as RFC 3339 with its offset (2026-11-03T15:00:00-05:00) and the IANA time zone it's set in (America/New_York): \
repeats keep their wall-clock time there when the clocks change. Needs a role that may schedule meetings.",
        writes: true,
        destructive: false,
        schema: || object(meeting_fields(true), &["board_id", "title", "starts_at", "time_zone"]),
    },
    Tool {
        name: "update_meeting",
        run: handler!(update_meeting),
        title: "Change a meeting",
        description: "Changes any of a meeting's title, notes, start (moving every time it happens), length, time zone, repeat, end of repeats (\"\" for none) and voice channel (\"\" for none); \
what's left out stays. meeting_id comes from list_meetings. To call off one time of a series use skip_meeting; to stop it repeating, stop_meeting. Needs a role that may schedule meetings.",
        writes: true,
        destructive: false,
        schema: || object(meeting_fields(false), &["board_id", "meeting_id"]),
    },
    Tool {
        name: "skip_meeting",
        run: handler!(skip_meeting),
        title: "Skip one time of a meeting",
        description: "Calls off one time of a repeating meeting, keeping the rest. starts_at is that time's start, as list_meetings gives it. Needs a role that may schedule meetings.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({ "board_id": board_id(), "meeting_id": meeting_id(), "starts_at": time("When the time to skip starts, from list_meetings.") }),
                &["board_id", "meeting_id", "starts_at"],
            )
        },
    },
    Tool {
        name: "stop_meeting",
        run: handler!(stop_meeting),
        title: "Stop a meeting repeating",
        description: "Ends a repeating meeting after one of its times: that one still happens, none after it do. last_starts_at is that time's start, as list_meetings gives it. \
To call the whole meeting off, use cancel_meeting. Needs a role that may schedule meetings.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({ "board_id": board_id(), "meeting_id": meeting_id(), "last_starts_at": time("When the last time to keep starts, from list_meetings.") }),
                &["board_id", "meeting_id", "last_starts_at"],
            )
        },
    },
    Tool {
        name: "cancel_meeting",
        run: handler!(cancel_meeting),
        title: "Cancel a meeting",
        description: "Cancels a meeting, every time it happens, with everyone's answers: one you scheduled, or anyone's if your role may delete things. This can't be undone.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "meeting_id": meeting_id() }), &["board_id", "meeting_id"]),
    },
    Tool {
        name: "answer_meeting",
        run: handler!(answer_meeting),
        title: "Say whether you're going",
        description: "Says whether you're going to one time of a meeting (going, maybe or not_going), or takes your answer back (none). starts_at is that time's start, as list_meetings gives it; \
times that are over, or skipped, can't be answered.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "meeting_id": meeting_id(),
                    "starts_at": time("When that time of the meeting starts, from list_meetings."),
                    "answer": { "type": "string", "enum": ["going", "maybe", "not_going", "none"] },
                }),
                &["board_id", "meeting_id", "starts_at", "answer"],
            )
        },
    },
];

fn meeting_id() -> Value {
    uuid("The meeting's id, from list_meetings.")
}

fn time(description: &str) -> Value {
    json!({ "type": "string", "format": "date-time", "description": format!("{description} RFC 3339, e.g. 2026-11-03T15:00:00Z.") })
}

/// The fields of a new meeting (`new`), or of a change to one.
fn meeting_fields(new: bool) -> Value {
    let mut fields = json!({
        "board_id": board_id(),
        "title": { "type": "string", "minLength": 1, "maxLength": MAX_TITLE },
        "notes": { "type": "string", "maxLength": MAX_NOTES, "description": "What it's about; plain text." },
        "starts_at": time(if new { "When it (first) starts." } else { "When it first starts; moves every time it happens." }),
        "duration_minutes": { "type": "integer", "minimum": MIN_DURATION, "maximum": MAX_DURATION, "default": 60 },
        "time_zone": { "type": "string", "description": "The IANA time zone it's set in, e.g. Europe/London; repeats keep their local time there." },
        "repeat": enum_schema::<Repeat>(),
        "repeat_until": { "type": "string", "description": "RFC 3339: no time starts after this. Only for a repeating meeting; \"\" for no end." },
        "voice_channel": { "type": "string", "description": "The name of one of the board's voice channels to meet in; \"\" for none." },
    });
    if !new {
        fields["meeting_id"] = meeting_id();
    }
    fields
}

#[derive(Deserialize)]
struct MeetingFields {
    board_id: Uuid,
    meeting_id: Option<Uuid>,
    title: Option<String>,
    notes: Option<String>,
    starts_at: Option<String>,
    duration_minutes: Option<i32>,
    time_zone: Option<String>,
    repeat: Option<String>,
    repeat_until: Option<String>,
    voice_channel: Option<String>,
}

impl MeetingFields {
    /// Whether it changes nothing.
    fn is_empty(&self) -> bool {
        [
            &self.title,
            &self.notes,
            &self.starts_at,
            &self.time_zone,
            &self.repeat,
            &self.repeat_until,
            &self.voice_channel,
        ]
        .iter()
        .all(|field| field.is_none())
            && self.duration_minutes.is_none()
    }
}

/// `fields` over `input`: what's given replaces what's there.
async fn apply(
    ctx: &Ctx<'_>,
    board: Uuid,
    fields: &MeetingFields,
    mut input: MeetingInput,
) -> Result<MeetingInput, ToolError> {
    if let Some(title) = &fields.title {
        input.title = title.clone();
    }
    if let Some(notes) = &fields.notes {
        input.notes = notes.clone();
    }
    if let Some(starts_at) = &fields.starts_at {
        input.starts_at = parse_time("starts_at", starts_at)?;
    }
    if let Some(minutes) = fields.duration_minutes {
        input.duration_minutes = minutes;
    }
    if let Some(time_zone) = &fields.time_zone {
        input.time_zone = time_zone.clone();
    }
    if let Some(repeat) = &fields.repeat {
        let Some(repeat) = Repeat::from_slug(repeat) else {
            return refused(one_of::<Repeat>("repeat"));
        };
        input.repeat = repeat;
    }
    if let Some(until) = &fields.repeat_until {
        input.repeat_until = if until.trim().is_empty() { None } else { Some(parse_time("repeat_until", until)?) };
    }
    if let Some(name) = &fields.voice_channel {
        input.channel_id = voice_channel(ctx, board, name).await?;
    }
    Ok(input)
}

fn parse_time(field: &str, text: &str) -> Result<DateTime<Utc>, ToolError> {
    match DateTime::parse_from_rfc3339(text.trim()) {
        Ok(time) => Ok(time.into()),
        Err(_) => refused(format!(
            "{field} should be an RFC 3339 time with its offset, like 2026-11-03T15:00:00Z or 2026-11-03T10:00:00-05:00"
        )),
    }
}

/// The board's voice channel called `name` (ignoring case), or none for "".
async fn voice_channel(ctx: &Ctx<'_>, board: Uuid, name: &str) -> Result<Option<Uuid>, ToolError> {
    let name = name.trim().trim_start_matches('#');
    if name.is_empty() {
        return Ok(None);
    }
    let channels = db::channels::list(&ctx.state.db, board).await?;
    let voice: Vec<_> = channels.into_iter().filter(|channel| channel.kind == ChannelKind::Voice).collect();
    match voice.iter().find(|channel| channel.name.eq_ignore_ascii_case(name)) {
        Some(channel) => Ok(Some(channel.id)),
        None => {
            let names: Vec<&str> = voice.iter().map(|channel| channel.name.as_str()).collect();
            refused(format!("no voice channel \"{name}\" on this board; its voice channels are: {}", names.join(", ")))
        }
    }
}

async fn meeting_json(ctx: &Ctx<'_>, meeting: &Meeting) -> ToolResult {
    let channel = match meeting.channel_id {
        Some(id) => db::channels::find(&ctx.state.db, meeting.board_id, id).await?.map(|channel| channel.name),
        None => None,
    };
    Ok(json!({
        "meeting_id": meeting.id,
        "title": meeting.title,
        "notes": meeting.notes,
        "starts_at": meeting.starts_at,
        "duration_minutes": meeting.duration_minutes,
        "time_zone": meeting.time_zone,
        "repeats": meeting.repeat.slug(),
        "repeat_until": meeting.repeat_until,
        "voice_channel": channel,
        "scheduled_by": meeting.created_by.as_ref().and_then(|by| by.username.clone()),
        "url": ctx.url(format!("/boards/{}/meetings", meeting.board_id)),
    }))
}

async fn found(ctx: &Ctx<'_>, board: Uuid, meeting: Uuid) -> Result<Meeting, ToolError> {
    match db::meetings::find(&ctx.state.db, board, meeting).await? {
        Some(meeting) => Ok(meeting),
        None => refused("no such meeting on this board (see list_meetings)"),
    }
}

async fn list_meetings(ctx: &Ctx<'_>, args: BoardArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let upcoming = db::meetings::upcoming(&ctx.state.db, args.board_id, 25).await?;
    let occurrences: Vec<Value> = upcoming
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let meeting = upcoming.meeting(occurrence.meeting_id)?;
            Some(json!({
                "meeting_id": meeting.id,
                "title": meeting.title,
                "notes": meeting.notes,
                "starts_at": occurrence.occurs_at,
                "duration_minutes": meeting.duration_minutes,
                "time_zone": meeting.time_zone,
                "repeats": meeting.repeat.slug(),
                "going": occurrence.rsvps.iter()
                    .filter(|rsvp| rsvp.answer == Answer::Going)
                    .filter_map(|rsvp| rsvp.user.username.clone())
                    .collect::<Vec<_>>(),
            }))
        })
        .collect();
    Ok(json!({ "meetings": occurrences }))
}

async fn create_meeting(ctx: &Ctx<'_>, args: MeetingFields) -> ToolResult {
    // The board first, so an assistant without access hears that rather
    // than about a channel; the action's own check is then free.
    ctx.board(args.board_id, Need::Write(Permission::Meetings)).await?;
    let (Some(title), Some(starts_at), Some(time_zone)) = (&args.title, &args.starts_at, &args.time_zone) else {
        return refused("give a title, starts_at and time_zone");
    };
    let blank = MeetingInput {
        title: title.clone(),
        notes: String::new(),
        starts_at: parse_time("starts_at", starts_at)?,
        duration_minutes: 60,
        time_zone: time_zone.clone(),
        repeat: Repeat::None,
        repeat_until: None,
        channel_id: None,
    };
    let input = apply(ctx, args.board_id, &args, blank).await?;
    let id = actions::meetings::create(&ctx.actor, args.board_id, input).await?;
    meeting_json(ctx, &found(ctx, args.board_id, id).await?).await
}

async fn update_meeting(ctx: &Ctx<'_>, args: MeetingFields) -> ToolResult {
    let Some(meeting) = args.meeting_id else {
        return refused("which meeting? give meeting_id, from list_meetings");
    };
    ctx.board(args.board_id, Need::Write(Permission::Meetings)).await?;
    if args.is_empty() {
        return refused("give something to change");
    }
    let current = found(ctx, args.board_id, meeting).await?;
    let input = apply(ctx, args.board_id, &args, current.input()).await?;
    actions::meetings::update(&ctx.actor, args.board_id, meeting, input).await?;
    meeting_json(ctx, &found(ctx, args.board_id, meeting).await?).await
}

#[derive(Deserialize)]
struct MeetingArgs {
    board_id: Uuid,
    meeting_id: Uuid,
}

#[derive(Deserialize)]
struct OneTime {
    board_id: Uuid,
    meeting_id: Uuid,
    starts_at: String,
}

async fn skip_meeting(ctx: &Ctx<'_>, args: OneTime) -> ToolResult {
    let at = parse_time("starts_at", &args.starts_at)?;
    actions::meetings::skip(&ctx.actor, args.board_id, args.meeting_id, at).await?;
    Ok(json!({ "skipped": { "meeting_id": args.meeting_id, "starts_at": at } }))
}

#[derive(Deserialize)]
struct StopArgs {
    board_id: Uuid,
    meeting_id: Uuid,
    last_starts_at: String,
}

async fn stop_meeting(ctx: &Ctx<'_>, args: StopArgs) -> ToolResult {
    let last = parse_time("last_starts_at", &args.last_starts_at)?;
    actions::meetings::stop(&ctx.actor, args.board_id, args.meeting_id, last).await?;
    meeting_json(ctx, &found(ctx, args.board_id, args.meeting_id).await?).await
}

async fn cancel_meeting(ctx: &Ctx<'_>, args: MeetingArgs) -> ToolResult {
    actions::meetings::cancel(&ctx.actor, args.board_id, args.meeting_id).await?;
    Ok(json!({ "cancelled": args.meeting_id }))
}

#[derive(Deserialize)]
struct AnswerArgs {
    board_id: Uuid,
    meeting_id: Uuid,
    starts_at: String,
    answer: String,
}

async fn answer_meeting(ctx: &Ctx<'_>, args: AnswerArgs) -> ToolResult {
    let at = parse_time("starts_at", &args.starts_at)?;
    let answer = match args.answer.as_str() {
        "none" | "" => None,
        slug => match Answer::from_slug(slug) {
            Some(answer) => Some(answer),
            None => return refused("answer is one of going, maybe, not_going, none"),
        },
    };
    actions::meetings::answer(&ctx.actor, args.board_id, args.meeting_id, at, answer).await?;
    Ok(
        json!({ "meeting_id": args.meeting_id, "starts_at": at, "answer": answer.map_or("none", |answer| answer.slug()) }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tools::parse;

    #[test]
    fn times_need_an_offset() {
        assert!(parse_time("starts_at", "2026-11-03T15:00:00-05:00").is_ok());
        let utc = parse_time("starts_at", " 2026-11-03T20:00:00Z ").ok();
        assert_eq!(utc, parse_time("starts_at", "2026-11-03T15:00:00-05:00").ok());
        assert!(parse_time("starts_at", "2026-11-03 15:00").is_err());
        assert!(parse_time("starts_at", "tomorrow at 3").is_err());
    }

    #[test]
    fn an_empty_change_is_noticed() {
        let fields: MeetingFields = parse(&json!({ "board_id": Uuid::nil(), "meeting_id": Uuid::nil() })).ok().unwrap();
        assert!(fields.is_empty());
        let fields: MeetingFields = parse(&json!({ "board_id": Uuid::nil(), "duration_minutes": 30 })).ok().unwrap();
        assert!(!fields.is_empty());
    }
}
