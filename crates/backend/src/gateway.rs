//! Who may hear about what over the gateway (`api::gateway`). A topic is
//! checked when a client subscribes to it, the way reading what it names
//! would be: a notice says nothing but "this changed", but even that isn't
//! for anyone who couldn't look.

use std::collections::HashSet;

use models::gateway::{MAX_TOPICS, Topic};
use uuid::Uuid;

use crate::{
    actions::{Actor, Need, chats::ChatNeed},
    db::{self, spaces::Holder},
    state::AppState,
};

/// The topics out of `wanted` that `me` may hear about: no repeats, at most
/// `MAX_TOPICS`, in the order asked.
pub async fn allowed(state: &AppState, me: Uuid, wanted: Vec<Topic>) -> Vec<Topic> {
    let mut seen = HashSet::new();
    let mut topics = Vec::new();
    for topic in wanted {
        if topics.len() == MAX_TOPICS {
            break;
        }
        if seen.insert(topic) && may_hear(state, me, topic).await {
            topics.push(topic);
        }
    }
    topics
}

async fn may_hear(state: &AppState, me: Uuid, topic: Topic) -> bool {
    let actor = Actor::checking(state, me);
    match topic {
        Topic::Inbox(user) => user == me,
        Topic::BoardNav(board) => actor.reach(board).await.is_ok(),
        // Every member sees the board's channels; a members-only one or a
        // chat, only its members; a direct chat, its two people.
        // `Conversation` is a direct chat's, for apps from before those
        // were channels.
        Topic::Channel(id) | Topic::ChannelTyping(id) | Topic::Conversation(id) => {
            actor.chat(None, id, ChatNeed::Read).await.is_ok()
        }
        // Not someone else's private space.
        Topic::Space(id) => match db::spaces::board_of(&state.db, id).await {
            Ok(Some(board)) => actor.within(board, Holder::Space(id), Need::Read).await.is_ok(),
            _ => false,
        },
        // A LaTeX document you may read.
        Topic::Latex(id) => {
            match db::items::find(&state.db, models::item::ItemRef::new(models::item::ItemKind::Latex, id)).await {
                Ok(Some(found)) => actor.within(found.target.board_id, Holder::LatexDoc(id), Need::Read).await.is_ok(),
                _ => false,
            }
        }
        // A work item you may read.
        Topic::WorkItem(id) => {
            match db::items::find(&state.db, models::item::ItemRef::new(models::item::ItemKind::WorkItem, id)).await {
                Ok(Some(found)) => match found.target.number {
                    Some(number) => {
                        actor.within(found.target.board_id, Holder::WorkItem(number), Need::Read).await.is_ok()
                    }
                    None => false,
                },
                _ => false,
            }
        }
        // A diagram you may see.
        Topic::Diagram(id) | Topic::DiagramCursors(id) => {
            match db::items::find(&state.db, models::item::ItemRef::new(models::item::ItemKind::Diagram, id)).await {
                Ok(Some(found)) => actor.within(found.target.board_id, Holder::Diagram(id), Need::Read).await.is_ok(),
                _ => false,
            }
        }
        // A space document you may read.
        Topic::SpaceDoc(id) => match db::space_docs::board_of(&state.db, id).await {
            Ok(Some(board)) => actor.within(board, Holder::SpaceDoc(id), Need::Read).await.is_ok(),
            _ => false,
        },
        // A page you may read.
        Topic::Page(id) => {
            match db::items::find(&state.db, models::item::ItemRef::new(models::item::ItemKind::Page, id)).await {
                Ok(Some(found)) => actor.within(found.target.board_id, Holder::Page(id), Need::Read).await.is_ok(),
                _ => false,
            }
        }
    }
}
