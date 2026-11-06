//! Turning a message into a work item, from its bar: a dialog with the
//! title it'll have (its first line, `ChannelMessage::to_work_item`) to
//! change, and which to-do space it goes in. The item's description quotes
//! the message and links back to it.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{channel_dialog::channel_title, use_board};
use crate::{
    Route,
    components::{ErrorLine, Mutation, PopoverDialog, capitalized, popover},
    keyed,
    shell::use_me,
};
use models::{
    board::Permission,
    channel::{Channel, ChannelMessage},
    space::{Space, SpaceKind},
    work_item::WorkItemInput,
};

/// The dialog's id: one per channel page, for whichever message opened it.
pub(super) const TO_ITEM: &str = "ch-to-item";

/// The to-do spaces you may add work items to, in the side panel's order.
fn todo_spaces(ctx: super::BoardCtx) -> Vec<Space> {
    let spaces: Vec<Space> =
        ctx.nav.read().spaces.iter().filter(|space| space.kind == SpaceKind::Todo).cloned().collect();
    spaces.into_iter().filter(|space| ctx.can_in(space.id, Permission::Edit)).collect()
}

/// Whether there's a to-do space you may add work items to.
pub(super) fn can_make_items(ctx: super::BoardCtx) -> bool {
    !todo_spaces(ctx).is_empty()
}

/// The dialog, for `message` in `channel` (`opened` counts how often it
/// was opened, so each time starts afresh).
#[component]
pub(super) fn ToWorkItemDialog(channel: Channel, opened: u64, message: Option<ChannelMessage>) -> Element {
    rsx! {
        PopoverDialog { id: TO_ITEM, class: "space-dialog", title: "Make a work item",
            if let Some(message) = message {
                {keyed(rsx! { ToWorkItemForm { key: "{opened}", channel, message } })}
            }
        }
    }
}

#[component]
fn ToWorkItemForm(channel: Channel, message: ChannelMessage) -> Element {
    let ctx = use_board();
    let me = use_me().map(|me| me.id);
    let board = super::board_of(&channel);
    let place = if channel.is_chat { channel_title(ctx, me, &channel) } else { format!("#{}", channel.name) };
    let link = match message.thread_id {
        Some(thread) => Route::ChannelThread { id: board, channel: channel.id, thread },
        None => Route::TextChannel { id: board, channel: channel.id },
    };
    let input = use_signal(|| message.to_work_item(&place, &link.to_string()));
    let mut title = use_signal(|| input.peek().title.clone());
    let spaces = todo_spaces(ctx);
    let mut space = use_signal(|| spaces.first().map(|space| space.id));
    let busy = use_signal(|| false);
    let error = use_signal(|| None::<String>);
    let mut made = use_signal(|| None::<i32>);
    let saving = Mutation { busy, error };

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let Some(space) = space() else {
            saving.fail("Pick a space for it");
            return;
        };
        let input = WorkItemInput { title: title.peek().clone(), ..input.peek().clone() }.trimmed();
        if let Err(err) = input.validate() {
            saving.fail(capitalized(&err));
            return;
        }
        saving.run(api::work_items::create_work_item(board, space, input), move |item| made.set(Some(item.number)));
    };

    if let Some(number) = made() {
        return rsx! {
            div { class: "form space-form",
                p { class: "ch-item-made", "Work item #{number} is made, with this message in it." }
                div { class: "contact-actions space-actions",
                    Link {
                        class: "button button-primary button-small",
                        to: Route::WorkItemPage { id: board, number },
                        onclick: move |_| popover::hide(TO_ITEM),
                        "Open #{number}"
                    }
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        "popovertarget": TO_ITEM,
                        "popovertargetaction": "hide",
                        "Done"
                    }
                }
            }
        };
    }

    rsx! {
        form { class: "form space-form", onsubmit: submit, novalidate: true,
            label { r#for: "ch-item-title", "Title" }
            input {
                id: "ch-item-title",
                r#type: "text",
                autocomplete: "off",
                maxlength: WorkItemInput::MAX_TITLE as i64,
                value: "{title}",
                oninput: move |event| title.set(event.value()),
            }
            if spaces.len() > 1 {
                label { r#for: "ch-item-space", "Space" }
                select {
                    id: "ch-item-space",
                    onchange: move |event| space.set(event.value().parse::<Uuid>().ok()),
                    for found in spaces.iter() {
                        option { key: "{found.id}", value: "{found.id}", selected: space() == Some(found.id), "{found.title}" }
                    }
                }
            }
            p { class: "form-hint", "The message is quoted in its description, with a link back to it." }
            ErrorLine { error: error() }
            div { class: "contact-actions space-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(), "Make work item" }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    "popovertarget": TO_ITEM,
                    "popovertargetaction": "hide",
                    "Cancel"
                }
            }
        }
    }
}
