//! `/boards/<id>/v/<channel>`: a voice channel. A stage with a tile for
//! everyone who's in (speaking, muted, still connecting), and Join, or
//! Mute, Deafen, Share screen and Leave once you're in.
//!
//! Once someone shares their screen the stage turns into a spotlight, as in
//! Meet or Discord: the screen big, everyone else (and any other screens)
//! in a strip under it; click a screen in the strip to bring it up. Full
//! screen (the button, or double-clicking the screen) puts the spotlight
//! over the whole display, with the call's buttons showing while the mouse
//! moves.
//!
//! Being in is the shell's (`ui::voice`), not this page's, so you stay in
//! as you move around; who's in comes from the board's side panel contents
//! (`BoardNav::voice`), which the layout refetches as you join, leave or
//! mute and every so often for everyone else. Once you're in, the call
//! itself (`VoiceState::call`) says who's speaking, muted and sharing as it
//! happens, and your own tile follows what you just did straight away.
//! In from another device of yours, the page says where, and offers to
//! connect from this one instead.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    channel::{ChannelHead, MissingChannel},
    use_board,
};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine,
        icon::{self, Icon},
    },
    keyed,
    shell::use_me,
    sleep,
    voice::{Call, CallStatus, Link as PeerLink, VoiceConnection, VoiceState, attach_screen, can_share, use_voice},
};
use models::{
    channel::{Channel, ChannelKind, VoiceMember},
    user::PublicUser,
};

/// How long the full screen's buttons stay after the mouse stops, in
/// milliseconds.
const AWAKE_MS: u32 = 2_500;

#[component]
pub fn VoiceChannel(id: Uuid, channel: Uuid) -> Element {
    let ctx = use_board();
    // Which tile is yours.
    let me = use_me().map(PublicUser::from);

    let Some(found) =
        ctx.channel(channel).filter(|found| found.kind == ChannelKind::Voice && found.board_id == Some(id))
    else {
        return rsx! { MissingChannel {} };
    };

    // Keyed, so moving to another channel starts fresh.
    keyed(rsx! { VoiceView { key: "{channel}", channel: found, me } })
}

/// Where you're in voice from, if it's another device of yours: the
/// board's row for you, when this app or tab isn't the one in.
pub(crate) fn on_other_device(voice: VoiceState, members: &[VoiceMember], me: Option<Uuid>) -> Option<VoiceMember> {
    let me = me?;
    let mine = members.iter().find(|member| member.user.id == me)?;
    let here = mine.session == Some(voice.session) || voice.is_in(mine.channel_id);
    (!here).then(|| mine.clone())
}

/// What to call another device of yours: its name, or "another device".
pub(crate) fn device_name(member: &VoiceMember) -> &str {
    if member.device.is_empty() { "another device" } else { &member.device }
}

