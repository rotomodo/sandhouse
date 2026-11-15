use dioxus::prelude::*;

use super::super::{
    channel_dialog::{self, PeopleFor, channel_route, channel_title},
    channel_menu::{ChannelMenu, has_menu, menu_id},
    ctx::use_board,
    voice::{device_name, on_other_device},
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache},
    components::{
        Avatar, ErrorLine,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
    shell::use_me,
    voice::{VoiceConnection, use_voice},
};
use models::{
    board::Permission,
    channel::{Channel, ChannelKind},
    notify::NotifyLevel,
};
use uuid::Uuid;

/// Text or voice channels (not chats: `ChatSection`), with a + for the
/// owner to add one: a voice channel by name, right here; a text channel
/// in the channel dialog, which can make it chosen members' only. Voice
/// channels list who's in them underneath, Discord style. Each has its ⋯
/// menu (`channel_menu`) on hover, and on right-click.
#[component]
pub(super) fn ChannelSection(kind: ChannelKind) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let route = use_route::<Route>();
    let mut adding = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let create = use_mutation();
    let mut error = use_signal(|| None::<String>);

    let id = ctx.id();
    let owner = ctx.can(Permission::Channels);
    let (title, placeholder, add_label) = match kind {
        ChannelKind::Text => ("Text channels", "new-channel", "Add a text channel"),
        ChannelKind::Voice => ("Voice channels", "Channel name", "Add a voice channel"),
    };
    let me = use_me().map(|me| me.id);
    let mut connecting = use_signal(|| false);
    let (channels, in_voice) = {
        let nav = ctx.nav.read();
        let channels: Vec<Channel> =
            nav.channels.iter().filter(|channel| channel.kind == kind && !channel.is_chat).cloned().collect();
        (channels, nav.voice.clone())
    };
    // You, in one of these from another device: offered here instead.
    let other_device = on_other_device(voice, &in_voice, me);
    let open = match route {
        Route::TextChannel { channel, .. }
        | Route::ChannelThread { channel, .. }
        | Route::VoiceChannel { channel, .. } => Some(channel),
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
            navigator().push(channel_route(ctx, &channel));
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
                            if kind == ChannelKind::Text {
                                channel_dialog::open(ctx, PeopleFor::NewChannel);
                                return;
                            }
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
                            if event.key() == Key::Named(NamedKey::Escape) {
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
                        ChannelRow { channel: channel.clone(), on: open == Some(channel.id), onerror: move |err| error.set(Some(err)),
                            Icon { paths: if kind == ChannelKind::Text { icon::HASH } else { icon::SPEAKER }, size: 16 }
                            span { class: "bw-link-label", "{channel.name}" }
                            if channel.members.is_some() {
                                span { class: "bw-public bw-private", title: "Only its members see it",
                                    Icon { paths: icon::LOCK, size: 12 }
                                }
                            }
                            if kind == ChannelKind::Text {
                                Quiet { channel: channel.id }
                            }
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
                                        if other_device.as_ref().is_some_and(|mine| mine.channel_id == channel.id && mine.user.id == member.user.id) {
                                        div { class: "bw-voice-elsewhere",
                                            span { class: "bw-voice-device", "On {device_name(member)}" }
                                            button {
                                                class: "bw-voice-connect",
                                                r#type: "button",
                                                disabled: connecting(),
                                                onclick: {
                                                    let channel = channel.clone();
                                                    move |_| {
                                                        let conn = VoiceConnection {
                                                            board_id: id,
                                                            board_name: ctx.board.peek().name.clone(),
                                                            channel_id: channel.id,
                                                            channel_name: channel.name.clone(),
                                                            muted: false,
                                                        };
                                                        connecting.set(true);
                                                        spawn(async move {
                                                            if let Err(err) = voice.join(conn).await {
                                                                error.set(Some(err));
                                                            }
                                                            connecting.set(false);
                                                        });
                                                    }
                                                },
                                                if connecting() { "Connecting…" } else { "Connect from this device" }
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
            ErrorLine { error: error(), class: "bw-add-error" }
        }
    }
}

/// A bell struck through on a channel or chat you've set to tell you
/// nothing (`notify_menu`); "@" on one that only tells you of mentions.
#[component]
fn Quiet(channel: Uuid) -> Element {
    let ctx = use_board();
    let level = ctx.nav.read().notify.for_channel(channel);
    match level {
        NotifyLevel::All => rsx! {},
        NotifyLevel::Mentions => rsx! {
            span { class: "bw-public bw-quiet", title: "Only @mentions reach you", "aria-label": "Only @mentions reach you", "@" }
        },
        NotifyLevel::Nothing => rsx! {
            span { class: "bw-public bw-quiet", title: "Notifications off", "aria-label": "Notifications off",
                Icon { paths: icon::BELL_OFF, size: 12 }
            }
        },
    }
}

/// A channel's or chat's row: its link (`children` inside), and its ⋯
/// menu, which right-clicking the row opens too, if it has one for you.
/// Pointing at a text channel's link fetches its messages, if they aren't
/// kept, so it opens on them: without marking it read.
#[component]
fn ChannelRow(channel: Channel, on: bool, onerror: EventHandler<String>, children: Element) -> Element {
    let ctx = use_board();
    let id = channel.id;
    let menu = has_menu(ctx, &channel);
    let cache = use_cache();
    let mut asked = use_hook(|| CopyValue::new(false));
    let text = channel.kind == ChannelKind::Text;
    let mut prefetch = move || {
        let key = CacheKey::Channel(id);
        if !text || on || *asked.peek() || cache.has(&key) {
            return;
        }
        asked.set(true);
        spawn(async move {
            if let Ok(opened) = api::chats::peek_chat(id).await
                && !cache.has(&key)
            {
                cache.put(key, opened);
            }
            asked.set(false);
        });
    };
    rsx! {
        div {
            class: "bw-tree-row",
            onmouseenter: move |_| prefetch(),
            onpointerdown: move |_| prefetch(),
            oncontextmenu: move |event| {
                if menu {
                    event.prevent_default();
                    open_menu(&menu_id("side", id));
                }
            },
            Link {
                class: if on { "bw-link bw-link-on" } else { "bw-link" },
                to: channel_route(ctx, &channel),
                "aria-current": if on { "page" },
                {children}
            }
            if menu {
                span { class: "page-actions",
                    ChannelMenu { channel: channel.clone(), place: "side", onerror }
                }
            }
        }
    }
}

/// Chats with some of the board's members, with a + for anyone to start
/// one. Each goes by who else is in it, and has its ⋯ menu.
#[component]
pub(super) fn ChatSection() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let me = use_me().map(|me| me.id);
    let chats: Vec<Channel> = ctx.nav.read().channels.iter().filter(|channel| channel.is_chat).cloned().collect();
    let mut error = use_signal(|| None::<String>);
    let open = match route {
        Route::TextChannel { channel, .. } | Route::ChannelThread { channel, .. } => Some(channel),
        _ => None,
    };
    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "Chats" }
                button {
                    class: "bw-section-add",
                    r#type: "button",
                    title: "Start a chat",
                    "aria-label": "Start a chat",
                    onclick: move |_| channel_dialog::open(ctx, PeopleFor::NewChat),
                    Icon { paths: icon::PLUS, size: 14 }
                }
            }
            ul { class: "bw-list",
                for chat in chats {
                    li { key: "{chat.id}",
                        ChannelRow { channel: chat.clone(), on: open == Some(chat.id), onerror: move |err| error.set(Some(err)),
                            Icon { paths: icon::PEOPLE, size: 16 }
                            span { class: "bw-link-label", "{channel_title(ctx, me, &chat)}" }
                            Quiet { channel: chat.id }
                        }
                    }
                }
            }
            ErrorLine { error: error(), class: "bw-add-error" }
        }
    }
}
