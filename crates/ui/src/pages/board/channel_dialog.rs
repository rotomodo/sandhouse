//! A dialog for who's in a channel: adding a text channel (the whole
//! board's, or chosen members' only), starting a chat with some of the
//! board's members, choosing a private channel's members, and adding people
//! to a chat. One per board, like the space dialog, told what it's for by
//! `BoardCtx::people` (`open`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, use_board, visibility::MemberChecklist};
use crate::{
    Route,
    components::{ErrorLine, PopoverDialog, popover},
    error_text, keyed,
};
use models::channel::{Channel, ChannelKind};

const DIALOG: &str = "channel-dialog";

/// What the dialog is for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PeopleFor {
    /// A new text channel.
    NewChannel,
    /// A new chat.
    NewChat,
    /// A private channel's members.
    Members(Channel),
    /// More people for a chat.
    AddToChat(Channel),
}

/// Opens the dialog for `what`.
pub(super) fn open(ctx: BoardCtx, what: PeopleFor) {
    let mut people = ctx.people;
    let opened = people.peek().0 + 1;
    people.set((opened, Some(what)));
    popover::show(DIALOG);
}

/// Where a channel or chat opens.
pub(super) fn channel_route(channel: &Channel) -> Route {
    match channel.kind {
        ChannelKind::Text => Route::TextChannel { id: channel.board_id, channel: channel.id },
        ChannelKind::Voice => Route::VoiceChannel { id: channel.board_id, channel: channel.id },
    }
}

/// What to call a channel or chat here: a chat by who else is in it.
pub(super) fn channel_title(ctx: BoardCtx, me: Option<Uuid>, channel: &Channel) -> String {
    let board = ctx.board.read();
    channel.title(me, |id| {
        board.members.iter().find(|member| member.id == id).map(|member| member.display_name().to_owned())
    })
}

#[component]
pub(super) fn ChannelDialog() -> Element {
    let ctx = use_board();
    let (opened, what) = ctx.people.read().clone();
    let title = match &what {
        Some(PeopleFor::NewChannel) | None => "New text channel",
        Some(PeopleFor::NewChat) => "New chat",
        Some(PeopleFor::Members(_)) => "Who's in this channel",
        Some(PeopleFor::AddToChat(_)) => "Add people to this chat",
    };
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog", title,
            if let Some(what) = what {
                {keyed(rsx! { PeopleForm { key: "{opened}", what } })}
            }
        }
    }
}

#[component]
fn PeopleForm(what: PeopleFor) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut name = use_signal(String::new);
    let mut private = use_signal(|| false);
    let mut chosen = use_signal(|| match &what {
        PeopleFor::Members(channel) => channel.members.clone().unwrap_or_default(),
        _ => Vec::new(),
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    // A chat's people already in it aren't offered again.
    let leave_out = match &what {
        PeopleFor::AddToChat(channel) => channel.members.clone().unwrap_or_default(),
        _ => Vec::new(),
    };
    let picking = match &what {
        PeopleFor::NewChannel => private(),
        _ => true,
    };
    let button = match &what {
        PeopleFor::NewChannel => "Create",
        PeopleFor::NewChat => "Start chat",
        PeopleFor::Members(_) => "Save",
        PeopleFor::AddToChat(_) => "Add",
    };

    let submit = {
        let what = what.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let what = what.clone();
            let list = chosen();
            if matches!(what, PeopleFor::NewChat | PeopleFor::AddToChat(_)) && list.is_empty() {
                error.set(Some("Choose someone first.".to_owned()));
                return;
            }
            let typed = Channel::normalize_name(ChannelKind::Text, &name.peek());
            if what == PeopleFor::NewChannel
                && let Err(err) = Channel::validate_name(&typed)
            {
                error.set(Some(capitalized(&err)));
                return;
            }
            busy.set(true);
            error.set(None);
            spawn(async move {
                let result = match what {
                    PeopleFor::NewChannel if private() => {
                        api::channels::create_private_channel(board, typed, list).await
                    }
                    PeopleFor::NewChannel => api::channels::create_channel(board, ChannelKind::Text, typed).await,
                    PeopleFor::NewChat => api::channels::start_chat(board, list).await,
                    PeopleFor::Members(channel) => api::channels::set_channel_members(board, channel.id, list).await,
                    PeopleFor::AddToChat(channel) => api::channels::add_to_chat(board, channel.id, list).await,
                };
                match result {
                    Ok(channel) => {
                        ctx.fetch_nav().await;
                        popover::hide(DIALOG);
                        navigator().push(channel_route(&channel));
                    }
                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                }
                busy.set(false);
            });
        }
    };

    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            if what == PeopleFor::NewChannel {
                label { r#for: "channel-name", "Name" }
                input {
                    id: "channel-name",
                    r#type: "text",
                    autocomplete: "off",
                    maxlength: Channel::MAX_NAME as i64,
                    placeholder: "new-channel",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                fieldset { class: "space-who",
                    legend { class: "space-form-label", "Who can see it?" }
                    label { class: "space-public",
                        input { r#type: "radio", name: "channel-who", checked: !private(), onchange: move |_| private.set(false) }
                        span {
                            strong { "Whole board" }
                            " Every member can read it and write in it."
                        }
                    }
                    label { class: "space-public",
                        input { r#type: "radio", name: "channel-who", checked: private(), onchange: move |_| private.set(true) }
                        span {
                            strong { "Chosen members" }
                            " Only the members you choose, and you. Nobody else on the board sees it."
                        }
                    }
                }
            }
            if what == PeopleFor::NewChat {
                p { class: "form-hint", "A chat with some of the board's members. Only the people in it see it, and any of them can add others." }
            }
            if picking {
                MemberChecklist {
                    label: "Members",
                    chosen: chosen(),
                    leave_out,
                    on_change: move |list| chosen.set(list),
                }
            }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(), "{button}" }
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

/// Errors read as lowercase phrases; on their own in the form, they start
/// with a capital.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
