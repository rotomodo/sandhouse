//! `/boards/<id>/v/<channel>`: a voice channel. Presence only for now: a
//! stage with a tile for everyone who's in, and whether they're muted, with
//! Join, or Mute and Leave once you're in. No audio is sent, and the page
//! says so.
//!
//! Being in is the shell's (`ui::voice`), not this page's, so you stay in
//! as you move around; who's in comes from the board's side panel contents
//! (`BoardNav::voice`), which the layout refetches as you join, leave or
//! mute and every so often for everyone else. Your own tile follows what
//! you just did straight away, without waiting on that.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    channel::{ChannelHead, MissingChannel},
    use_board,
};
use crate::{
    api,
    models::{
        channel::{Channel, ChannelKind, VoiceMember},
        user::PublicUser,
    },
    ui::{
        Route,
        components::{
            Avatar,
            icon::{self, Icon},
        },
        voice::{VoiceConnection, use_voice},
    },
};

#[component]
pub fn VoiceChannel(id: Uuid, channel: Uuid) -> Element {
    let ctx = use_board();
    // Which tile is yours.
    let me = use_server_future(api::current_user)?;
    let me = me.read().as_ref().and_then(|me| me.as_ref().ok().cloned().flatten()).map(PublicUser::from);

    let Some(found) = ctx.channel(channel).filter(|found| found.kind == ChannelKind::Voice && found.board_id == id) else {
        return rsx! { MissingChannel {} };
    };

    // Keyed, so moving to another channel starts fresh.
    rsx! { VoiceView { key: "{channel}", channel: found, me } }
}

#[component]
fn VoiceView(channel: Channel, me: Option<PublicUser>) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let current = voice.current.read().clone();
    let here = current.as_ref().filter(|conn| conn.channel_id == channel.id);
    let elsewhere = current.as_ref().filter(|conn| conn.channel_id != channel.id);
    let people = present(&ctx.nav.read().voice, channel.id, me.as_ref(), here.map(|conn| conn.muted));
    let (channel_id, channel_name) = (channel.id, channel.name.clone());
    let join_label = match (busy(), elsewhere.is_some()) {
        (true, _) => "Joining…",
        (false, true) => "Move here",
        (false, false) => "Join voice",
    };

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

    rsx! {
        ChannelHead { channel: channel.clone() }
        div { class: "bw-scroll vc",
            div { class: "vc-stage",
                if people.is_empty() {
                    div { class: "vc-empty",
                        span { class: "vc-empty-icon", Icon { paths: icon::SPEAKER, size: 28 } }
                        h2 { "Nobody's here yet" }
                        p { "Join to let the rest of the board know you're around." }
                    }
                } else {
                    ul { class: "vc-grid", "aria-label": "In {channel.name}",
                        for person in people {
                            VoiceTile { key: "{person.user.id}", person }
                        }
                    }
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
                        button { class: "button button-danger", r#type: "button", onclick: move |_| voice.leave(),
                            Icon { paths: icon::HANG_UP, size: 18 }
                            "Leave"
                        }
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
                if let Some(err) = error() {
                    p { class: "form-error vc-error", role: "alert", "{err}" }
                }
                p { class: "vc-note",
                    "Voice is presence only for now: the board sees who's here and who's muted, but no audio is sent."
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
}

#[component]
fn VoiceTile(person: Person) -> Element {
    let name = person.user.display_name().to_owned();
    rsx! {
        li { class: "vc-tile",
            Link { class: "vc-who", to: Route::Profile { handle: person.user.handle() },
                span { class: "vc-avatar",
                    Avatar { user_id: person.user.id, url: person.user.avatar_url.clone(), size: 64 }
                    if person.muted {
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
    let mut people: Vec<Person> = voice
        .iter()
        .filter(|member| member.channel_id == channel)
        .map(|member| {
            let you = Some(member.user.id) == me_id;
            let muted = match (you, mine) {
                (true, Some(muted)) => muted,
                _ => member.muted,
            };
            Person { user: member.user.clone(), muted, you }
        })
        .collect();
    if let (Some(me), Some(muted)) = (me, mine)
        && !people.iter().any(|person| person.you)
    {
        people.push(Person { user: me.clone(), muted, you: true });
    }
    people
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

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
}