#[component]
fn VoiceView(channel: Channel, me: Option<PublicUser>) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let shareable = use_resource(can_share);
    let mut focus = use_signal(|| None::<Uuid>);
    let mut full = use_signal(|| false);

    let current = voice.current.read().clone();
    let call = voice.call.read().clone();
    let here = current.as_ref().filter(|conn| conn.channel_id == channel.id);
    let elsewhere = current.as_ref().filter(|conn| conn.channel_id != channel.id);
    let (mut people, other_device) = {
        let nav = ctx.nav.read();
        let people = present(&nav.voice, channel.id, me.as_ref(), here.map(|conn| conn.muted));
        (people, on_other_device(voice, &nav.voice, me.as_ref().map(|me| me.id)))
    };
    if here.is_some() {
        in_call(&mut people, &call);
    } else if let Some(device) = other_device.as_ref().filter(|member| member.channel_id == channel.id)
        && let Some(you) = people.iter_mut().find(|person| person.you)
    {
        you.device = Some(device_name(device).to_owned());
    }
    let screens = if here.is_some() { screens(&people, &call) } else { Vec::new() };
    let status = here.and(match call.status {
        CallStatus::Live => None,
        CallStatus::Connecting => Some("Connecting to the call…"),
        CallStatus::Reconnecting => Some("Lost the call's connection. Reconnecting…"),
        CallStatus::Lost => Some("Couldn't reconnect to the call. Leave and join again to try once more."),
    });
    let notice = if here.is_none() { voice.notice.read().clone() } else { None };
    let can_share = shareable.read().unwrap_or(false);
    let board_name = ctx.board.read().name.clone();

    // Full screen goes when there's nothing left to show in it.
    let nothing_shared = screens.is_empty();
    use_effect(use_reactive!(|nothing_shared| {
        if nothing_shared && *full.peek() {
            full.set(false);
            leave_fullscreen();
        }
    }));
    // The browser's own way out (Esc) ends it here too.
    use_future(move || async move {
        let mut changes = document::eval(
            "document.addEventListener('fullscreenchange', () => dioxus.send(!!document.fullscreenElement));\
             document.addEventListener('webkitfullscreenchange', () => dioxus.send(!!document.webkitFullscreenElement));\
             await new Promise(() => {});",
        );
        while let Ok(on) = changes.recv::<bool>().await {
            if !on && *full.peek() {
                full.set(false);
            }
        }
    });
    // Leaving the page leaves full screen.
    use_drop(move || {
        if *full.peek() {
            leave_fullscreen();
        }
    });

    let controls = rsx! {
        Controls {
            channel: channel.clone(),
            here: here.is_some(),
            guest: me.is_none(),
            moving: elsewhere.is_some(),
            other_device: other_device.as_ref().map(|member| member.channel_id == channel.id).unwrap_or(false),
            can_share,
        }
    };
    let hints = rsx! {
        if let Some(status) = status {
            p { class: "vc-status", role: "status", "{status}" }
        }
        if here.is_some() && call.audio_blocked {
            button { class: "button button-primary vc-audio", r#type: "button", onclick: move |_| voice.start_audio(),
                Icon { paths: icon::SPEAKER, size: 18 }
                "Click to hear the call"
            }
        }
        if let Some(conn) = elsewhere {
            p { class: "vc-hint",
                "You're in {conn.channel_name} on {conn.board_name}. Joining this one takes you out of it."
            }
        } else if let Some(member) = other_device.as_ref() {
            p { class: "vc-hint",
                if member.channel_id == channel.id {
                    "You're in this call on {device_name(member)}."
                } else {
                    "You're in another voice channel on {device_name(member)}."
                }
            }
        }
        if let Some(notice) = notice {
            p { class: "vc-hint", role: "status", "{notice}" }
        }
    };

    if !screens.is_empty() {
        let shown = focus().filter(|id| screens.iter().any(|screen| screen.id == *id)).unwrap_or_else(|| {
            // Someone else's before yours: you know what's on your screen.
            screens.iter().find(|screen| !screen.yours).unwrap_or(&screens[0]).id
        });
        let big = screens.iter().find(|screen| screen.id == shown).cloned().expect("shown is one of them");
        let others: Vec<SharedScreen> = screens.into_iter().filter(|screen| screen.id != shown).collect();
        let mut toggle_full = move || {
            let on = !full();
            full.set(on);
            if on { enter_fullscreen() } else { leave_fullscreen() }
        };
        return rsx! {
            document::Title { "{channel.name} · {board_name} · SandHouse" }
            ChannelHead { channel: channel.clone() }
            div { class: "bw-scroll vc vc-spotlit",
                Spotlight {
                    screen: big,
                    others,
                    people,
                    full: full(),
                    on_full: move |_| toggle_full(),
                    on_focus: move |id| focus.set(Some(id)),
                    controls,
                }
                div { class: "vc-below", {hints} }
            }
        };
    }

    rsx! {
        document::Title { "{channel.name} · {board_name} · SandHouse" }
        ChannelHead { channel: channel.clone() }
        div { class: "bw-scroll vc",
            div { class: "vc-stage",
                if people.is_empty() {
                    div { class: "vc-empty",
                        span { class: "vc-empty-icon", Icon { paths: icon::SPEAKER, size: 28 } }
                        h2 { "Nobody's here yet" }
                        p { "Join to talk, or share your screen, with whoever else joins." }
                    }
                } else {
                    ul { class: "vc-grid", "aria-label": "In {channel.name}",
                        for person in people {
                            VoiceTile { key: "{person.user.id}", person }
                        }
                    }
                }
                {hints}
                {controls}
            }
        }
    }
}

