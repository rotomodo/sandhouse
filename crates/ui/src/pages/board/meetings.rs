//! `/boards/<id>/meetings`: the board's meetings on now and coming up,
//! grouped by day in your own time zone. Each time a meeting happens has
//! Going, Maybe and Can't go, who's coming, and from a little before it
//! starts, Join for its voice channel. Collaborators and up schedule and
//! change meetings in a dialog (`MeetingDialog`); a series' ⋯ menu also
//! skips one time or stops it repeating. Whoever scheduled a meeting, and
//! editors and up, cancel it.
//!
//! The overview's "Coming up" card (`ComingUp`) shows the next few.
//! That card and the side panel's link here only show once the board's
//! settings turn meetings on (`Board::show_meetings`); until then this
//! page says they're off (`MeetingsOff`).
//!
//! Times are the browser's (`ui::local_time`), so the list loads in the
//! browser only, not with the server's render.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, use_board};
use models::{
    board::Permission,
    channel::ChannelKind,
    meeting::{Answer, BoardMeetings, MAX_NOTES, MAX_TITLE, Meeting, MeetingInput, Occurrence, Repeat},
    user::PublicUser,
};
use crate::{
    Route,
    components::{
        Avatar, Dropdown, DropdownAction, DropdownSeparator, EmptyState, ErrorLine, LoadError, Loading, Mutation, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    error_text, keyed,
    local_time::{self, clock, day_heading, day_of, when},
    sleep,
};

const DIALOG: &str = "meeting-dialog";
/// How often what's on now (and Join) is checked, in milliseconds.
const TICK_MS: u32 = 30_000;
/// How many the overview's card shows.
const COMING_UP: usize = 3;
/// Lengths the form offers, in minutes.
const LENGTHS: [i32; 8] = [15, 30, 45, 60, 90, 120, 180, 240];

/// The board's meetings, loaded in the browser, and a way to load them
/// again after a change.
#[derive(Clone, Copy, PartialEq)]
struct Loaded {
    data: Signal<Option<Result<BoardMeetings, String>>>,
    reloads: Signal<u64>,
}

impl Loaded {
    fn reload(self) {
        let mut reloads = self.reloads;
        reloads += 1;
    }
}

fn use_meetings(board: Uuid) -> Loaded {
    let mut data = use_signal(|| None);
    let reloads = use_signal(|| 0u64);
    // An effect, so it only ever runs in the browser.
    use_effect(move || {
        let _ = reloads.read();
        spawn(async move {
            let fresh = api::meetings::board_meetings(board).await.map_err(|err| error_text(&err));
            data.set(Some(fresh));
        });
    });
    Loaded { data, reloads }
}

/// The time, kept current, for what's on now.
fn use_now() -> Signal<DateTime<Utc>> {
    let mut now = use_signal(Utc::now);
    use_future(move || async move {
        loop {
            sleep(TICK_MS).await;
            now.set(Utc::now());
        }
    });
    now
}

#[component]
pub fn MeetingsPage(id: Uuid) -> Element {
    let ctx = use_board();
    let loaded = use_meetings(id);
    let now = use_now();
    let dialog = use_signal(|| (0u64, None::<Meeting>));
    let error = use_signal(|| None::<String>);
    let (board_name, meetings_on) = {
        let board = ctx.board.read();
        (board.name.clone(), board.show_meetings)
    };
    let can_schedule = ctx.can(Permission::Meetings);

    let body = match &*loaded.data.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load the meetings", err } },
        Some(Ok(list)) if list.occurrences.is_empty() => rsx! {
            EmptyState { icon: icon::CALENDAR, title: "No meetings coming up",
                action: rsx! {
                    if can_schedule {
                        button { class: "button button-primary button-small", r#type: "button", onclick: move |_| open(dialog, None),
                            "Schedule a meeting"
                        }
                    }
                },
                if can_schedule {
                    "Schedule one for the board to get together."
                } else {
                    "When someone schedules one, it shows up here and in your inbox."
                }
            }
        },
        Some(Ok(list)) => {
            let days = by_day(&list.occurrences);
            rsx! {
                div { class: "mt-days",
                    for (day, occurrences) in days {
                        section { key: "{day}", class: "mt-day",
                            h2 { class: "mt-day-head", "{day_heading(occurrences[0].occurs_at, now())}" }
                            ul { class: "mt-list",
                                for occurrence in occurrences {
                                    if let Some(meeting) = list.meeting(occurrence.meeting_id) {
                                        OccurrenceCard {
                                            key: "{occurrence.meeting_id}-{occurrence.occurs_at.timestamp()}",
                                            meeting: meeting.clone(),
                                            occurrence: occurrence.clone(),
                                            you: list.you.clone(),
                                            now: now(),
                                            loaded,
                                            dialog,
                                            error,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        document::Title { "Meetings · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if can_schedule {
                    button { class: "button button-primary button-small", r#type: "button", onclick: move |_| open(dialog, None),
                        Icon { paths: icon::PLUS, size: 14 }
                        "Schedule"
                    }
                }
            },
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::CALENDAR, size: 16 }
                span { class: "wk-crumb-label", "Meetings" }
            }
        }
        div { class: "bw-scroll",
            div { class: "mt-page",
                if !meetings_on {
                    MeetingsOff { id }
                }
                ErrorLine { error: error() }
                {body}
                p { class: "mt-zone-note", "Times are in your time zone." }
            }
        }
        MeetingDialog { dialog, loaded }
    }
}

/// Atop the page while the board's settings have meetings off. The page
/// still opens (from an invite in the inbox, or a link), but nothing in the
/// board points here.
#[component]
fn MeetingsOff(id: Uuid) -> Element {
    let ctx = use_board();
    rsx! {
        div { class: "mt-off", role: "status",
            Icon { paths: icon::CALENDAR, size: 16 }
            span { class: "mt-off-text", "Meetings are off for this board, so they aren't in the side panel or on the overview." }
            if ctx.can(Permission::Customize) {
                Link { class: "button button-ghost button-small", to: Route::BoardSettingsPage { id, tab: "general".into() },
                    "Turn them on"
                }
            }
        }
    }
}

/// Occurrences, soonest first, grouped by the day they fall on here.
fn by_day(occurrences: &[Occurrence]) -> Vec<(NaiveDate, Vec<Occurrence>)> {
    let mut days: Vec<(NaiveDate, Vec<Occurrence>)> = Vec::new();
    for occurrence in occurrences {
        let day = day_of(occurrence.occurs_at);
        match days.last_mut() {
            Some((last, list)) if *last == day => list.push(occurrence.clone()),
            _ => days.push((day, vec![occurrence.clone()])),
        }
    }
    days
}

/// One time a meeting happens: when, where, who's coming, and your answer.
#[component]
fn OccurrenceCard(
    meeting: Meeting,
    occurrence: Occurrence,
    you: Option<PublicUser>,
    now: DateTime<Utc>,
    loaded: Loaded,
    dialog: Signal<(u64, Option<Meeting>)>,
    error: Signal<Option<String>>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut confirming = use_signal(|| false);
    // Its errors show atop the page.
    let action = Mutation { busy: use_signal(|| false), error };
    let at = occurrence.occurs_at;
    let id = meeting.id;
    let mine = you.as_ref().and_then(|you| occurrence.answer_of(you.id));
    let on = meeting.is_on(at, now);
    let channel = meeting.channel_id.and_then(|channel| ctx.channel(channel)).filter(|channel| channel.kind == ChannelKind::Voice);
    let can_edit = ctx.can(Permission::Meetings);
    let access = ctx.board.read().access.clone();
    let can_cancel = matches!((&you, &access), (Some(you), Some(access)) if meeting.cancellable_by(you.id, access));
    let series = meeting.repeat != Repeat::None;
    let going: Vec<PublicUser> = occurrence.with_answer(Answer::Going).cloned().collect();
    let count = |answer| occurrence.with_answer(answer).count();

    let answer = move |picked: Answer, you: PublicUser| {
        // Picking your answer again takes it back.
        let next = if mine == Some(picked) { None } else { Some(picked) };
        let mut data = loaded.data;
        if let Some(Ok(list)) = data.write().as_mut()
            && let Some(shown) = list.occurrences.iter_mut().find(|o| o.meeting_id == id && o.occurs_at == at)
        {
            shown.answered(&you, next);
        }
        spawn(async move {
            if let Err(err) = api::meetings::answer_meeting(board, id, at, next).await {
                error.set(Some(format!("Couldn't save your answer: {}", error_text(&err))));
                loaded.reload();
            }
        });
    };
    let run = move |which: Action| {
        let call = async move {
            match which {
                Action::Skip => api::meetings::skip_meeting(board, id, at).await,
                Action::Stop => api::meetings::stop_meeting(board, id, at).await,
                Action::Cancel => api::meetings::cancel_meeting(board, id).await,
            }
        };
        action.run_with(
            call,
            move |()| {
                confirming.set(false);
                loaded.reload();
            },
            move |err| {
                confirming.set(false);
                Some(format!("Couldn't change the meeting: {}", error_text(&err)))
            },
        );
    };
    let edit = meeting.clone();
    let answers = Answer::ALL.map(|option| {
        let you = you.clone();
        rsx! {
            button {
                key: "{option.label()}",
                class: if mine == Some(option) { "mt-answer mt-answer-on" } else { "mt-answer" },
                r#type: "button",
                "aria-pressed": mine == Some(option),
                disabled: you.is_none(),
                onclick: move |_| {
                    if let Some(you) = you.clone() {
                        answer(option, you);
                    }
                },
                "{option.label()}"
                if count(option) > 0 {
                    span { class: "mt-answer-count", "{count(option)}" }
                }
            }
        }
    });

    rsx! {
        li { class: if on { "card mt-card mt-card-on" } else { "card mt-card" },
            div { class: "mt-when",
                span { class: "mt-clock", "{clock(at)}" }
                span { class: "mt-until", "{clock(meeting.ends(at))}" }
            }
            div { class: "mt-body",
                div { class: "mt-title-row",
                    h3 { class: "mt-title", "{meeting.title}" }
                    if on {
                        span { class: "mt-now", "On now" }
                    }
                    if can_edit || can_cancel {
                        Dropdown {
                            id: format!("meeting-{id}-{}", at.timestamp()),
                            class: "page-action mt-menu",
                            label: format!("More: {}", meeting.title),
                            align_end: true,
                            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                            if can_edit {
                                DropdownAction { onclick: move |_| open(dialog, Some(edit.clone())),
                                    Icon { paths: icon::PENCIL, size: 16 }
                                    span { class: "dropdown-item-text", if series { "Change the series" } else { "Change it" } }
                                }
                            }
                            if can_edit && series {
                                DropdownAction { onclick: move |_| run(Action::Skip),
                                    Icon { paths: icon::CLOSE, size: 16 }
                                    span { class: "dropdown-item-text", "Skip this one" }
                                }
                                DropdownAction { onclick: move |_| run(Action::Stop),
                                    Icon { paths: icon::CHECK, size: 16 }
                                    span { class: "dropdown-item-text", "Make this the last one" }
                                }
                            }
                            if can_cancel {
                                DropdownSeparator {}
                                DropdownAction { danger: true, onclick: move |_| confirming.set(true),
                                    Icon { paths: icon::TRASH, size: 16 }
                                    span { class: "dropdown-item-text", if series { "Cancel the series" } else { "Cancel the meeting" } }
                                }
                            }
                        }
                    }
                }
                p { class: "mt-meta",
                    "{meeting.repeat.label()}"
                    if let Some(channel) = &channel {
                        " · in "
                        Link { to: Route::VoiceChannel { id: board, channel: channel.id }, "{channel.name}" }
                    }
                    if let Some(by) = &meeting.created_by {
                        " · scheduled by {by.display_name()}"
                    }
                }
                if !meeting.notes.is_empty() {
                    p { class: "mt-notes", "{meeting.notes}" }
                }
                if confirming() {
                    div { class: "mt-confirm", role: "alert",
                        p {
                            if series { "Cancel every time this meets, for everyone?" } else { "Cancel this meeting for everyone?" }
                        }
                        button { class: "button button-danger button-small", r#type: "button", disabled: action.busy(), onclick: move |_| run(Action::Cancel),
                            if series { "Cancel the series" } else { "Cancel it" }
                        }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Keep it" }
                    }
                }
                div { class: "mt-foot",
                    div { class: "mt-answers", role: "group", "aria-label": "Are you going?",
                        for button in answers {
                            {button}
                        }
                    }
                    if !going.is_empty() {
                        ul { class: "mt-going", "aria-label": "Going",
                            for person in going.iter().take(8) {
                                li { key: "{person.id}", title: "{person.display_name()}",
                                    Avatar { user_id: person.id, url: person.avatar_url.clone(), size: 24 }
                                }
                            }
                            if going.len() > 8 {
                                li { class: "mt-going-more", "+{going.len() - 8}" }
                            }
                        }
                    }
                    if meeting.joinable(at, now) {
                        if let Some(channel) = &channel {
                            Link { class: "button button-primary button-small mt-join", to: Route::VoiceChannel { id: board, channel: channel.id },
                                Icon { paths: icon::SPEAKER, size: 16 }
                                "Join"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Skip,
    Stop,
    Cancel,
}

/// The overview's card: the next few meetings, with Join for one that's
/// about to start.
#[component]
pub(super) fn ComingUp(id: Uuid) -> Element {
    let ctx = use_board();
    let loaded = use_meetings(id);
    let now = use_now();
    // Not until it's loaded, rather than a flash of "nothing".
    let Some(Ok(list)) = &*loaded.data.read() else {
        return rsx! {};
    };
    let next: Vec<(Meeting, Occurrence)> = list
        .occurrences
        .iter()
        .filter_map(|o| list.meeting(o.meeting_id).map(|meeting| (meeting.clone(), o.clone())))
        .take(COMING_UP)
        .collect();
    if next.is_empty() && !ctx.can(Permission::Meetings) {
        return rsx! {};
    }

    rsx! {
        section { class: "card board-section mt-coming",
            div { class: "mt-coming-head",
                h2 { "Coming up" }
                Link { class: "mt-coming-all", to: Route::MeetingsPage { id },
                    if next.is_empty() { "Schedule a meeting" } else { "All meetings" }
                }
            }
            if next.is_empty() {
                p { class: "mt-coming-empty", "No meetings scheduled." }
            } else {
                ul { class: "mt-coming-list",
                    for (meeting, occurrence) in next {
                        li { key: "{meeting.id}-{occurrence.occurs_at.timestamp()}", class: "mt-coming-row",
                            span { class: "mt-coming-icon", Icon { paths: icon::CALENDAR, size: 16 } }
                            Link { class: "mt-coming-text", to: Route::MeetingsPage { id },
                                strong { "{meeting.title}" }
                                span {
                                    if meeting.is_on(occurrence.occurs_at, now()) {
                                        "On now"
                                    } else {
                                        "{capitalized(&when(occurrence.occurs_at, now()))}"
                                    }
                                    {going_text(&occurrence)}
                                }
                            }
                            if meeting.joinable(occurrence.occurs_at, now()) {
                                if let Some(channel) = meeting.channel_id {
                                    Link { class: "button button-primary button-small", to: Route::VoiceChannel { id, channel }, "Join" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn going_text(occurrence: &Occurrence) -> String {
    match occurrence.with_answer(Answer::Going).count() {
        0 => String::new(),
        n => format!(" · {n} going"),
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn open(mut dialog: Signal<(u64, Option<Meeting>)>, meeting: Option<Meeting>) {
    let opened = dialog.peek().0 + 1;
    dialog.set((opened, meeting));
    popover::show(DIALOG);
}

/// Scheduling a meeting, or changing one (a series, all of it). A popover,
/// like the space dialog.
#[component]
fn MeetingDialog(dialog: Signal<(u64, Option<Meeting>)>, loaded: Loaded) -> Element {
    let (opened, meeting) = dialog.read().clone();
    let title = if meeting.is_some() { "Change the meeting" } else { "Schedule a meeting" };
    rsx! {
        PopoverDialog { id: DIALOG, class: "mt-dialog", title,
            // Keyed, so each opening starts with a fresh form.
            {keyed(rsx! { MeetingForm { key: "{opened}", meeting, loaded } })}
        }
    }
}

#[component]
fn MeetingForm(meeting: Option<Meeting>, loaded: Loaded) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let editing = meeting.as_ref().map(|meeting| meeting.id);
    let first = meeting.as_ref().map(|meeting| meeting.starts_at).unwrap_or_else(next_hour);
    let mut title = use_signal(|| meeting.as_ref().map(|m| m.title.clone()).unwrap_or_default());
    let mut starts = use_signal(|| local_time::to_input(first));
    let mut length = use_signal(|| meeting.as_ref().map_or(60, |m| m.duration_minutes));
    let mut repeat = use_signal(|| meeting.as_ref().map_or(Repeat::None, |m| m.repeat));
    let mut until = use_signal(|| meeting.as_ref().and_then(|m| m.repeat_until).map(local_time::to_date_input).unwrap_or_default());
    let mut channel = use_signal(|| meeting.as_ref().and_then(|m| m.channel_id));
    let mut notes = use_signal(|| meeting.as_ref().map(|m| m.notes.clone()).unwrap_or_default());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let voice: Vec<(Uuid, String)> = ctx
        .nav
        .read()
        .channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Voice)
        .map(|channel| (channel.id, channel.name.clone()))
        .collect();
    let mut lengths = LENGTHS.to_vec();
    if !lengths.contains(&length()) {
        lengths.push(length());
        lengths.sort();
    }

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let Some(starts_at) = local_time::from_input(&starts.peek()) else {
            error.set(Some("Pick a day and time for it.".into()));
            return;
        };
        let repeat_until = match until.peek().trim() {
            "" => None,
            day => match local_time::end_of_date_input(day) {
                Some(end) => Some(end),
                None => {
                    error.set(Some("Pick the day it stops repeating, or leave it empty.".into()));
                    return;
                }
            },
        };
        busy.set(true);
        error.set(None);
        spawn(async move {
            let input = MeetingInput {
                title: title.peek().clone(),
                notes: notes.peek().clone(),
                starts_at,
                duration_minutes: length(),
                time_zone: local_time::time_zone().await,
                repeat: repeat(),
                repeat_until,
                channel_id: channel(),
            }
            .cleaned();
            let checked = match editing {
                None => input.validate_new(Utc::now()),
                Some(_) => input.validate(),
            };
            let result = match checked {
                Err(err) => Err(err),
                Ok(()) => match editing {
                    None => api::meetings::create_meeting(board, input).await.map(|_| ()),
                    Some(meeting) => api::meetings::update_meeting(board, meeting, input).await,
                }
                .map_err(|err| error_text(&err)),
            };
            match result {
                Ok(()) => {
                    popover::hide(DIALOG);
                    loaded.reload();
                }
                Err(err) => error.set(Some(capitalized(&err))),
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "form mt-form", onsubmit: submit, novalidate: true,
            label { r#for: "meeting-title", "Title" }
            input {
                id: "meeting-title",
                r#type: "text",
                required: true,
                autocomplete: "off",
                maxlength: MAX_TITLE as i64,
                placeholder: "Weekly sync",
                value: "{title}",
                oninput: move |event| title.set(event.value()),
            }
            div { class: "mt-form-row",
                div { class: "mt-form-field",
                    label { r#for: "meeting-starts", if editing.is_some() && repeat() != Repeat::None { "First one" } else { "When" } }
                    input {
                        id: "meeting-starts",
                        r#type: "datetime-local",
                        required: true,
                        value: "{starts}",
                        oninput: move |event| starts.set(event.value()),
                    }
                }
                div { class: "mt-form-field",
                    label { r#for: "meeting-length", "How long" }
                    select {
                        id: "meeting-length",
                        onchange: move |event| {
                            if let Ok(minutes) = event.value().parse() {
                                length.set(minutes);
                            }
                        },
                        for minutes in lengths {
                            option { key: "{minutes}", value: "{minutes}", selected: minutes == length(), "{length_label(minutes)}" }
                        }
                    }
                }
            }
            div { class: "mt-form-row",
                div { class: "mt-form-field",
                    label { r#for: "meeting-repeat", "Repeats" }
                    select {
                        id: "meeting-repeat",
                        onchange: move |event| {
                            if let Some(picked) = Repeat::from_slug(&event.value()) {
                                repeat.set(picked);
                            }
                        },
                        for option in Repeat::ALL {
                            option { key: "{option.slug()}", value: "{option.slug()}", selected: option == repeat(), "{option.label()}" }
                        }
                    }
                }
                if repeat() != Repeat::None {
                    div { class: "mt-form-field",
                        label { r#for: "meeting-until", "Until (optional)" }
                        input {
                            id: "meeting-until",
                            r#type: "date",
                            value: "{until}",
                            oninput: move |event| until.set(event.value()),
                        }
                    }
                }
            }
            label { r#for: "meeting-channel", "Where" }
            select {
                id: "meeting-channel",
                onchange: move |event| channel.set(event.value().parse().ok()),
                option { value: "", selected: channel().is_none(), "No voice channel" }
                for (id, name) in voice {
                    option { key: "{id}", value: "{id}", selected: channel() == Some(id), "🔊 {name}" }
                }
            }
            label { r#for: "meeting-notes", "Notes (optional)" }
            textarea {
                id: "meeting-notes",
                rows: 3,
                maxlength: MAX_NOTES as i64,
                placeholder: "What it's for, or a link to the agenda",
                value: "{notes}",
                oninput: move |event| notes.set(event.value()),
            }
            if editing.is_some() {
                p { class: "form-hint", "Moving it clears answers for times it no longer meets." }
            }
            ErrorLine { error: error() }
            div { class: "contact-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                    if editing.is_none() { "Schedule" } else { "Save" }
                }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": DIALOG,
                    "popovertargetaction": "hide",
                    "Cancel"
                }
            }
        }
    }
}

/// The next whole hour, for a new meeting's time.
fn next_hour() -> DateTime<Utc> {
    let now = Utc::now();
    let hour = now - Duration::seconds(now.timestamp() % 3600) - Duration::nanoseconds(now.timestamp_subsec_nanos().into());
    hour + Duration::hours(1)
}

fn length_label(minutes: i32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} minutes"),
        (1, 0) => "1 hour".to_owned(),
        (h, 0) => format!("{h} hours"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_plainly() {
        assert_eq!(length_label(30), "30 minutes");
        assert_eq!(length_label(60), "1 hour");
        assert_eq!(length_label(90), "1 h 30 min");
        assert_eq!(length_label(180), "3 hours");
    }

    #[test]
    fn a_new_meeting_starts_on_the_hour() {
        let hour = next_hour();
        assert_eq!(hour.timestamp() % 3600, 0);
        assert!(hour > Utc::now());
    }
}
