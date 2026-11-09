//! `/boards/<id>/v/<channel>`: a voice channel. A stage with a tile for
//! everyone who's in (speaking, muted, still connecting), the screens being
//! shared above it, and Join, or Mute, Deafen, Share screen and Leave once
//! you're in.
//!
//! Being in is the shell's (`ui::voice`), not this page's, so you stay in
//! as you move around; who's in comes from the board's side panel contents
//! (`BoardNav::voice`), which the layout refetches as you join, leave or
//! mute and every so often for everyone else. Once you're in, the call
//! itself (`VoiceState::call`) says who's speaking, muted and sharing as it
//! happens, and your own tile follows what you just did straight away.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    channel::{ChannelHead, MissingChannel},
    use_board,
};
use models::{
    channel::{Channel, ChannelKind, VoiceMember},
    user::PublicUser,
};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine,
        icon::{self, Icon},
    },
    keyed,
    shell::use_me,
    voice::{Call, CallStatus, Link as PeerLink, VoiceConnection, attach_screen, can_share, use_voice},
};

#[component]
pub fn VoiceChannel(id: Uuid, channel: Uuid) -> Element {
    let ctx = use_board();
    // Which tile is yours.
    let me = use_me().map(PublicUser::from);

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Voice && found.board_id == Some(id)) else {
        return rsx! { MissingChannel {} };
    };

    // Keyed, so moving to another channel starts fresh.
    keyed(rsx! { VoiceView { key: "{channel}", channel: found, me } })
}

#[component]
fn VoiceView(channel: Channel, me: Option<PublicUser>) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut sharing_busy = use_signal(|| false);
    let shareable = use_resource(can_share);

    let current = voice.current.read().clone();
    let call = voice.call.read().clone();
    let here = current.as_ref().filter(|conn| conn.channel_id == channel.id);
    let elsewhere = current.as_ref().filter(|conn| conn.channel_id != channel.id);
    let mut people = present(&ctx.nav.read().voice, channel.id, me.as_ref(), here.map(|conn| conn.muted));
    if here.is_some() {
        in_call(&mut people, &call);
    }
    let screens = if here.is_some() { screens(&people, &call) } else { Vec::new() };
    let (channel_id, channel_name) = (channel.id, channel.name.clone());
    let join_label = match (busy(), elsewhere.is_some()) {
        (true, _) => "Joining…",
        (false, true) => "Move here",
        (false, false) => "Join voice",
    };
    let status = here.and(match call.status {
        CallStatus::Live => None,
        CallStatus::Connecting => Some("Connecting to the call…"),
        CallStatus::Reconnecting => Some("Lost the call's connection. Reconnecting…"),
        CallStatus::Lost => Some("Couldn't reconnect to the call. Leave and join again to try once more."),
    });
    let notice = if here.is_none() { voice.notice.read().clone() } else { None };
    let can_share = shareable.read().unwrap_or(false);
    let stage = if screens.is_empty() { "vc-stage" } else { "vc-stage vc-stage-wide" };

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

    let board_name = ctx.board.read().name.clone();

    rsx! {
        document::Title { "{channel.name} · {board_name} · SandHouse" }
        ChannelHead { channel: channel.clone() }
        div { class: "bw-scroll vc",
            div { class: stage,
                if !screens.is_empty() {
                    div { class: "vc-screens",
                        for screen in screens {
                            Screen { key: "{screen.id}", screen }
                        }
                    }
                }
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

                if let Some(status) = status {
                    p { class: "vc-status", role: "status", "{status}" }
                }
                div { class: "vc-controls",
                    if let Some(conn) = here {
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
                    } else if me.is_none() {
                        // A guest: voice is for boards with other people
                        // on them, which takes an account.
                        Link { class: "button button-primary", to: Route::sign_in(), "Sign in to use voice" }
                    } else {
                        button { class: "button button-primary", r#type: "button", disabled: busy(), onclick: join,
                            Icon { paths: icon::SPEAKER, size: 18 }
                            "{join_label}"
                        }
                    }
                }
                if let Some(conn) = elsewhere {
                    p { class: "vc-hint",
                        "You're in {conn.channel_name} on {conn.board_name}. Joining this one takes you out of it."
                    }
                }
                if let Some(notice) = notice {
                    p { class: "vc-hint", role: "status", "{notice}" }
                }
                ErrorLine { error: error(), class: "form-error vc-error" }
                p { class: "vc-note",
                    "Calls go straight between the browsers in them, so the people in a call can see your IP address. Nothing is recorded."
                }
            }
        }
    }
}

