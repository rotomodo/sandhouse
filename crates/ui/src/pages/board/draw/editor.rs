//! The sketch editor: an endless sheet of paper to draw on with a pen or
//! a highlighter (any color, any width), rub out with the eraser, and move
//! around (the hand, Space, Shift, Ctrl or Cmd held while dragging, the
//! middle button, the wheel; Ctrl or Cmd and the wheel, or a pinch, to
//! zoom). Wandered off what's drawn, `BackToContent` brings it back, as in
//! diagrams (`components::canvas`).
//!
//! With a stylus, fingers move the paper rather than draw: a palm resting
//! on the screen leaves no marks. A stylus counts once it's touched the
//! screen.
//!
//! The sketch is kept on the device a moment after each change, and goes
//! up from there (`device_docs::use_synced`); others' strokes come in as
//! the device store gets them, merged stroke by stroke
//! (`SketchDoc::merge`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::canvas::{PaperPattern, Strokes, path_d, tool_class};
use crate::{
    components::{
        ColorWheel, Dropdown, DropdownItem, IconButton,
        canvas::{self, BackToContent, View, capture_pointer, wandered_off},
        icon::{self, Icon},
    },
    device_docs::{SaveLine, use_device_docs, use_synced},
};
use models::sketch::{self, MAX_POINTS, Paper, SketchDoc, SketchFile, Stroke, simplify};

const MIN_ZOOM: f64 = 0.2;
const MAX_ZOOM: f64 = 5.0;
/// How far the eraser reaches, in screen pixels.
const ERASER_REACH: f64 = 10.0;
/// How many undo steps are kept.
const MAX_UNDO: usize = 200;
/// How far a point may stray, in screen pixels, when a finished stroke's
/// points are thinned out.
const SMOOTHING: f64 = 0.6;

/// The pen's colors, and what each is called.
const INKS: &[(&str, &str)] = &[
    ("#1f2328", "Black"),
    ("#2f6fde", "Blue"),
    ("#d93f3f", "Red"),
    ("#1f9d55", "Green"),
    ("#8a4fd8", "Purple"),
    ("#e67e22", "Orange"),
];
/// The highlighter's.
const MARKERS: &[(&str, &str)] =
    &[("#ffd400", "Yellow"), ("#7ee07e", "Green"), ("#6ecbff", "Blue"), ("#ff8fc8", "Pink")];
/// How wide the pen draws, from fine to bold, and where it starts; and
/// the highlighter.
const PEN_WIDTHS: (f64, f64, f64) = (1.0, 24.0, 3.0);
const MARKER_WIDTHS: (f64, f64, f64) = (6.0, 48.0, 18.0);

type Pt = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    Pen,
    Highlighter,
    Eraser,
    /// Moving around.
    Hand,
}

impl Tool {
    const ALL: [Tool; 4] = [Tool::Pen, Tool::Highlighter, Tool::Eraser, Tool::Hand];

    fn label(self) -> &'static str {
        match self {
            Tool::Pen => "Pen (P)",
            Tool::Highlighter => "Highlighter (H)",
            Tool::Eraser => "Eraser (E)",
            Tool::Hand => "Move around (or hold Space, Shift or Ctrl and drag)",
        }
    }

    fn icon(self) -> &'static [&'static str] {
        match self {
            Tool::Pen => icon::PENCIL,
            Tool::Highlighter => icon::HIGHLIGHTER,
            Tool::Eraser => icon::ERASER,
            Tool::Hand => icon::HAND,
        }
    }

    /// The kind of stroke it draws, if it draws.
    fn ink(self) -> Option<sketch::Tool> {
        match self {
            Tool::Pen => Some(sketch::Tool::Pen),
            Tool::Highlighter => Some(sketch::Tool::Highlighter),
            Tool::Eraser | Tool::Hand => None,
        }
    }
}

/// Where a sketch with nothing on it opens: the paper's top left, a
/// little in.
const START: View = View { x: -40.0, y: -40.0, zoom: 1.0 };