/// Join (or "Connect from this device"), or once you're in, Mute, Deafen,
/// Share screen and Leave; with what went wrong underneath.
#[component]
fn Controls(channel: Channel, here: bool, guest: bool, moving: bool, other_device: bool, can_share: bool) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut sharing_busy = use_signal(|| false);
    let current = voice.current.read().clone();
    let call = voice.call.read().clone();

    let join_label = match (busy(), moving, other_device) {
        (true, _, _) => "Joining…",
        (false, _, true) => "Connect from this device",
        (false, true, false) => "Move here",
        (false, false, false) => "Join voice",
    };
    let (channel_id, channel_name) = (channel.id, channel.name.clone());
    let join = move |_| {
        let conn = VoiceConnection {
            board_id: ctx.id(),
            board_name: ctx.board.peek().name.clone(),
            channel_id,
            channel_name: channel_name.clone(),
            muted: false,
        };
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = voice.join(conn).await {
                error.set(Some(err));
            }
            busy.set(false);
        });
    };
    let share = move |_| {
        sharing_busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = voice.toggle_share().await {
                error.set(Some(err));
            }
            sharing_busy.set(false);
        });
    };

    rsx! {
        div { class: "vc-controls",
            if let Some(conn) = current.filter(|_| here) {
                button {
                    class: if conn.muted { "button button-ghost vc-mute vc-mute-on" } else { "button button-ghost vc-mute" },
                    r#type: "button",
                    "aria-pressed": conn.muted,
                    onclick: move |_| voice.toggle_mute(),
                    Icon { paths: if conn.muted { icon::MIC_OFF } else { icon::MIC }, size: 18 }
                    if conn.muted { "Unmute" } else { "Mute" }
                }
                button {
                    class: if call.deafened { "button button-ghost vc-mute vc-mute-on" } else { "button button-ghost vc-mute" },
                    r#type: "button",
                    "aria-pressed": call.deafened,
                    title: if call.deafened { "Hear the call again" } else { "Stop hearing the call, and mute" },
                    onclick: move |_| voice.toggle_deafen(),
                    Icon { paths: if call.deafened { icon::HEADPHONES_OFF } else { icon::HEADPHONES }, size: 18 }
                    if call.deafened { "Undeafen" } else { "Deafen" }
                }
                if can_share || call.sharing {
                    button {
                        class: if call.sharing { "button button-ghost vc-share vc-share-on" } else { "button button-ghost vc-share" },
                        r#type: "button",
                        "aria-pressed": call.sharing,
                        disabled: sharing_busy() || call.status != CallStatus::Live,
                        onclick: share,
                        Icon { paths: icon::SCREEN, size: 18 }
                        if call.sharing { "Stop sharing" } else { "Share screen" }
                    }
                }
                button { class: "button button-danger", r#type: "button", onclick: move |_| voice.leave(),
                    Icon { paths: icon::HANG_UP, size: 18 }
                    "Leave"
                }
            } else if guest {
                // A guest: voice is for boards with other people on them,
                // which takes an account.
                Link { class: "button button-primary", to: Route::sign_in(), "Sign in to use voice" }
            } else {
                button { class: "button button-primary", r#type: "button", disabled: busy(), onclick: join,
                    Icon { paths: icon::SPEAKER, size: 18 }
                    "{join_label}"
                }
            }
        }
        ErrorLine { error: error(), class: "form-error vc-error" }
    }
}