/// Someone on the stage.
#[derive(Clone, Debug, PartialEq)]
struct Person {
    user: PublicUser,
    muted: bool,
    you: bool,
    speaking: bool,
    deafened: bool,
    /// Whether your browser has reached theirs, once you're in the call.
    link: Option<PeerLink>,
}

#[component]
fn VoiceTile(person: Person) -> Element {
    let name = person.user.display_name().to_owned();
    let class = if person.speaking { "vc-tile vc-tile-speaking" } else { "vc-tile" };
    let link = match person.link {
        Some(PeerLink::Connecting) => Some("Connecting…"),
        Some(PeerLink::Failed) => Some("Can't connect"),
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
                    span { class: if person.link == Some(PeerLink::Failed) { "vc-link vc-link-failed" } else { "vc-link" }, "{link}" }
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
}

#[component]
fn Screen(screen: SharedScreen) -> Element {
    let id = screen.id;
    let element_id = format!("vc-screen-{id}");
    let full = {
        let element_id = element_id.clone();
        move |_| {
            document::eval(&format!("document.getElementById({element_id:?})?.requestFullscreen?.();"));
        }
    };
    rsx! {
        figure { class: "vc-screen",
            video {
                id: "{element_id}",
                autoplay: true,
                muted: true,
                "playsinline": true,
                "aria-label": "{screen.label}",
                onmounted: move |_| attach_screen(id),
            }
            figcaption { class: "vc-screen-caption",
                span { "{screen.label}" }
                button { class: "vc-screen-full", r#type: "button", title: "Full screen", "aria-label": "Full screen", onclick: full,
                    Icon { paths: icon::EXPAND, size: 16 }
                }
            }
        }
    }
}

/// Who's in `channel`, by when they joined. `mine` is whether you're muted,
/// if you're in it as far as this browser knows: your tile shows that
/// rather than what the server last said, and is there even before the
/// server's list has you.
fn present(voice: &[VoiceMember], channel: Uuid, me: Option<&PublicUser>, mine: Option<bool>) -> Vec<Person> {
    let me_id = me.map(|me| me.id);
    let person = |user: PublicUser, muted, you| Person { user, muted, you, speaking: false, deafened: false, link: None };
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
        screens.push(SharedScreen { id: you, label: "Your screen".into() });
    }
    for person in people.iter().filter(|person| !person.you) {
        if call.peers.get(&person.user.id).is_some_and(|peer| peer.sharing) {
            screens.push(SharedScreen { id: person.user.id, label: format!("{}'s screen", person.user.display_name()) });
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
        VoiceMember { channel_id: Uuid::from_u128(channel), user: user(id), muted, joined_at: Utc::now() }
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
        let mut call = Call {
            status: CallStatus::Live,
            you: Some(me.id),
            speaking: true,
            sharing: true,
            ..Call::default()
        };
        // 8 has muted since the board's list was fetched; 9 isn't in the
        // call yet.
        call.peers.insert(Uuid::from_u128(8), peer(true, true, true));

        let mut people = present(&voice, channel, Some(&me), Some(false));
        in_call(&mut people, &call);
        let seen: Vec<_> = people.iter().map(|p| (p.user.id.as_u128(), p.speaking, p.muted, p.link)).collect();
        assert_eq!(seen, [
            (7, true, false, None),
            // Muted, so not speaking, whatever the meter says.
            (8, false, true, Some(PeerLink::Connected)),
            (9, false, false, Some(PeerLink::Connecting)),
        ]);

        let shown: Vec<_> = screens(&people, &call).into_iter().map(|s| (s.id.as_u128(), s.label)).collect();
        assert_eq!(shown, [(7, "Your screen".to_owned()), (8, format!("{}'s screen", user(8).display_name()))]);
    }
}