/// A pointer held down, and what it's doing.
#[derive(Clone, Debug, PartialEq)]
enum Gesture {
    /// Drawing with `tool`, as it was when the stroke began.
    Draw { pointer: i32, tool: Tool },
    /// Rubbing out, from how the sketch was when it began (one undo step
    /// for the whole rub).
    Erase { pointer: i32, before: SketchDoc },
    /// Moving the paper: where the pointer went down (on screen), and the
    /// view then.
    Pan { pointer: i32, from: Pt, view: View },
    /// Two fingers: their distance and middle (on screen) when the second
    /// came down, and the view then.
    Pinch { pointers: [(i32, Pt); 2], distance: f64, middle: Pt, view: View },
}

/// The editor's state, all signals, so it's `Copy` into every handler.
#[derive(Clone, Copy, PartialEq)]
struct Sk {
    uid: Uuid,
    can_edit: bool,
    doc: Signal<SketchDoc>,
    undo: Signal<Vec<SketchDoc>>,
    redo: Signal<Vec<SketchDoc>>,
    /// A stroke or rub under way: not saved, others' changes held back.
    busy: Signal<bool>,
    tool: Signal<Tool>,
    /// Space, Shift, Ctrl or Cmd held: the hand, whatever the tool.
    pan_held: Signal<bool>,
    ink: Signal<String>,
    marker: Signal<String>,
    pen_width: Signal<f64>,
    marker_width: Signal<f64>,
    view: Signal<View>,
    /// The stage on screen: left, top, width, height.
    frame: Signal<(f64, f64, f64, f64)>,
    stage: Signal<Option<std::rc::Rc<MountedData>>>,
    /// The stroke being drawn, in canvas units.
    live: Signal<Vec<Pt>>,
    gesture: Signal<Option<Gesture>>,
    /// Pointers down (by id) and where, on screen, for pinching.
    touches: Signal<Vec<(i32, Pt)>>,
    /// A stylus has touched the screen: fingers move the paper.
    stylus: Signal<bool>,
}

impl Sk {
    fn to_canvas(self, (cx, cy): Pt) -> Pt {
        let (left, top, _, _) = *self.frame.peek();
        let view = *self.view.peek();
        ((cx - left) / view.zoom + view.x, (cy - top) / view.zoom + view.y)
    }

    fn set_view(self, next: View) {
        let mut view = self.view;
        if *view.peek() != next {
            view.set(next);
        }
    }

