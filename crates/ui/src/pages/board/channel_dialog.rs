//! A dialog for who's in a channel: adding a text channel (the whole
//! board's, or chosen members' only), starting a chat with some of the
//! board's members (named, or going by who's in it), choosing who sees a
//! text channel, and adding people to a chat; and for renaming a chat and
//! asking before a channel is deleted. One per board,
//! like the space dialog, told what it's for by `BoardCtx::people`
//! (`open`). The channel's ⋯ menu (`channel_menu`) opens most of them.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, use_board, visibility::MemberChecklist};
use crate::{
    Route,
    components::{ErrorLine, PopoverDialog, popover},
    error_text, keyed,
    shell::use_me,
    voice::use_voice,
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
    /// Who sees a text channel: the whole board, or chosen members.
    Members(Channel),
    /// More people for a chat.
    AddToChat(Channel),
    /// A chat's name, for everyone in it.
    Rename(Channel),
    /// Deleting a channel, messages and files and all.
    Delete(Channel),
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
        ChannelKind::Text => Route::TextChannel { id: super::board_of(&channel), channel: channel.id },
        ChannelKind::Voice => Route::VoiceChannel { id: super::board_of(&channel), channel: channel.id },
    }
}

/// What to call a channel or chat here: a chat by who else is in it.
pub(super) fn channel_title(ctx: BoardCtx, me: Option<Uuid>, channel: &Channel) -> String {
    channel.title(me, |id| member_name(ctx, id))
}

/// A board member's name, if they're still on it.
pub(super) fn member_name(ctx: BoardCtx, id: Uuid) -> Option<String> {
    let board = ctx.board.read();
    board.members.iter().find(|member| member.id == id).map(|member| member.display_name().to_owned())
}

/// What a chat among `people` (besides you) is called without a name: the
/// name field's placeholder.
fn people_title(ctx: BoardCtx, people: &[Uuid]) -> String {
    if people.is_empty() {
        return String::new();
    }
    let names: Vec<String> =
        people.iter().map(|id| member_name(ctx, *id).unwrap_or_else(|| "someone who left".to_owned())).collect();
    Channel::people_title(&names)
}

#[component]
pub(super) fn ChannelDialog() -> Element {
    let ctx = use_board();
    let (opened, what) = ctx.people.read().clone();
    let title = match &what {
        Some(PeopleFor::NewChannel) | None => "New text channel".to_owned(),
        Some(PeopleFor::NewChat) => "New chat".to_owned(),
        Some(PeopleFor::Members(channel)) => format!("Members of #{}", channel.name),
        Some(PeopleFor::AddToChat(_)) => "Add people to this chat".to_owned(),
        Some(PeopleFor::Rename(_)) => "Rename chat".to_owned(),
        Some(PeopleFor::Delete(channel)) => format!("Delete {}?", label(channel)),
    };
    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog", title,
            if let Some(PeopleFor::Delete(channel)) = what {
                {keyed(rsx! { DeleteForm { key: "{opened}", channel } })}
            } else if let Some(PeopleFor::Rename(channel)) = what {
                {keyed(rsx! { RenameForm { key: "{opened}", channel } })}
            } else if let Some(what) = what {
                {keyed(rsx! { PeopleForm { key: "{opened}", what } })}
            }
        }
    }
}

/// A channel as it's named in a question: `#name`, or a voice channel's
/// name.
fn label(channel: &Channel) -> String {
    match channel.kind {
        ChannelKind::Text => format!("#{}", channel.name),
        ChannelKind::Voice => channel.name.clone(),
    }
}

/// Asks before deleting a channel, which takes its messages and files
/// with it. Leaves it first if it's the voice channel you're in, and the
/// channel's page if that's open.
#[component]
fn DeleteForm(channel: Channel) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let route = use_route::<Route>();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let (board, id) = (super::board_of(&channel), channel.id);
    let open_here = matches!(route,
        Route::TextChannel { channel, .. } | Route::ChannelThread { channel, .. } | Route::VoiceChannel { channel, .. }
            if channel == id);
    let what = match channel.kind {
        ChannelKind::Text => "Its messages and the files sent in it go too. This can't be undone.",
        ChannelKind::Voice => "Anyone in it is disconnected. This can't be undone.",
    };

    let delete = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::channels::delete_channel(board, id).await {
                Ok(()) => {
                    if voice.is_in(id) {
                        voice.leave();
                    }
                    // The side panel drops it, then we leave its page; both
                    // before that re-renders as "No such channel".
                    ctx.fetch_nav().await;
                    popover::hide(DIALOG);
                    if open_here {
                        navigator().push(Route::BoardPage { id: board });
                    }
                }
                Err(err) => {
                    error.set(Some(capitalized(&error_text(&err))));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        div { class: "form space-form",
            p { class: "form-hint", "{what}" }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                    if busy() { "Deleting…" } else { "Delete channel" }
                }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": DIALOG,
                    "popovertargetaction": "hide",
                    // The safe one, to start.
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    "Cancel"
                }
            }
        }
    }
}