/// The screen being shown big, with the strip of everyone (and any other
/// screens) under it, and the call's buttons. Over the whole display when
/// `full`.
#[component]
fn Spotlight(
    screen: SharedScreen,
    others: Vec<SharedScreen>,
    people: Vec<Person>,
    full: bool,
    on_full: EventHandler<()>,
    on_focus: EventHandler<Uuid>,
    controls: Element,
) -> Element {
    let voice = use_voice();
    // Whether the mouse moved lately, for the full screen's buttons; a
    // count, so only the latest move's timer puts them away.
    let mut awake = use_signal(|| 0u64);
    let mut asleep = use_signal(|| false);
    let wake = move |_| {
        awake += 1;
        let at = *awake.peek();
        asleep.set(false);
        spawn(async move {
            sleep(AWAKE_MS).await;
            if *awake.peek() == at {
                asleep.set(true);
            }
        });
    };
    let mut class = String::from("vc-call");
    if full {
        class.push_str(" vc-call-full");
        if asleep() {
            class.push_str(" vc-call-asleep");
        }
    }
    let full_label = if full { "Exit full screen" } else { "Full screen" };
    let id = screen.id;

    rsx! {
        div {
            class,
            onmousemove: wake,
            onkeydown: move |event| {
                if full && event.key() == Key::Named(NamedKey::Escape) {
                    on_full.call(());
                }
            },
            figure { class: "vc-spot",
                ScreenVideo { key: "{id}", id, label: screen.label.clone(), ondoubleclick: move |_| on_full.call(()) }
                figcaption { class: "vc-spot-bar",
                    span { class: "vc-spot-label", "{screen.label}" }
                    if screen.yours {
                        button { class: "vc-spot-button vc-spot-stop", r#type: "button",
                            onclick: move |_| { spawn(async move { let _ = voice.toggle_share().await; }); },
                            "Stop sharing"
                        }
                    }
                    button { class: "vc-spot-button", r#type: "button", title: full_label, "aria-label": full_label,
                        onclick: move |_| on_full.call(()),
                        Icon { paths: if full { icon::SHRINK } else { icon::EXPAND }, size: 18 }
                    }
                }
            }
            ul { class: "vc-strip", "aria-label": "In the call",
                for other in others {
                    li { key: "screen-{other.id}", class: "vc-strip-item",
                        button {
                            class: "vc-strip-screen",
                            r#type: "button",
                            title: "Show {other.label}",
                            onclick: move |_| on_focus.call(other.id),
                            ScreenVideo { id: other.id, label: other.label.clone(), ondoubleclick: move |_| {} }
                            span { class: "vc-strip-label", "{other.label}" }
                        }
                    }
                }
                for person in people {
                    StripTile { key: "{person.user.id}", person }
                }
            }
            div { class: "vc-spot-controls", {controls} }
        }
    }
}

/// A shared screen's `<video>`, which the engine fills.
#[component]
fn ScreenVideo(id: Uuid, label: String, ondoubleclick: EventHandler<()>) -> Element {
    rsx! {
        video {
            id: "vc-screen-{id}",
            autoplay: true,
            muted: true,
            "playsinline": true,
            "aria-label": "{label}",
            onmounted: move |_| attach_screen(id),
            ondoubleclick: move |_| ondoubleclick.call(()),
        }
    }
}

/// Someone in the strip under a shared screen: smaller than a tile.
#[component]
fn StripTile(person: Person) -> Element {
    let name = person.user.display_name().to_owned();
    let class = if person.speaking {
        "vc-strip-item vc-strip-person vc-tile-speaking"
    } else {
        "vc-strip-item vc-strip-person"
    };
    rsx! {
        li { class, title: "{name}",
            span { class: "vc-avatar",
                Avatar { user_id: person.user.id, url: person.user.avatar_url.clone(), size: 40 }
                if person.deafened {
                    span { class: "vc-muted", title: "Deafened", "aria-label": "Deafened",
                        Icon { paths: icon::HEADPHONES_OFF, size: 12 }
                    }
                } else if person.muted {
                    span { class: "vc-muted", title: "Muted", "aria-label": "Muted",
                        Icon { paths: icon::MIC_OFF, size: 12 }
                    }
                }
            }
            span { class: "vc-strip-label",
                "{name}"
                if person.you {
                    span { class: "vc-you", " (you)" }
                }
            }
        }
    }
}