    /// Zooms to `zoom`, keeping the screen point `at` where it is.
    fn zoom_at(self, zoom: f64, at: Pt) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let (left, top, _, _) = *self.frame.peek();
        let (x, y) = self.to_canvas(at);
        self.set_view(View { x: x - (at.0 - left) / zoom, y: y - (at.1 - top) / zoom, zoom });
    }

    /// Zooms by `factor` about the middle of the screen.
    fn zoom_by(self, factor: f64) {
        let (left, top, width, height) = *self.frame.peek();
        let zoom = self.view.peek().zoom * factor;
        self.zoom_at(zoom, (left + width / 2.0, top + height / 2.0));
    }

    /// Shows the whole sketch, at most at 100%; the top left of the paper
    /// if nothing's drawn.
    fn fit(self) {
        let Some(bounds) = self.doc.peek().bounds() else {
            self.set_view(START);
            return;
        };
        if let Some(fitted) = canvas::fit(bounds, *self.frame.peek(), 40.0, MIN_ZOOM) {
            self.set_view(fitted);
        }
    }

    fn measure(self) {
        let Some(stage) = self.stage.peek().clone() else { return };
        let mut frame = self.frame;
        spawn(async move {
            if let Ok(rect) = stage.get_client_rect().await {
                let next = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
                if *frame.peek() != next {
                    frame.set(next);
                }
            }
        });
    }

    /// The tool a press uses: the hand while Space, Shift, Ctrl or Cmd is
    /// held.
    fn tool_now(self) -> Tool {
        if *self.pan_held.peek() { Tool::Hand } else { *self.tool.peek() }
    }

    fn set_pan_held(self, now: bool) {
        let mut held = self.pan_held;
        if *held.peek() != now {
            held.set(now);
        }
    }

    /// The color `tool` draws in.
    fn color_of(self, tool: Tool) -> Signal<String> {
        if tool == Tool::Highlighter { self.marker } else { self.ink }
    }

    /// How wide `tool` draws.
    fn width_of(self, tool: Tool) -> Signal<f64> {
        if tool == Tool::Highlighter { self.marker_width } else { self.pen_width }
    }

    /// Changes the sketch, as one undo step.
    fn change(self, apply: impl FnOnce(&mut SketchDoc)) {
        let before = self.doc.peek().clone();
        let mut next = before.clone();
        apply(&mut next);
        if next != before {
            self.remember(before);
            let mut doc = self.doc;
            doc.set(next);
        }
    }

    /// Keeps `before` as the last undo step.
    fn remember(self, before: SketchDoc) {
        let (mut undo, mut redo) = (self.undo, self.redo);
        let mut steps = undo.write();
        steps.push(before);
        if steps.len() > MAX_UNDO {
            steps.remove(0);
        }
        if !redo.peek().is_empty() {
            redo.set(Vec::new());
        }
    }

    fn undo(self) {
        self.step(self.undo, self.redo);
    }

    fn redo(self) {
        self.step(self.redo, self.undo);
    }

    fn step(self, mut from: Signal<Vec<SketchDoc>>, mut to: Signal<Vec<SketchDoc>>) {
        if !self.can_edit || self.gesture.peek().is_some() {
            return;
        }
        let Some(back) = from.write().pop() else { return };
        let mut doc = self.doc;
        to.write().push(doc.peek().clone());
        doc.set(back);
    }

    fn set_busy(self, now: bool) {
        let mut busy = self.busy;
        if *busy.peek() != now {
            busy.set(now);
        }
    }

    fn press(self, event: PointerEvent) {
        use dioxus::html::input_data::MouseButton;
        let client = event.client_coordinates();
        let at = (client.x, client.y);
        let pointer = event.pointer_id();
        let kind = event.pointer_type();
        let mut touches = self.touches;
        touches.write().retain(|(id, _)| *id != pointer);
        touches.write().push((pointer, at));
        if kind == "pen" && !*self.stylus.peek() {
            let mut stylus = self.stylus;
            stylus.set(true);
        }
        focus(self.uid);
        // A second finger: pinch, dropping a stroke just begun.
        let fingers: Vec<(i32, Pt)> = touches.peek().clone();
        if kind == "touch" && fingers.len() == 2 {
            if matches!(*self.gesture.peek(), Some(Gesture::Draw { .. })) {
                let mut live = self.live;
                live.set(Vec::new());
            }
            if let Some(Gesture::Erase { before, .. }) = self.gesture.peek().clone() {
                self.finish_erase(before);
            }
            self.set_busy(false);
            let (a, b) = (fingers[0].1, fingers[1].1);
            let mut gesture = self.gesture;
            gesture.set(Some(Gesture::Pinch {
                pointers: [fingers[0], fingers[1]],
                distance: dist(a, b).max(1.0),
                middle: mid(a, b),
                view: *self.view.peek(),
            }));
            capture(self.uid, pointer);
            return;
        }
        if self.gesture.peek().is_some() {
            return;
        }
        let button = event.trigger_button();
        if matches!(button, Some(MouseButton::Secondary)) {
            return;
        }
        self.measure();
        capture(self.uid, pointer);
        let tool = self.tool_now();
        let modifiers = event.modifiers();
        let pan = !self.can_edit
            || tool == Tool::Hand
            || modifiers.shift()
            || modifiers.ctrl()
            || modifiers.meta()
            || matches!(button, Some(MouseButton::Auxiliary))
            || (kind == "touch" && *self.stylus.peek());
        let mut gesture = self.gesture;
        if pan {
            gesture.set(Some(Gesture::Pan { pointer, from: at, view: *self.view.peek() }));
            return;
        }
        let point = self.to_canvas(at);
        self.set_busy(true);
        if tool == Tool::Eraser {
            gesture.set(Some(Gesture::Erase { pointer, before: self.doc.peek().clone() }));
            self.erase_at(point);
        } else {
            let mut live = self.live;
            live.set(vec![point]);
            gesture.set(Some(Gesture::Draw { pointer, tool }));
        }
    }

    fn drag(self, event: PointerEvent) {
        let client = event.client_coordinates();
        let at = (client.x, client.y);
        let pointer = event.pointer_id();
        let mut touches = self.touches;
        if let Some(found) = touches.write().iter_mut().find(|(id, _)| *id == pointer) {
            found.1 = at;
        }
        let gesture = self.gesture.peek().clone();
        match gesture {
            Some(Gesture::Draw { pointer: down, .. }) if down == pointer => {
                let point = self.to_canvas(at);
                let zoom = self.view.peek().zoom;
                let mut live = self.live;
                let far_enough = live.peek().last().is_none_or(|last| dist(*last, point) * zoom >= 1.0);
                if far_enough && live.peek().len() < MAX_POINTS {
                    live.write().push(point);
                }
            }
            Some(Gesture::Erase { pointer: down, .. }) if down == pointer => {
                self.erase_at(self.to_canvas(at));
            }
            Some(Gesture::Pan { pointer: down, from, view }) if down == pointer => {
                self.set_view(View {
                    x: view.x - (at.0 - from.0) / view.zoom,
                    y: view.y - (at.1 - from.1) / view.zoom,
                    ..view
                });
            }
            Some(Gesture::Pinch { pointers, distance, middle, view })
                if pointers.iter().any(|(id, _)| *id == pointer) =>
            {
                let now: Vec<Pt> = pointers
                    .iter()
                    .map(|(id, start)| touches.peek().iter().find(|(t, _)| t == id).map_or(*start, |(_, at)| *at))
                    .collect();
                let (a, b) = (now[0], now[1]);
                let zoom = (view.zoom * dist(a, b) / distance).clamp(MIN_ZOOM, MAX_ZOOM);
                let (left, top, _, _) = *self.frame.peek();
                // The canvas point under the fingers' first middle stays
                // under their middle now.
                let anchor = ((middle.0 - left) / view.zoom + view.x, (middle.1 - top) / view.zoom + view.y);
                let now_mid = mid(a, b);
                self.set_view(View {
                    x: anchor.0 - (now_mid.0 - left) / zoom,
                    y: anchor.1 - (now_mid.1 - top) / zoom,
                    zoom,
                });
            }
            _ => {}
        }
    }

    fn release(self, event: PointerEvent) {
        let pointer = event.pointer_id();
        let mut touches = self.touches;
        touches.write().retain(|(id, _)| *id != pointer);
        let gesture = self.gesture.peek().clone();
        let mut held = self.gesture;
        match gesture {
            Some(Gesture::Draw { pointer: down, tool }) if down == pointer => {
                held.set(None);
                self.finish_stroke(tool);
                self.set_busy(false);
            }
            Some(Gesture::Erase { pointer: down, before }) if down == pointer => {
                held.set(None);
                self.finish_erase(before);
                self.set_busy(false);
            }
            Some(Gesture::Pan { pointer: down, .. }) if down == pointer => held.set(None),
            Some(Gesture::Pinch { pointers, .. }) if pointers.iter().any(|(id, _)| *id == pointer) => {
                held.set(None);
            }
            _ => {}
        }
    }

    /// The stroke drawn, thinned out and kept.
    fn finish_stroke(self, tool: Tool) {
        let mut live = self.live;
        let points = std::mem::take(&mut *live.write());
        let (Some(ink), Some(_)) = (tool.ink(), points.first()) else { return };
        let zoom = self.view.peek().zoom;
        let points = simplify(&points, SMOOTHING / zoom);
        let round = |v: f64| (v * 10.0).round() / 10.0;
        let stroke = Stroke {
            id: Uuid::new_v4(),
            tool: ink,
            color: self.color_of(tool).peek().clone(),
            width: *self.width_of(tool).peek(),
            points: points.iter().flat_map(|(x, y)| [round(*x), round(*y)]).collect(),
        };
        self.change(|doc| doc.strokes.push(stroke));
    }

    fn finish_erase(self, before: SketchDoc) {
        if *self.doc.peek() != before {
            self.remember(before);
        }
    }

    /// Rubs out every stroke within reach of `at`.
    fn erase_at(self, at: Pt) {
        let reach = ERASER_REACH / self.view.peek().zoom;
        let mut doc = self.doc;
        if doc.peek().strokes.iter().any(|stroke| stroke.touches(at, reach)) {
            doc.write().strokes.retain(|stroke| !stroke.touches(at, reach));
        }
    }

    /// A gesture the browser took away (a system swipe, a long press).
    fn cancel(self, event: PointerEvent) {
        let pointer = event.pointer_id();
        if let Some(Gesture::Draw { pointer: down, .. }) = *self.gesture.peek()
            && down == pointer
        {
            let mut live = self.live;
            live.set(Vec::new());
        }
        self.release(event);
        self.set_busy(false);
    }

    fn key(self, event: KeyboardEvent) {
        let modifiers = event.modifiers();
        let command = modifiers.ctrl() || modifiers.meta();
        let mut tool = self.tool;
        match event.key() {
            Key::Character(c) if command && c.eq_ignore_ascii_case("z") => {
                event.prevent_default();
                if modifiers.shift() { self.redo() } else { self.undo() }
            }
            Key::Character(c) if command && c.eq_ignore_ascii_case("y") => {
                event.prevent_default();
                self.redo();
            }
            Key::Character(c) if command && (c == "=" || c == "+") => {
                event.prevent_default();
                self.zoom_by(1.25);
            }
            Key::Character(c) if command && c == "-" => {
                event.prevent_default();
                self.zoom_by(0.8);
            }
            Key::Character(c) if command && c == "0" => {
                event.prevent_default();
                self.fit();
            }
            Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Meta) => self.set_pan_held(true),
            Key::Character(_) if command || modifiers.alt() => {}
            Key::Character(c) if c == " " => {
                event.prevent_default();
                self.set_pan_held(true);
            }
            Key::Character(c) if self.can_edit => match c.to_ascii_lowercase().as_str() {
                "p" | "b" => tool.set(Tool::Pen),
                "h" => tool.set(Tool::Highlighter),
                "e" => tool.set(Tool::Eraser),
                _ => {}
            },
            _ => {}
        }
    }
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn mid(a: Pt, b: Pt) -> Pt {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// The stage's element id.
fn stage_id(uid: Uuid) -> String {
    format!("sk-stage-{}", uid.simple())
}

/// The canvas's element id, for downloading what's drawn.
pub(super) fn canvas_id(uid: Uuid) -> String {
    format!("sk-canvas-{}", uid.simple())
}

/// Has the canvas keep getting `pointer`'s moves until it's let go,
/// wherever it goes.
fn capture(uid: Uuid, pointer: i32) {
    capture_pointer(&canvas_id(uid), pointer);
}

fn focus(uid: Uuid) {
    let _ =
        document::eval("const id = await dioxus.recv(); document.getElementById(id)?.focus({ preventScroll: true });")
            .send(stage_id(uid));
}

/// The editor, for a sketch on this device. `can_edit` is false for
/// viewers and sketches in the trash: they can look around, not draw.
/// How saving's going goes to `status_out`, for the header.
#[component]
pub fn SketchEditor(board: Uuid, sketch: Uuid, can_edit: bool, status_out: Signal<SaveLine>) -> Element {
    let docs = use_device_docs();
    let sk = Sk {
        uid: sketch,
        can_edit,
        doc: use_signal(|| docs.peek_value::<SketchFile>(board, sketch).map(|file| file.doc).unwrap_or_default()),
        undo: use_signal(Vec::new),
        redo: use_signal(Vec::new),
        busy: use_signal(|| false),
        tool: use_signal(|| Tool::Pen),
        pan_held: use_signal(|| false),
        ink: use_signal(|| INKS[0].0.to_owned()),
        marker: use_signal(|| MARKERS[0].0.to_owned()),
        pen_width: use_signal(|| PEN_WIDTHS.2),
        marker_width: use_signal(|| MARKER_WIDTHS.2),
        view: use_signal(|| START),
        frame: use_signal(|| (0.0, 0.0, 0.0, 0.0)),
        stage: use_signal(|| None),
        live: use_signal(Vec::new),
        gesture: use_signal(|| None),
        touches: use_signal(Vec::new),
        stylus: use_signal(|| false),
    };
    use_synced(
        board,
        sketch,
        sk.doc,
        can_edit,
        |file: &SketchFile| file.doc.clone(),
        |file, doc| file.doc = doc,
        move || *sk.busy.peek(),
        move |base, theirs| take_in(sk, base, theirs),
        status_out,
    );
    let mut fitted = use_signal(|| false);
    // The box around what's drawn, worked out once per change, not per
    // frame of panning.
    let drawn = use_memo(move || sk.doc.read().bounds());

    let view = (sk.view)();
    let (_, _, width, height) = (sk.frame)();
    let paper = sk.doc.read().paper;
    let tool = if (sk.pan_held)() { Tool::Hand } else { (sk.tool)() };
    let panning = matches!(*sk.gesture.read(), Some(Gesture::Pan { .. } | Gesture::Pinch { .. }));
    // Wandered off: nothing drawn is on screen.
    let lost = sk.gesture.read().is_none() && wandered_off(drawn(), view, (sk.frame)());
    let cursor = match (can_edit, tool, panning) {
        (_, _, true) => "sk-grabbing",
        (false, _, _) | (_, Tool::Hand, _) => "sk-grab",
        (true, Tool::Eraser, _) => "sk-erasing",
        (true, _, _) => "sk-drawing",
    };
    let pattern = format!("sk-paper-{}", sketch.simple());
    let transform = format!("scale({}) translate({} {})", view.zoom, -view.x, -view.y);
    let (vw, vh) = (width / view.zoom, height / view.zoom);

    rsx! {
        div { class: "sk-editor",
            div {
                id: stage_id(sketch),
                class: "sk-stage {cursor}",
                tabindex: "0",
                onkeydown: move |event| sk.key(event),
                onkeyup: move |event| {
                    // Still held if another of them is.
                    let modifiers = event.modifiers();
                    let still = modifiers.shift() || modifiers.ctrl() || modifiers.meta();
                    let let_go = matches!(event.key(), Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Meta))
                        || event.key() == Key::Character(" ".into());
                    if let_go && !still {
                        sk.set_pan_held(false);
                    }
                },
                onblur: move |_| sk.set_pan_held(false),
                onmounted: move |event| async move {
                    let data = event.data();
                    let mut stage = sk.stage;
                    stage.set(Some(data.clone()));
                    if let Ok(rect) = data.get_client_rect().await {
                        let mut frame = sk.frame;
                        frame.set((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));
                        if !*fitted.peek() {
                            fitted.set(true);
                            sk.fit();
                        }
                    }
                },
                onresize: move |_| sk.measure(),
                onwheel: move |event| {
                    event.prevent_default();
                    let delta = event.delta().strip_units();
                    let modifiers = event.modifiers();
                    let view = *sk.view.peek();
                    if modifiers.ctrl() || modifiers.meta() {
                        let client = event.client_coordinates();
                        let zoom = view.zoom * (-delta.y.clamp(-60.0, 60.0) * 0.004).exp();
                        sk.zoom_at(zoom, (client.x, client.y));
                    } else {
                        let (dx, dy) = if modifiers.shift() && delta.x == 0.0 { (delta.y, 0.0) } else { (delta.x, delta.y) };
                        sk.set_view(View { x: view.x + dx / view.zoom, y: view.y + dy / view.zoom, ..view });
                    }
                },
                svg {
                    id: canvas_id(sketch),
                    class: "sk-canvas",
                    onpointerdown: move |event| sk.press(event),
                    onpointermove: move |event| sk.drag(event),
                    onpointerup: move |event| sk.release(event),
                    onpointercancel: move |event| sk.cancel(event),
                    oncontextmenu: move |event| event.prevent_default(),
                    PaperPattern { id: pattern.clone(), paper }
                    g { transform,
                        if paper != Paper::Blank {
                            rect {
                                class: "sk-paper",
                                x: "{view.x}",
                                y: "{view.y}",
                                width: "{vw.max(0.0)}",
                                height: "{vh.max(0.0)}",
                                fill: "url(#{pattern})",
                            }
                        }
                        Strokes { doc: sk.doc }
                        LiveStroke { sk }
                    }
                }
                if lost {
                    BackToContent {
                        title: "Show the whole sketch (Ctrl+0)",
                        onclick: move |_| {
                            sk.fit();
                            focus(sk.uid);
                        },
                    }
                }
            }
            if can_edit {
                Toolbar { sk }
            }
            ZoomBar { sk, zoom: view.zoom }
        }
    }
}