#[component]
fn PeopleForm(what: PeopleFor) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut name = use_signal(String::new);
    // Members of a channel start as it is: chosen members, or the board.
    let was_private = matches!(&what, PeopleFor::Members(channel) if channel.members.is_some());
    let mut private = use_signal(|| was_private);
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
    let choosing_who = matches!(&what, PeopleFor::NewChannel | PeopleFor::Members(_));
    let picking = if choosing_who { private() } else { true };
    let button = match &what {
        PeopleFor::NewChannel => "Create",
        PeopleFor::NewChat => "Start chat",
        PeopleFor::Members(_) => "Save",
        PeopleFor::AddToChat(_) | PeopleFor::Rename(_) | PeopleFor::Delete(_) => "Add",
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
            let typed = if what == PeopleFor::NewChat {
                Channel::normalize_chat_name(&name.peek())
            } else {
                Channel::normalize_name(ChannelKind::Text, &name.peek())
            };
            let checked = match what {
                PeopleFor::NewChannel => Channel::validate_name(&typed),
                PeopleFor::NewChat => Channel::validate_chat_name(&typed),
                _ => Ok(()),
            };
            if let Err(err) = checked {
                error.set(Some(capitalized(&err)));
                return;
            }
            busy.set(true);
            error.set(None);
            // New ones open once made; changes stay where you are (the
            // side panel's menu, say).
            let opens = matches!(what, PeopleFor::NewChannel | PeopleFor::NewChat);
            spawn(async move {
                let result = match what {
                    PeopleFor::NewChannel if private() => {
                        api::channels::create_private_channel(board, typed, list).await
                    }
                    PeopleFor::NewChannel => api::channels::create_channel(board, ChannelKind::Text, typed).await,
                    // Unnamed, the same people's chat opens again; named,
                    // it's a new one.
                    PeopleFor::NewChat if typed.is_empty() => api::channels::start_chat(board, list).await,
                    PeopleFor::NewChat => api::channels::start_named_chat(board, list, typed).await,
                    PeopleFor::Members(channel) if private() => {
                        api::channels::set_channel_members(board, channel.id, list).await
                    }
                    PeopleFor::Members(channel) if channel.members.is_some() => {
                        api::channels::open_channel_to_board(board, channel.id).await
                    }
                    // The whole board's, and staying so: nothing to change.
                    PeopleFor::Members(channel) => Ok(channel),
                    PeopleFor::AddToChat(channel) => api::channels::add_to_chat(board, channel.id, list).await,
                    PeopleFor::Rename(channel) | PeopleFor::Delete(channel) => Ok(channel),
                };
                match result {
                    Ok(channel) => {
                        ctx.fetch_nav().await;
                        popover::hide(DIALOG);
                        if opens {
                            navigator().push(channel_route(&channel));
                        }
                    }
                    Err(err) => error.set(Some(capitalized(&error_text(&err)))),
                }
                busy.set(false);
            });
        }
    };

    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            if what == PeopleFor::NewChat {
                label { r#for: "chat-name", "Name" }
                input {
                    id: "chat-name",
                    r#type: "text",
                    autocomplete: "off",
                    maxlength: Channel::MAX_NAME as i64,
                    // Left empty, it goes by who's in it: this.
                    placeholder: people_title(ctx, &chosen()),
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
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
            }
            if choosing_who {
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
                if was_private && !private() {
                    p { class: "form-hint", "Everyone on the board will be able to read its earlier messages and files too." }
                }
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

/// Names a chat, for everyone in it. Emptied, it goes by who's in it
/// again, which the field shows when it's empty.
#[component]
fn RenameForm(channel: Channel) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let (board, id) = (super::board_of(&channel), channel.id);
    let mut name = use_signal(|| channel.name.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let others: Vec<Uuid> = channel.members.iter().flatten().copied().filter(|member| Some(*member) != me).collect();
    let unnamed = people_title(ctx, &others);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let typed = Channel::normalize_chat_name(&name.peek());
        if let Err(err) = Channel::validate_chat_name(&typed) {
            error.set(Some(capitalized(&err)));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::channels::rename_chat(board, id, typed).await {
                Ok(_) => {
                    ctx.fetch_nav().await;
                    popover::hide(DIALOG);
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            label { r#for: "chat-rename", "Name" }
            input {
                id: "chat-rename",
                r#type: "text",
                autocomplete: "off",
                maxlength: Channel::MAX_NAME as i64,
                placeholder: unnamed,
                value: "{name}",
                oninput: move |event| name.set(event.value()),
            }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(), "Save" }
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
