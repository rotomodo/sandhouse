//! `DiagramEditor`: the diagram page's editor, saving the drawing as it
//! goes, taking in others' changes as the gateway says they're made
//! (`Topic::SpaceDoc`), and showing where others' pointers are
//! (`Topic::DiagramCursors`).

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{DiagramCanvas, DiagramState, Home, Presence, use_diagram_state};
use crate::{
    cache::{Key, use_cache},
    error_text,
    gateway::use_topic,
    pages::board::use_board,
    sleep,
};
use models::{
    diagram::{CURSOR_EVERY_MS, Diagram, DiagramDoc, Saved},
    gateway::Topic,
};

/// How long after a change it's saved, and how often the editor looks
/// for one to save, in milliseconds.
const TICK_MS: u32 = 600;
/// How often to look for others' changes when the gateway isn't telling
/// us about them.
const POLL_MS: u32 = 3600;
/// How often others' pointers are looked at again even when nobody's
/// moved, so those who've left drop off.
const POINTERS_MS: u32 = 10_000;
/// Each person's pointer color, by where they are among the board's
/// members.
const POINTER_COLORS: [&str; 8] =
    ["#e5484d", "#3e63dd", "#30a46c", "#f76b15", "#8e4ec6", "#0090ff", "#d6409f", "#12a594"];

/// Whether the drawing is saved.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    Saved,
    Saving,
    /// Someone else's changes came in.
    Merged,
    Failed(String),
}

/// The editor, for a diagram that's been loaded, saving it as it goes.
/// `can_edit` is false for viewers and diagrams in the trash: they can
/// look around, not change. `stale`: shown from the cache, so it looks for
/// a newer drawing straight away, not a few ticks in.
#[component]
pub fn DiagramEditor(
    board: Uuid,
    diagram: Diagram,
    can_edit: bool,
    stale: bool,
    status_out: Signal<String>,
) -> Element {
    let id = diagram.id;
    let state = use_diagram_state(|| diagram.doc.clone());
    // The version last saved, or loaded, and the drawing as it was then:
    // what merges start from.
    let saved = use_signal(|| (diagram.version, diagram.doc.clone()));
    let status = use_signal(|| Status::Saved);
    let sync = Sync { state, saved, status };

    // What the server has, kept for coming back: the version and the
    // drawing together, as merges need them.
    let cache = use_cache();
    use_effect(move || {
        let (version, doc) = saved();
        cache.update::<Diagram>(&Key::Diagram(id), |kept| {
            kept.version = version;
            kept.doc = doc;
        });
    });

    // Someone saved: look for their changes on the next tick.
    let mut check = use_signal(move || stale);
    let saves = use_topic(Topic::SpaceDoc(id));
    use_future(move || async move {
        loop {
            saves.changed(POLL_MS).await;
            check.set(true);
        }
    });

    // Saving, and taking in others' changes.
    use_future(move || async move {
        loop {
            sleep(TICK_MS).await;
            if *state.busy.peek() {
                continue;
            }
            let (version, base) = saved.peek().clone();
            let mine = state.doc.peek().clone();
            if can_edit && mine != base {
                if let Err(err) = mine.validate() {
                    sync.set_status(Status::Failed(err));
                    continue;
                }
                sync.set_status(Status::Saving);
                match api::diagrams::save_diagram(board, id, version, mine.clone()).await {
                    Ok(Saved::Saved { version }) => {
                        let mut saved = saved;
                        saved.set((version, mine));
                        sync.set_status(Status::Saved);
                    }
                    Ok(Saved::Merged { version, doc: merged }) => sync.take_in(version, merged),
                    Err(err) => {
                        sync.set_status(Status::Failed(error_text(&err)));
                        // Not straight away again.
                        sleep(TICK_MS * 4).await;
                    }
                }
                continue;
            }
            if !*check.peek() {
                continue;
            }
            check.set(false);
            let Ok(latest) = api::diagrams::diagram_version(board, id).await else {
                continue;
            };
            if latest != saved.peek().0
                && let Ok(fresh) = api::diagrams::get_diagram(board, id).await
            {
                sync.take_in(fresh.version, fresh.doc);
            }
        }
    });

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

    // Save what's left when leaving, and take this pointer away.
    use_drop(move || {
        spawn_forever(async move {
            let _ = api::diagrams::leave_diagram(board, id).await;
        });
        let (version, base) = saved.peek().clone();
        let mine = state.doc.peek().clone();
        if can_edit && mine != base && mine.validate().is_ok() {
            spawn_forever(async move {
                if let Ok(Saved::Saved { version }) =
                    api::diagrams::save_diagram(board, id, version, mine.clone()).await
                {
                    cache.update::<Diagram>(&Key::Diagram(id), |kept| {
                        kept.version = version;
                        kept.doc = mine;
                    });
                }
            });
        }
    });

    // The header shows how saving's going.
    use_effect(move || {
        let text = match &*status.read() {
            Status::Saved => if can_edit { "Saved" } else { "" }.to_owned(),
            Status::Saving => "Saving…".to_owned(),
            Status::Merged => "Updated with others' changes".to_owned(),
            Status::Failed(err) => format!("Couldn't save: {err}"),
        };
        if *status_out.peek() != text {
            status_out.set(text);
        }
    });

    rsx! { DiagramCanvas { uid: id, state, can_edit, home: Home { board, diagram: id } } }
}

/// What `DiagramEditor` keeps in step with the server.
#[derive(Clone, Copy)]
struct Sync {
    state: DiagramState,
    saved: Signal<(String, DiagramDoc)>,
    status: Signal<Status>,
}

impl Sync {
    fn set_status(self, next: Status) {
        let mut status = self.status;
        if *status.peek() != next {
            status.set(next);
        }
    }

    /// Takes in a newer version (someone else's, or a save merged with
    /// theirs), keeping what's not yet saved here on top, and the undo
    /// steps working on top of theirs.
    fn take_in(self, version: String, theirs: DiagramDoc) {
        let (_, base) = self.saved.peek().clone();
        let mine = self.state.doc.peek().clone();
        let merged = DiagramDoc::merge(&base, &mine, &theirs);
        let (mut saved, mut doc, mut undo, mut redo) = (self.saved, self.state.doc, self.state.undo, self.state.redo);
        for stack in [&mut undo, &mut redo] {
            let rebased: Vec<DiagramDoc> =
                stack.peek().iter().map(|step| DiagramDoc::merge(&base, step, &theirs)).collect();
            stack.set(rebased);
        }
        saved.set((version, theirs));
        if *doc.peek() != merged {
            doc.set(merged);
        }
        self.set_status(if mine == base { Status::Saved } else { Status::Merged });
    }
}