/// Takes in others' changes (`theirs`, made since `base`), keeping what's
/// not yet written here on top, and the undo steps working on top of
/// theirs.
fn take_in(sk: Sk, base: &SketchDoc, theirs: &SketchDoc) {
    let mine = sk.doc.peek().clone();
    let merged = SketchDoc::merge(base, &mine, theirs);
    let (mut doc, mut undo, mut redo) = (sk.doc, sk.undo, sk.redo);
    for stack in [&mut undo, &mut redo] {
        let rebased: Vec<SketchDoc> = stack.peek().iter().map(|step| SketchDoc::merge(base, step, theirs)).collect();
        stack.set(rebased);
    }
    if *doc.peek() != merged {
        doc.set(merged);
    }
}

/// The stroke being drawn, a component of its own so drawing it redraws
/// nothing else.
#[component]
fn LiveStroke(sk: Sk) -> Element {
    let live = sk.live.read();
    if live.is_empty() {
        return rsx! {};
    }
    let Some(Gesture::Draw { tool, .. }) = *sk.gesture.peek() else { return rsx! {} };
    let Some(ink) = tool.ink() else { return rsx! {} };
    let d = path_d(live.iter().copied());
    let color = sk.color_of(tool).read().clone();
    let width = *sk.width_of(tool).read();
    rsx! {
        g { class: if ink == sketch::Tool::Highlighter { "sk-markers" } else { "" },
            path { class: tool_class(ink), d, stroke: "{color}", stroke_width: "{width}" }
        }
    }
}

