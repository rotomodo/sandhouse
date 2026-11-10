//! `DiagramEditor`: the diagram page's editor, keeping the drawing on the
//! device as it goes and taking in others' changes as they come
//! (`device_docs::use_synced`), and showing where others' pointers are
//! (`Topic::DiagramCursors`).

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{DiagramCanvas, DiagramState, Home, Presence, use_diagram_state};
use crate::{
    device_docs::{use_device_docs, use_synced},
    gateway::use_topic,
    pages::board::use_board,
    sleep,
};
use models::{
    diagram::{CURSOR_EVERY_MS, DiagramDoc, DiagramFile},
    gateway::Topic,
};

/// How often others' pointers are looked at again even when nobody's
/// moved, so those who've left drop off.
const POINTERS_MS: u32 = 10_000;
/// Each person's pointer color, by where they are among the board's
/// members.
const POINTER_COLORS: [&str; 8] =
    ["#e5484d", "#3e63dd", "#30a46c", "#f76b15", "#8e4ec6", "#0090ff", "#d6409f", "#12a594"];

/// The editor, for a diagram on this device. `can_edit` is false for
/// viewers and diagrams in the trash: they can look around, not change.
/// How saving's going goes to `status_out`, for the header.
#[component]
pub fn DiagramEditor(board: Uuid, diagram: Uuid, can_edit: bool, status_out: Signal<String>) -> Element {
    let id = diagram;
    let docs = use_device_docs();
    let state = use_diagram_state(|| {
        let file = docs.peek_value(board, id).and_then(|value| serde_json::from_value::<DiagramFile>(value).ok());
        file.map(|file| file.doc).unwrap_or_default()
    });
    let error = use_synced(
        board,
        id,
        state.doc,
        can_edit,
        |file: &DiagramFile| file.doc.clone(),
        |file, doc| file.doc = doc,
        move || *state.busy.peek(),
        move |base, theirs| take_in(state, base, theirs),
    );

    // Where this pointer is, for others, when it's moved.
    use_future(move || async move {
        let mut sent = None;
        loop {
            sleep(CURSOR_EVERY_MS).await;
            let at = *state.pointer.peek();
            if at != sent
                && let Some((x, y)) = at
                && api::diagrams::point_on_diagram(board, id, x, y).await.is_ok()
            {
                sent = at;
            }
        }
    });
    // Where others' are.
    let ctx = use_board();
    let pointers = use_topic(Topic::DiagramCursors(id));
    use_future(move || async move {
        loop {
            if let Ok(cursors) = api::diagrams::diagram_cursors(board, id).await {
                let board = ctx.board.peek();
                let others: Vec<Presence> = cursors
                    .into_iter()
                    .map(|cursor| {
                        let place = board.members.iter().position(|m| m.id == cursor.user);
                        let name = place
                            .and_then(|i| board.members[i].username.clone())
                            .unwrap_or_else(|| "Someone".to_owned());
                        let color = POINTER_COLORS[place.unwrap_or(0) % POINTER_COLORS.len()];
                        Presence { x: cursor.x, y: cursor.y, name, color }
                    })
                    .collect();
                drop(board);
                let mut shown = state.others;
                if *shown.peek() != others {
                    shown.set(others);
                }
            }
            pointers.changed_or_every(POINTERS_MS).await;
        }
    });

    // Take this pointer away when leaving.
    use_drop(move || {
        spawn_forever(async move {
            let _ = api::diagrams::leave_diagram(board, id).await;
        });
    });

    // The header shows how saving's going.
    use_effect(move || {
        let text = docs.status(board, id).line(error.read().as_deref(), can_edit);
        if *status_out.peek() != text {
            status_out.set(text);
        }
    });

    rsx! { DiagramCanvas { uid: id, state, can_edit, home: Home { board, diagram: id } } }
}

/// Takes in others' changes (`theirs`, made since `base`), keeping what's
/// not yet written here on top, and the undo steps working on top of
/// theirs.
fn take_in(state: DiagramState, base: &DiagramDoc, theirs: &DiagramDoc) {
    let mine = state.doc.peek().clone();
    let merged = DiagramDoc::merge(base, &mine, theirs);
    let (mut doc, mut undo, mut redo) = (state.doc, state.undo, state.redo);
    for stack in [&mut undo, &mut redo] {
        let rebased: Vec<DiagramDoc> = stack.peek().iter().map(|step| DiagramDoc::merge(base, step, theirs)).collect();
        stack.set(rebased);
    }
    if *doc.peek() != merged {
        doc.set(merged);
    }
}
