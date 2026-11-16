//! Inviting someone onto one of your boards: the boards you can invite them
//! onto, as items for a `Dropdown` (a person's ⋯ menu on Discover's People,
//! the Invite button on a profile). What came of it goes to `said`.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route,
    components::{
        BoardTile, DropdownAction, DropdownLink,
        icon::{self, Icon},
    },
    error_text,
    shell::use_my_boards,
};
use models::inbox::Invited;

/// A board each to invite `user_id` onto, or a way to start one when you
/// have none you can invite to.
#[component]
pub fn InviteItems(
    user_id: Uuid,
    /// Theirs, for what's said once they're on.
    name: String,
    /// The line under the menu: what came of the last invite.
    said: Signal<Option<String>>,
) -> Element {
    let my_boards = use_my_boards();
    let boards: Vec<(Uuid, String)> = my_boards
        .boards
        .read()
        .as_ref()
        .map(|mine| mine.invitable().map(|board| (board.id, board.name.clone())).collect())
        .unwrap_or_default();

    if boards.is_empty() {
        return rsx! {
            DropdownLink { to: Route::NewBoard {},
                Icon { paths: icon::PLUS, size: 16 }
                span { class: "dropdown-item-text", "Start a board first" }
            }
        };
    }
    rsx! {
        for (board, board_name) in boards {
            DropdownAction { key: "{board}",
                onclick: {
                    let board_name = board_name.clone();
                    let name = name.clone();
                    move |_| {
                        let (board_name, name) = (board_name.clone(), name.clone());
                        let mut said = said;
                        spawn(async move {
                            said.set(Some(match api::boards::invite_to_board(board, user_id).await {
                                Ok(invited) => invited_text(invited, &board_name, &name),
                                Err(err) => error_text(&err),
                            }));
                        });
                    }
                },
                BoardTile { id: board, name: board_name.clone(), size: 20 }
                span { class: "dropdown-item-text", "{board_name}" }
            }
        }
    }
}

/// What to say once `name` has been invited onto `board`.
fn invited_text(invited: Invited, board: &str, name: &str) -> String {
    match invited {
        Invited::Sent => format!("Invited to {board}"),
        Invited::AlreadyInvited => format!("Already invited to {board}"),
        Invited::Joined => format!("{name} is on {board} now"),
        Invited::AlreadyMember => format!("Already on {board}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_came_of_an_invite() {
        assert_eq!(invited_text(Invited::Sent, "Kiln", "Priya"), "Invited to Kiln");
        assert_eq!(invited_text(Invited::AlreadyInvited, "Kiln", "Priya"), "Already invited to Kiln");
        assert_eq!(invited_text(Invited::AlreadyMember, "Kiln", "Priya"), "Already on Kiln");
    }

    #[test]
    fn someone_who_had_asked_is_on_at_once() {
        assert_eq!(invited_text(Invited::Joined, "Kiln", "Priya"), "Priya is on Kiln now");
    }
}
