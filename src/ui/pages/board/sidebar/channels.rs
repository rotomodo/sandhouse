use dioxus::prelude::*;

use super::super::ctx::use_board;
use crate::{
    api,
    models::{
        board::Permission,
        channel::{Channel, ChannelKind},
    },
    ui::{
        Route,
        components::{
            Avatar, ErrorLine,
            icon::{self, Icon},
            use_mutation,
        },
        voice::use_voice,
    },
};

/// Text or voice channels, with a + for the owner to add one. Voice
/// channels list who's in them underneath, Discord style.
#[component]
pub(super) fn ChannelSection(kind: ChannelKind) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let route = use_route::<Route>();
    let mut adding = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let create = use_mutation();

    let id = ctx.id();
    let owner = ctx.can(Permission::Channels);
    let (title, placeholder, add_label) = match kind {
        ChannelKind::Text => ("Text channels", "new-channel", "Add a text channel"),
        ChannelKind::Voice => ("Voice channels", "Channel name", "Add a voice channel"),
    };
    let (channels, in_voice) = {
        let nav = ctx.nav.read();
        let channels: Vec<Channel> = nav.channels.iter().filter(|channel| channel.kind == kind).cloned().collect();
        (channels, nav.voice.clone())
    };
    let open = match route {
        Route::TextChannel { channel, .. } | Route::VoiceChannel { channel, .. } => Some(channel),
        _ => None,
    };

    let add = move |event: FormEvent| {
        event.prevent_default();
        let name = Channel::normalize_name(kind, &draft.read());
        if let Err(err) = Channel::validate_name(&name) {
            create.fail(err);
            return;
        }
        create.run(api::channels::create_channel(id, kind, name), move |channel| {
            let mut nav = ctx.nav;
            nav.write().channels.push(channel.clone());
            draft.set(String::new());
            adding.set(false);
            navigator().push(channel_route(&channel));
        });
    };

    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "{title}" }
                if owner {
                    button {
                        class: "bw-section-add",
                        r#type: "button",
                        title: add_label,
                        "aria-label": add_label,
                        "aria-expanded": adding(),
                        onclick: move |_| {
                            adding.toggle();
                            create.clear();
                        },
                        Icon { paths: icon::PLUS, size: 14 }
                    }
                }
            }
            if adding() {
                form { class: "bw-add", onsubmit: add,
                    input {
                        r#type: "text",
                        value: "{draft}",
                        placeholder,
                        maxlength: Channel::MAX_NAME as i64,
                        // Shown after the page loaded, so `autofocus`
                        // wouldn't fire.
                        onmounted: move |event| async move {
                            let _ = event.set_focus(true).await;
                        },
                        disabled: create.busy(),
                        "aria-label": add_label,
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Escape {
                                adding.set(false);
                            }
                        },
                    }
                    ErrorLine { error: create.error(), class: "bw-add-error" }
                }
            }
            ul { class: "bw-list",
                for channel in channels {
                    li { key: "{channel.id}",
                        Link {
                            class: if open == Some(channel.id) { "bw-link bw-link-on" } else { "bw-link" },
                            to: channel_route(&channel),
                            "aria-current": if open == Some(channel.id) { "page" },
                            Icon { paths: if kind == ChannelKind::Text { icon::HASH } else { icon::SPEAKER }, size: 16 }
                            span { class: "bw-link-label", "{channel.name}" }
                            if kind == ChannelKind::Voice && voice.is_in(channel.id) {
                                span { class: "bw-live", title: "You're in this channel", "aria-label": "You're in this channel" }
                            }
                        }
                        if kind == ChannelKind::Voice {
                            ul { class: "bw-voice-people",
                                for member in in_voice.iter().filter(|member| member.channel_id == channel.id) {
                                    li {
                                        key: "{member.user.id}",
                                        class: if voice.is_in(channel.id) && voice.is_speaking(member.user.id) { "bw-voice-person bw-voice-speaking" } else { "bw-voice-person" },
                                        Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 20 }
                                        span { class: "bw-voice-name", "{member.user.display_name()}" }
                                        if member.muted {
                                            span { class: "bw-voice-muted", title: "Muted", "aria-label": "Muted",
                                                Icon { paths: icon::MIC_OFF, size: 14 }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn channel_route(channel: &Channel) -> Route {
    match channel.kind {
        ChannelKind::Text => Route::TextChannel { id: channel.board_id, channel: channel.id },
        ChannelKind::Voice => Route::VoiceChannel { id: channel.board_id, channel: channel.id },
    }
}