/// The tools, colors, width, paper, and undo: a bar along the top.
#[component]
fn Toolbar(sk: Sk) -> Element {
    let current = (sk.tool)();
    let mut tool = sk.tool;
    let marker = current == Tool::Highlighter;
    let draws = current.ink().is_some();
    let colors = if marker { MARKERS } else { INKS };
    let mut color = sk.color_of(current);
    let chosen = color();
    let custom = !colors.iter().any(|(preset, _)| *preset == chosen);
    let mut width = sk.width_of(current);
    let (min, max, _) = if marker { MARKER_WIDTHS } else { PEN_WIDTHS };
    let now = width();
    // The preview dot: about as big as the line, kept to the bar.
    let dot = now.clamp(2.0, 22.0);
    let paper = sk.doc.read().paper;
    let can_undo = !sk.undo.read().is_empty();
    let can_redo = !sk.redo.read().is_empty();
    let empty = sk.doc.read().strokes.is_empty();
    let uid = sk.uid.simple();
    rsx! {
        div { class: "sk-toolbar", role: "toolbar", "aria-label": "Drawing tools",
            onpointerdown: move |event| event.stop_propagation(),
            div { class: "sk-group",
                for each in Tool::ALL {
                    IconButton {
                        key: "{each:?}",
                        label: each.label(),
                        icon: each.icon(),
                        size: 18,
                        class: if each == current { "sk-tool sk-tool-on" } else { "sk-tool" },
                        "aria-pressed": each == current,
                        onclick: move |_| tool.set(each),
                    }
                }
            }
            if draws {
                span { class: "sk-gap" }
                div { class: "sk-group",
                    for (preset, name) in colors.iter().copied() {
                        button {
                            key: "{preset}",
                            r#type: "button",
                            class: if preset == chosen { "sk-swatch sk-swatch-on" } else { "sk-swatch" },
                            title: name,
                            "aria-label": name,
                            "aria-pressed": "{preset == chosen}",
                            style: "--swatch: {preset}",
                            onclick: move |_| color.set(preset.to_owned()),
                        }
                    }
                    Dropdown {
                        id: format!("sk-color-{uid}"),
                        class: if custom { "sk-swatch sk-swatch-wheel sk-swatch-on".to_owned() } else { "sk-swatch sk-swatch-wheel".to_owned() },
                        label: "Any color".to_owned(),
                        trigger: rsx! {
                            span { class: "sk-swatch-custom", style: if custom { format!("background: {chosen}") } else { String::new() } }
                        },
                        ColorWheel {
                            id: format!("sk-wheel-{uid}"),
                            color: chosen.clone(),
                            onchange: move |next: String| color.set(next),
                        }
                    }
                }
                span { class: "sk-gap" }
                label { class: "sk-width", title: "Width",
                    span { class: "sk-width-dot", style: "--dot: {dot}px; --ink: {chosen}" }
                    input {
                        r#type: "range",
                        min: "{min}",
                        max: "{max}",
                        step: "0.5",
                        value: "{now}",
                        "aria-label": "Width",
                        oninput: move |event| {
                            if let Ok(next) = event.value().parse::<f64>() {
                                width.set(next.clamp(min, max));
                            }
                        },
                    }
                }
            }
            span { class: "sk-gap" }
            div { class: "sk-group",
                IconButton {
                    label: "Undo (Ctrl+Z)",
                    icon: icon::UNDO,
                    size: 18,
                    class: "sk-tool",
                    disabled: !can_undo,
                    onclick: move |_| sk.undo(),
                }
                IconButton {
                    label: "Redo (Ctrl+Shift+Z)",
                    icon: icon::REDO,
                    size: 18,
                    class: "sk-tool",
                    disabled: !can_redo,
                    onclick: move |_| sk.redo(),
                }
                IconButton {
                    label: "Clear the page",
                    icon: icon::TRASH,
                    size: 18,
                    class: "sk-tool",
                    disabled: empty,
                    onclick: move |_| sk.change(|doc| doc.strokes.clear()),
                }
            }
            span { class: "sk-gap" }
            Dropdown {
                id: format!("sk-paper-{uid}"),
                class: "sk-paper-pick",
                label: "Paper".to_owned(),
                align_end: true,
                trigger: rsx! {
                    span { "{paper.label()}" }
                    Icon { paths: icon::CHEVRON_DOWN, size: 14 }
                },
                for each in Paper::ALL {
                    DropdownItem {
                        key: "{each.slug()}",
                        selected: each == paper,
                        onclick: move |_| sk.change(|doc| doc.paper = each),
                        label: each.label(),
                    }
                }
            }
        }
    }
}

/// Zooming: out, how far, in, and back to the whole sketch.
#[component]
fn ZoomBar(sk: Sk, zoom: f64) -> Element {
    let percent = (zoom * 100.0).round();
    rsx! {
        div { class: "sk-zoombar", onpointerdown: move |event| event.stop_propagation(),
            IconButton { label: "Zoom out", icon: icon::MINUS, size: 16, class: "sk-tool", onclick: move |_| sk.zoom_by(0.8) }
            button {
                r#type: "button",
                class: "sk-zoom",
                title: "Show the whole sketch",
                onclick: move |_| sk.fit(),
                "{percent}%"
            }
            IconButton { label: "Zoom in", icon: icon::PLUS, size: 16, class: "sk-tool", onclick: move |_| sk.zoom_by(1.25) }
        }
    }
}
