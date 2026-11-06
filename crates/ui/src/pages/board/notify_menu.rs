//! How much of the board's chat reaches you (`models::notify`), chosen in
//! a menu: the board's level from the bell beside its name in the side
//! panel (`BoardNotifyMenu`), a channel's from its ⋯ menu
//! (`NotifyChoices`, which can also have it follow the board). Your levels
//! come with the side panel (`BoardNav::notify`); a choice shows at once,
//! and goes back if the server says no.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{BoardCtx, use_board};
use crate::{
    components::{
        Dropdown, DropdownItem, DropdownLabel,
        icon::{self, Icon},
    },
    error_text,
};
use models::notify::{ChannelLevel, NotifyLevel, NotifySettings};

/// The bell beside the board's name: the board's level, and what it means.
#[component]
pub(super) fn BoardNotifyMenu() -> Element {
    let ctx = use_board();
    let name = ctx.board.read().name.clone();
    let level = ctx.nav.read().notify.board_level();
    let paths = if level == NotifyLevel::Nothing { icon::BELL_OFF } else { icon::BELL };
    rsx! {
        Dropdown {
            id: "board-notify".to_owned(),
            class: "page-action bw-side-bell",
            label: format!("Notifications for {name}: {}", level.label()),
            align_end: true,
            trigger: rsx! { Icon { paths, size: 16 } },
            NotifyChoices { channel: None }
            p { class: "dropdown-hint", "What reaches your inbox and your devices. Each channel can be set apart in its ⋯ menu." }
        }
    }
}

/// The levels to choose from, inside a `Dropdown`: for `channel`, or with
/// `None`, for the board. A channel's first choice is following the board.
#[component]
pub(super) fn NotifyChoices(channel: Option<Uuid>) -> Element {
    let ctx = use_board();
    let mut error = use_signal(|| None::<String>);
    let (board_level, own) = {
        let nav = ctx.nav.read();
        (nav.notify.board_level(), channel.and_then(|channel| nav.notify.channel_level(channel)))
    };
    let current = match channel {
        Some(_) => own,
        None => Some(board_level),
    };
    let mut choose = move |level: Option<NotifyLevel>| {
        error.set(None);
        let before = ctx.nav.peek().notify.clone();
        set_level(ctx, channel, level);
        let board = ctx.board.peek().id;
        spawn(async move {
            let done = match (channel, level) {
                (Some(channel), level) => api::channels::set_channel_notify(board, channel, level).await,
                (None, Some(level)) => api::channels::set_board_notify(board, level).await,
                (None, None) => Ok(()),
            };
            if let Err(err) = done {
                let mut nav = ctx.nav;
                nav.write().notify = before;
                error.set(Some(format!("Couldn't change notifications: {}", error_text(&err))));
            }
        });
    };
    rsx! {
        DropdownLabel { "Notifications" }
        if channel.is_some() {
            DropdownItem { selected: own.is_none(), onclick: move |_| choose(None),
                span { class: "dropdown-item-text", "Same as the board ({board_level.label()})" }
            }
        }
        for level in NotifyLevel::ALL {
            DropdownItem { key: "{level}", selected: current == Some(level), onclick: move |_| choose(Some(level)),
                span { class: "dropdown-item-text", "{level.label()}" }
            }
        }
        if let Some(error) = error() {
            p { class: "dropdown-hint dropdown-error", role: "alert", "{error}" }
        }
    }
}

/// Shows `level` as chosen for `channel` (or the board) before the server
/// has it.
fn set_level(ctx: BoardCtx, channel: Option<Uuid>, level: Option<NotifyLevel>) {
    let mut nav = ctx.nav;
    let mut nav = nav.write();
    apply(&mut nav.notify, channel, level);
}

fn apply(settings: &mut NotifySettings, channel: Option<Uuid>, level: Option<NotifyLevel>) {
    match channel {
        None => settings.board = level.or(settings.board),
        Some(channel) => {
            settings.channels.retain(|set| set.channel_id != channel);
            if let Some(level) = level {
                settings.channels.push(ChannelLevel { channel_id: channel, level });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_change_the_board_or_set_a_channel_apart() {
        let general = Uuid::from_u128(1);
        let mut settings = NotifySettings::default();
        apply(&mut settings, None, Some(NotifyLevel::Mentions));
        apply(&mut settings, Some(general), Some(NotifyLevel::Nothing));
        assert_eq!(settings.for_channel(general), NotifyLevel::Nothing);
        apply(&mut settings, Some(general), Some(NotifyLevel::All));
        assert_eq!(settings.channels.len(), 1);
        apply(&mut settings, Some(general), None);
        assert_eq!(settings.for_channel(general), NotifyLevel::Mentions);
    }
}