fn enter_fullscreen() {
    document::eval(
        "const el = document.documentElement;\
         (el.requestFullscreen ? el.requestFullscreen() : el.webkitRequestFullscreen?.())?.catch?.(() => {});",
    );
}

fn leave_fullscreen() {
    document::eval(
        "if (document.fullscreenElement) document.exitFullscreen().catch(() => {});\
         else if (document.webkitFullscreenElement) document.webkitExitFullscreen?.();",
    );
}

/// Someone on the stage.
#[derive(Clone, Debug, PartialEq)]
struct Person {
    user: PublicUser,
    muted: bool,
    you: bool,
    speaking: bool,
    deafened: bool,
    /// How their audio is reaching the call, once you're in it.
    link: Option<PeerLink>,
    /// Your other device, when you're in from there and not here.
    device: Option<String>,
}

#[component]
fn VoiceTile(person: Person) -> Element {
    let name = person.user.display_name().to_owned();
    let class = if person.speaking { "vc-tile vc-tile-speaking" } else { "vc-tile" };
    let link = match person.link {
        Some(PeerLink::Connecting) => Some("Connecting…"),
        Some(PeerLink::Weak) => Some("Weak connection"),
        Some(PeerLink::Connected) | None => None,
    };
    rsx! {
        li { class,
            Link { class: "vc-who", to: Route::Profile { handle: person.user.handle() },
                span { class: "vc-avatar",
                    Avatar { user_id: person.user.id, url: person.user.avatar_url.clone(), size: 64 }
                    if person.deafened {
                        span { class: "vc-muted", title: "Deafened", "aria-label": "Deafened",
                            Icon { paths: icon::HEADPHONES_OFF, size: 14 }
                        }
                    } else if person.muted {
                        span { class: "vc-muted", title: "Muted", "aria-label": "Muted",
                            Icon { paths: icon::MIC_OFF, size: 14 }
                        }
                    }
                }
                span { class: "vc-name",
                    "{name}"
                    if person.you {
                        span { class: "vc-you", " (you)" }
                    }
                }
                if let Some(link) = link {
                    span { class: if person.link == Some(PeerLink::Weak) { "vc-link vc-link-failed" } else { "vc-link" }, "{link}" }
                }
                if let Some(device) = person.device.as_ref() {
                    span { class: "vc-link", "On {device}" }
                }
            }
        }
    }
}

/// A screen someone's sharing.
#[derive(Clone, Debug, PartialEq)]
struct SharedScreen {
    id: Uuid,
    label: String,
    yours: bool,
}

/// Who's in `channel`, by when they joined. `mine` is whether you're muted,
/// if you're in it as far as this browser knows: your tile shows that
/// rather than what the server last said, and is there even before the
/// server's list has you.
fn present(voice: &[VoiceMember], channel: Uuid, me: Option<&PublicUser>, mine: Option<bool>) -> Vec<Person> {
    let me_id = me.map(|me| me.id);
    let person = |user: PublicUser, muted, you| Person {
        user,
        muted,
        you,
        speaking: false,
        deafened: false,
        link: None,
        device: None,
    };
    let mut people: Vec<Person> = voice
        .iter()
        .filter(|member| member.channel_id == channel)
        .map(|member| {
            let you = Some(member.user.id) == me_id;
            let muted = match (you, mine) {
                (true, Some(muted)) => muted,
                _ => member.muted,
            };
            person(member.user.clone(), muted, you)
        })
        .collect();
    if let (Some(me), Some(muted)) = (me, mine)
        && !people.iter().any(|person| person.you)
    {
        people.push(person(me.clone(), muted, true));
    }
    people
}

/// What the call knows that the board's list doesn't yet: who's speaking,
/// muted (as it happens) and connected. Someone in the channel but not yet
/// in the call is still connecting.
fn in_call(people: &mut [Person], call: &Call) {
    for person in people {
        if person.you {
            person.speaking = call.speaking && !person.muted;
            person.deafened = call.deafened;
        } else if let Some(peer) = call.peers.get(&person.user.id) {
            person.muted = peer.muted;
            person.speaking = peer.speaking && !peer.muted;
            person.link = Some(peer.link);
        } else if call.status == CallStatus::Live {
            person.link = Some(PeerLink::Connecting);
        }
    }
}

/// The screens being shared in the call, yours first.
fn screens(people: &[Person], call: &Call) -> Vec<SharedScreen> {
    let mut screens = Vec::new();
    if call.sharing
        && let Some(you) = call.you
    {
        screens.push(SharedScreen { id: you, label: "Your screen".into(), yours: true });
    }
    for person in people.iter().filter(|person| !person.you) {
        if call.peers.get(&person.user.id).is_some_and(|peer| peer.sharing) {
            screens.push(SharedScreen {
                id: person.user.id,
                label: format!("{}'s screen", person.user.display_name()),
                yours: false,
            });
        }
    }
    screens
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::voice::PeerState;

    fn user(id: u128) -> PublicUser {
        PublicUser { id: Uuid::from_u128(id), username: None, avatar_url: None }
    }

    fn member(channel: u128, id: u128, muted: bool) -> VoiceMember {
        VoiceMember {
            channel_id: Uuid::from_u128(channel),
            user: user(id),
            muted,
            joined_at: Utc::now(),
            device: String::new(),
            session: None,
        }
    }

    #[test]
    fn your_tile_follows_this_browser() {
        let voice = [member(1, 7, false), member(2, 8, false), member(1, 9, true)];
        let channel = Uuid::from_u128(1);
        let me = user(7);

        let people = present(&voice, channel, Some(&me), None);
        assert_eq!(people.iter().map(|p| (p.user.id.as_u128(), p.muted)).collect::<Vec<_>>(), [(7, false), (9, true)]);
        assert!(people[0].you);

        // Just muted, before the server's list says so.
        assert!(present(&voice, channel, Some(&me), Some(true))[0].muted);

        // Just joined, before the server's list has you.
        let people = present(&voice, Uuid::from_u128(2), Some(&me), Some(false));
        assert_eq!(people.iter().map(|p| p.user.id.as_u128()).collect::<Vec<_>>(), [8, 7]);
    }

    fn peer(speaking: bool, muted: bool, sharing: bool) -> PeerState {
        PeerState { muted, sharing, speaking, link: PeerLink::Connected }
    }

    #[test]
    fn the_call_says_who_is_speaking_and_sharing() {
        let voice = [member(1, 7, false), member(1, 8, false), member(1, 9, false)];
        let channel = Uuid::from_u128(1);
        let me = user(7);
        let mut call =
            Call { status: CallStatus::Live, you: Some(me.id), speaking: true, sharing: true, ..Call::default() };
        // 8 has muted since the board's list was fetched; 9 isn't in the
        // call yet.
        call.peers.insert(Uuid::from_u128(8), peer(true, true, true));

        let mut people = present(&voice, channel, Some(&me), Some(false));
        in_call(&mut people, &call);
        let seen: Vec<_> = people.iter().map(|p| (p.user.id.as_u128(), p.speaking, p.muted, p.link)).collect();
        assert_eq!(
            seen,
            [
                (7, true, false, None),
                // Muted, so not speaking, whatever the meter says.
                (8, false, true, Some(PeerLink::Connected)),
                (9, false, false, Some(PeerLink::Connecting)),
            ]
        );

        let shown: Vec<_> = screens(&people, &call).into_iter().map(|s| (s.id.as_u128(), s.label, s.yours)).collect();
        assert_eq!(
            shown,
            [(7, "Your screen".to_owned(), true), (8, format!("{}'s screen", user(8).display_name()), false)]
        );
    }
}
