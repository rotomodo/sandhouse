//! Diagram spaces: boxes and arrows, drawn together, draw.io style.
//!
//! - `/boards/<id>/s/<space>` (`DiagramSpace`, here): the space's diagrams,
//!   each as a card with a thumbnail of it, and the editor's ⋯ menu
//!   (`DocMenu`) on hovering or right-clicking it.
//! - `/boards/<id>/diagrams/<diagram>` (`DiagramPage`, here): one, in the
//!   editor (`editor/`), which keeps it on the device as it goes
//!   (`device_docs`) and takes in what others draw at the same time.
//!
//! Drawing is `canvas.rs`, shared by the editor and the thumbnails.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    doc_space::{
        DocCard, DocMenu, DocPageMissing, DocTitle, DocTrashed, ErrorBanner, NewButton, SpaceHead, back_to_space,
        create_doc, rename_doc, use_space_docs,
    },
    folders::FolderBar,
    page::SpaceCrumb,
    pages_space::when_edited,
    use_board,
};
use crate::{
    Route,
    components::{
        DropdownAction, EmptyState, ErrorLine, Loading, Mutation, SaveStatusBadge, TitleField, ago, download, icon,
        use_mutation,
    },
    device_docs::{DeviceDocs, DocHere, SaveLine, use_device_doc, use_device_docs, use_doc_meta},
    keyed,
};
use models::{
    board::Permission,
    diagram::{DIAGRAM, DiagramFile, MAX_TITLE, to_drawio},
    space::Space,
    space_doc::Kind,
    sync::DocMeta,
};

mod canvas;
mod editor;
mod icons;

pub(crate) use canvas::DiagramThumb;
use editor::DiagramEditor;
pub(crate) use editor::{DiagramCanvas, DiagramState, use_diagram_state};

/// What a diagram's ⋯ says it holds.
const MENU_LABEL: &str = "Rename, duplicate and more";

/// `/boards/<id>/s/<space>` for a diagram space: its diagrams, in
/// `folder` if one's open.
#[component]
pub fn DiagramSpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menus.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    // As they are on this device.
    let docs = use_device_docs();
    let diagrams = use_space_docs(space_id, &DIAGRAM, folder);

    let add = move |_: MouseEvent| {
        let file = DiagramFile { title: "Untitled diagram".into(), ..DiagramFile::default() };
        match create_doc(docs, board, space_id, folder, &DIAGRAM, &file) {
            Ok(diagram) => {
                navigator().push(Route::DiagramPage { id: board, diagram });
            }
            Err(err) => adding.fail(format!("Couldn't add a diagram: {err}")),
        }
    };

    let body = if !diagrams.listed {
        rsx! { Loading {} }
    } else if diagrams.empty {
        rsx! {
            EmptyState { icon: icon::DIAGRAM, title: "No diagrams yet",
                action: rsx! {
                    if can_edit {
                        NewButton { label: "New diagram", onclick: add }
                    }
                },
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            div { class: "dg-cards",
                for diagram in diagrams.here {
                    DiagramCard { key: "{diagram.id}", diagram, errors: adding, on_change: move |_| docs.refresh(board) }
                }
            }
        }
    };

    rsx! {
        SpaceHead { space: space.clone(), errors: adding,
            actions: rsx! {
                if can_edit {
                    NewButton { label: "New diagram", onclick: add }
                }
            },
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A diagram in the space's list, with its ⋯ (`DocMenu`) in the corner on
/// hovering it, and on right-clicking it. Renaming it there turns its title
/// into a box to type in; trashing it reloads the list (`on_change`). What
/// goes wrong goes to `errors`.
#[component]
fn DiagramCard(diagram: DocMeta, errors: Mutation, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = diagram.id;
    let mut renaming = use_signal(|| false);
    // Its drawing, for the thumbnail.
    let file = use_device_doc::<DiagramFile>(board, id);
    let title = diagram.title.clone();
    let edited = when_edited(&ago(diagram.updated_at));
    let by = diagram.updated_by.and_then(|user| ctx.member_name(user));
    rsx! {
        DocCard {
            doc: id,
            route: Route::DiagramPage { id: board, diagram: id },
            class: "card dg-card",
            renaming: renaming(),
            inside: rsx! {
                div { class: "dg-card-thumb",
                    if let Some(file) = file {
                        DiagramThumb { doc: file.doc }
                    }
                }
                div { class: "dg-card-text",
                    if renaming() {
                        TitleField {
                            title: title.clone(),
                            label: "Diagram title",
                            max: MAX_TITLE,
                            on_done: move |next: Option<String>| {
                                renaming.set(false);
                                if let Some(next) = next {
                                    rename_doc(docs, board, id, next, errors);
                                }
                            },
                        }
                    } else {
                        span { class: "dg-card-title", "{title}" }
                    }
                    span { class: "dg-card-meta",
                        "Edited {edited}"
                        if let Some(by) = by { " by {by}" }
                    }
                }
            },
            menu: rsx! {
                DocMenu {
                    doc: id,
                    space: diagram.space,
                    parent: diagram.parent,
                    title: title.clone(),
                    route: Route::DiagramPage { id: board, diagram: id },
                    place: "card",
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::DiagramPage { id: board, diagram: copy });
                    },
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            },
        }
    }
}

/// Downloads the diagram as `format`, failing into `menu`. A picture is
/// what's drawn on the editor's canvas; a draw.io file is what's saved.
fn export(docs: DeviceDocs, board: Uuid, diagram: Uuid, title: &str, format: Export, menu: Mutation) {
    let name = file_name(title, format.extension());
    let saved = docs.peek_value::<DiagramFile>(board, diagram);
    spawn(async move {
        let done = match format {
            Export::Drawio => match saved {
                Some(found) => download::save_text(&name, "application/xml", to_drawio(&found.doc, &found.title)).await,
                None => Err("Couldn't get the diagram".to_owned()),
            },
            Export::Svg | Export::Png => {
                let script = document::eval(EXPORT_JS);
                let made = match script.send((editor::canvas_id(diagram), format == Export::Png)) {
                    Ok(()) => script.join::<Option<String>>().await.ok().flatten(),
                    Err(_) => None,
                };
                match made {
                    None => Err("Couldn't make the picture; try again".to_owned()),
                    Some(png) if format == Export::Png => download::save_base64(&name, "image/png", png).await,
                    Some(svg) => download::save_text(&name, "image/svg+xml", svg).await,
                }
            }
        };
        if let Err(err) = done {
            menu.fail(err);
        }
    });
}

/// `/boards/<id>/diagrams/<diagram>`: a diagram, to draw on.
#[component]
pub fn DiagramPage(id: Uuid, diagram: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let docs = use_device_docs();
    let here = use_doc_meta(id, diagram);
    let status = use_signal(SaveLine::default);
    // The ⋯ menu's duplicate, and the rest; they fail into the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);

    let found = match here {
        DocHere::Here(found) if found.kind == DIAGRAM.name() => found,
        here => {
            let gone = !matches!(here, DocHere::Waiting);
            return rsx! { DocPageMissing { heading: "Diagram", noun: "diagram", icon: icon::DIAGRAM, gone } };
        }
    };
    let can_edit = ctx.can_change(&found);
    let can_delete = ctx.can_bin(&found);
    let title = found.title.clone();
    let space_id = found.space;
    // Downloads save what's drawn on the canvas, so only here.
    let downloads = rsx! {
        for to in Export::ALL {
            DropdownAction {
                key: "{to.extension()}",
                icon: icon::DOWNLOAD,
                label: to.label(),
                onclick: {
                    let title = title.clone();
                    move |_| export(docs, id, diagram, &title, to, menu)
                },
            }
        }
    };

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SaveStatusBadge { line: status(), class: "dg-status" }
                DocMenu {
                    doc: diagram,
                    space: space_id,
                    title: title.clone(),
                    route: Route::DiagramPage { id, diagram },
                    place: "head",
                    trashed: found.trashed_at.is_some(),
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::DiagramPage { id, diagram: copy });
                    },
                    extra: downloads,
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| back_to_space(ctx, space_id),
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            DocTitle {
                title: title.clone(),
                label: "Diagram title",
                max: MAX_TITLE,
                can_edit,
                renaming,
                on_rename: move |next| rename_doc(docs, id, diagram, next, menu),
            }
        }
        if let Some(at) = found.trashed_at {
            DocTrashed { board: id, doc: diagram, at, can_delete, noun: "diagram", delete_prompt: "Delete it for good?" }
        }
        ErrorBanner { mutation: menu }
        // Keyed by whether it can be changed too, so the editor starts over
        // once it's out of the trash.
        {keyed(rsx! { DiagramEditor { key: "{diagram}-{can_edit}", board: id, diagram, can_edit, status_out: status } })}
    }
}

/// What a diagram downloads as.
#[derive(Clone, Copy, PartialEq)]
enum Export {
    Png,
    Svg,
    Drawio,
}

impl Export {
    /// In the order the ⋯ offers them.
    const ALL: [Export; 3] = [Export::Png, Export::Svg, Export::Drawio];

    fn extension(self) -> &'static str {
        match self {
            Export::Png => "png",
            Export::Svg => "svg",
            Export::Drawio => "drawio",
        }
    }

    /// Its line in the ⋯.
    fn label(self) -> &'static str {
        match self {
            Export::Png => "Download as PNG",
            Export::Svg => "Download as SVG",
            Export::Drawio => "Download for draw.io",
        }
    }
}

/// A script that answers with what's on the canvas (whose id it's sent,
/// with whether it's wanted as a PNG) as an SVG file, or a PNG's base64:
/// without handles, fitted to the drawing, with the theme's colors written
/// in so it looks the same anywhere. `null` if the canvas isn't there.
///
/// Text in the editor is HTML (Markdown, wrapped in `foreignObject`), which
/// other programs don't draw and a PNG can't hold; so it's drawn again in
/// SVG where it sits on screen (`drawBox`): its words in runs as wrapped,
/// its shading and rules, KaTeX's drawings, with KaTeX's fonts written in
/// for its equations. Pictures are written in, as other programs can't
/// fetch them from here.
const EXPORT_JS: &str = r#"
const [canvas, png] = await dioxus.recv();
const live = document.getElementById(canvas);
if (!live) return null;
const NS = 'http://www.w3.org/2000/svg';
const probe = document.createElement('span');
live.parentElement.appendChild(probe);
const resolve = (v) => { probe.style.color = v; return getComputedStyle(probe).color; };
const bg = resolve('var(--bg)');
const layer = resolve('var(--layer)');

// Each text box (Markdown, as HTML: canvas.rs RichText) drawn again in SVG
// where it sits on screen, in the coordinates of what holds it: its words
// in runs of one style (each text node's, cut where it wraps), what's
// shaded or ruled (code, quotes, tables, an equation's fraction bars) as
// rectangles, KaTeX's own drawings (roots, tall brackets) as they are, and
// list bullets and checkboxes. Not the MathML KaTeX keeps out of sight
// beside what it draws.
const visible = (c) => c && c !== 'transparent' && !/rgba\([^)]*,\s*0\)$/.test(c);
const families = new Set();
const drawBox = (box) => {
  const g = document.createElementNS(NS, 'g');
  const m = box.parentNode.getScreenCTM().inverse();
  const s = Math.hypot(m.a, m.b);
  // A screen rectangle, in the box's coordinates.
  const local = (r) => {
    const c = new DOMPoint(r.left + r.width / 2, r.top + r.height / 2).matrixTransform(m);
    return { x: c.x - (r.width * s) / 2, y: c.y - (r.height * s) / 2, w: r.width * s, h: r.height * s };
  };
  const add = (tag, attrs) => {
    const el = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) if (v != null) el.setAttribute(k, v);
    g.appendChild(el);
    return el;
  };
  const rect = (r, fill, radius) => {
    const l = local(r);
    if (l.w > 0 && l.h > 0) add('rect', { x: l.x, y: l.y, width: l.w, height: l.h, rx: radius || null, fill });
  };
  // What the box shows: past its edges it's cut off.
  const shown = (box.querySelector('.dg-text') || box).getBoundingClientRect();
  const inside = (r) => {
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    return x >= shown.left - 1 && x <= shown.right + 1 && y >= shown.top - 1 && y <= shown.bottom + 1;
  };
  // KaTeX's MathML, kept out of sight beside what it draws (placed
  // absolutely, clipped to a pixel), but in WebKit (diagrams.css).
  const hidden = (el) => {
    const mathml = el.closest('.katex-mathml');
    return !!mathml && getComputedStyle(mathml).position === 'absolute';
  };
  const all = [...box.querySelectorAll('*')].filter((el) => !hidden(el));

  // Shading, then rules and borders.
  for (const el of all) {
    if (el instanceof SVGElement && el.tagName.toLowerCase() !== 'svg') continue;
    const st = getComputedStyle(el);
    if (st.visibility === 'hidden' || st.display === 'none') continue;
    const rects = [...el.getClientRects()].filter(inside);
    if (visible(st.backgroundColor) && !el.classList.contains('dg-text')) {
      for (const r of rects) rect(r, st.backgroundColor, parseFloat(st.borderTopLeftRadius) || 0);
    }
    for (const side of ['Top', 'Right', 'Bottom', 'Left']) {
      const width = parseFloat(st[`border${side}Width`]);
      if (!width || st[`border${side}Style`] === 'none' || !visible(st[`border${side}Color`])) continue;
      for (const r of rects) {
        const edge = {
          Top: { left: r.left, top: r.top, width: r.width, height: width },
          Bottom: { left: r.left, top: r.bottom - width, width: r.width, height: width },
          Left: { left: r.left, top: r.top, width, height: r.height },
          Right: { left: r.right - width, top: r.top, width, height: r.height },
        }[side];
        rect(edge, st[`border${side}Color`]);
      }
    }
  }

  // KaTeX's drawings, in a window the size of what shows of them (they
  // run on, cut off by what holds them).
  for (const drawing of box.querySelectorAll('svg')) {
    if (hidden(drawing)) continue;
    const r = drawing.getBoundingClientRect();
    let clip = r;
    for (let up = drawing.parentElement; up && up !== box; up = up.parentElement) {
      if (getComputedStyle(up).overflow !== 'visible') {
        const u = up.getBoundingClientRect();
        const left = Math.max(clip.left, u.left), top = Math.max(clip.top, u.top);
        clip = { left, top, width: Math.min(clip.right ?? clip.left + clip.width, u.right) - left, height: Math.min(clip.bottom ?? clip.top + clip.height, u.bottom) - top };
        clip.right = clip.left + clip.width;
        clip.bottom = clip.top + clip.height;
      }
    }
    if (clip.width <= 0 || clip.height <= 0 || !inside(clip)) continue;
    const w = local(clip);
    const frame = add('svg', { x: w.x, y: w.y, width: w.w, height: w.h, overflow: 'hidden', 'data-katex': '' });
    const copy = drawing.cloneNode(true);
    copy.setAttribute('x', (r.left - clip.left) * s);
    copy.setAttribute('y', (r.top - clip.top) * s);
    // Only as wide as shows: what runs on past it would count toward the
    // file's size. KaTeX's drawings are set from their left edge
    // (`xMinYMin`), so they're drawn the same.
    copy.setAttribute('width', (Math.min(r.right, clip.right) - r.left) * s);
    copy.setAttribute('height', (Math.min(r.bottom, clip.bottom) - r.top) * s);
    copy.setAttribute('fill', getComputedStyle(drawing).color);
    frame.appendChild(copy);
  }

  // Pictures, written in further on.
  for (const img of box.querySelectorAll('img')) {
    const r = img.getBoundingClientRect();
    if (!inside(r)) continue;
    const l = local(r);
    add('image', { href: img.currentSrc || img.src, x: l.x, y: l.y, width: l.w, height: l.h, preserveAspectRatio: 'xMidYMid meet' });
  }

  // Bullets and numbers, before each item's first line; ticked boxes.
  for (const li of box.querySelectorAll('li')) {
    const st = getComputedStyle(li);
    const first = li.getClientRects()[0];
    if (!first || st.listStyleType === 'none' || !inside(first)) continue;
    const list = li.parentElement;
    const ordered = list.tagName === 'OL';
    const index = [...list.children].indexOf(li) + (parseInt(list.getAttribute('start'), 10) || 1);
    const size = parseFloat(st.fontSize);
    const line = parseFloat(st.lineHeight) || size * 1.3;
    const at = new DOMPoint(first.left - size * 0.35, first.top + line / 2).matrixTransform(m);
    const t = add('text', { x: at.x, y: at.y, 'text-anchor': 'end', 'dominant-baseline': 'central', fill: st.color, 'font-size': st.fontSize, 'font-family': `${st.fontFamily}, system-ui, sans-serif` });
    t.textContent = ordered ? `${index}.` : (list.closest('li') ? '◦' : '•');
  }
  for (const input of box.querySelectorAll('input[type="checkbox"]')) {
    const r = input.getBoundingClientRect();
    if (!inside(r)) continue;
    const l = local(r);
    const color = getComputedStyle(input).color;
    add('rect', { x: l.x, y: l.y, width: l.w, height: l.h, rx: l.w * 0.2, fill: 'none', stroke: color, 'stroke-width': l.w * 0.1 });
    if (input.checked) {
      add('path', { d: `M${l.x + l.w * 0.22} ${l.y + l.h * 0.52}l${l.w * 0.2} ${l.h * 0.2} ${l.w * 0.36}-${l.h * 0.44}`, fill: 'none', stroke: color, 'stroke-width': l.w * 0.12, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
    }
  }

  // The words.
  const walker = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const el = node.parentElement;
    if (!el || hidden(el) || !node.data.trim()) continue;
    const st = getComputedStyle(el);
    if (st.visibility === 'hidden') continue;
    const runs = [];
    let run = null;
    for (let i = 0; i < node.data.length; ) {
      const ch = String.fromCodePoint(node.data.codePointAt(i));
      range.setStart(node, i);
      range.setEnd(node, i + ch.length);
      i += ch.length;
      const r = [...range.getClientRects()].find((r) => r.width > 0 || r.height > 0);
      if (!r || !inside(r)) { run = null; continue; }
      // A run starts with ink: spaces the browser collapsed (a line
      // break in the HTML) still have a place, at the line's start.
      if (!run && !ch.trim()) continue;
      const mid = r.top + r.height / 2;
      if (!run || Math.abs(mid - run.mid) > r.height / 2 || r.left < run.right - 1) {
        run = { text: '', mid, left: r.left, right: r.right, inked: r.left, top: r.top, bottom: r.bottom };
        runs.push(run);
      }
      run.text += ch;
      if (ch.trim()) run.inked = r.right;
      run.right = Math.max(run.right, r.right);
      run.top = Math.min(run.top, r.top);
      run.bottom = Math.max(run.bottom, r.bottom);
    }
    const family = st.fontFamily;
    for (const f of family.split(',')) families.add(`${f.trim().replace(/["']/g, '')}|${st.fontWeight}|${st.fontStyle}`);
    const decoration = [st.textDecorationLine].filter((d) => d && d !== 'none').join(' ') || null;
    const kept = st.whiteSpace.startsWith('pre') || st.whiteSpace === 'break-spaces';
    for (const r of runs) {
      const text = (kept ? r.text : r.text.replace(/\s+/g, ' ')).replace(/\s+$/, '');
      if (!text.trim()) continue;
      const l = local({ left: r.left, top: r.top, width: r.inked - r.left, height: r.bottom - r.top });
      const t = add('text', {
        x: l.x,
        y: l.y + l.h / 2,
        'dominant-baseline': 'central',
        fill: st.color,
        'font-size': st.fontSize,
        'font-weight': st.fontWeight,
        'font-style': st.fontStyle === 'normal' ? null : st.fontStyle,
        'font-family': `${family}, system-ui, sans-serif`,
        'text-decoration': decoration,
        textLength: text.length > 1 && l.w > 0 ? l.w : null,
        lengthAdjust: 'spacingAndGlyphs',
        'xml:space': 'preserve',
      });
      t.textContent = text;
    }
  }
  return g;
};

// KaTeX's fonts (only the faces drawn with), written in, so its equations
// set the same anywhere: they're the page's, which a file doesn't have.
const fontFaces = async () => {
  const wanted = [];
  for (const sheet of document.styleSheets) {
    let rules;
    try { rules = sheet.cssRules; } catch (_) { continue; }
    for (const rule of rules) {
      if (!(rule instanceof CSSFontFaceRule)) continue;
      const family = rule.style.getPropertyValue('font-family').replace(/["']/g, '').trim();
      if (!family.startsWith('KaTeX_')) continue;
      const weight = rule.style.getPropertyValue('font-weight') || 'normal';
      const style = rule.style.getPropertyValue('font-style') || 'normal';
      const w = weight === 'bold' ? '700' : weight === 'normal' ? '400' : weight;
      const used = [...families].some((u) => {
        const [f, uw, us] = u.split('|');
        return f === family && (parseInt(uw, 10) >= 600) === (parseInt(w, 10) >= 600) && (us === 'normal') === (style === 'normal');
      });
      const src = /url\(["']?([^"')]+)["']?\)/.exec(rule.style.getPropertyValue('src'));
      if (used && src) wanted.push({ family, weight, style, url: new URL(src[1], sheet.href || location.href).href });
    }
  }
  const faces = await Promise.all(wanted.map(async (face) => {
    try {
      const blob = await (await fetch(face.url)).blob();
      const data = await new Promise((ok, fail) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = fail; r.readAsDataURL(blob); });
      return `@font-face{font-family:${face.family};font-weight:${face.weight};font-style:${face.style};src:url(${data}) format("woff2");}`;
    } catch (_) {
      return '';
    }
  }));
  return faces.join('');
};

const svg = live.cloneNode(true);
svg.querySelectorAll('.dg-selection,.dg-handle,.dg-quick,.dg-target,.dg-preview,.dg-marquee,.dg-rotate-stem,.dg-guide,.dg-anchor,.dg-mark,.dg-group-box,.dg-chrome').forEach(n => n.remove());
const liveBoxes = [...live.querySelectorAll('foreignObject')];
const copyBoxes = [...svg.querySelectorAll('foreignObject')];
// Measured as other browsers draw them, in WebKit too (diagrams.css): put
// back before anything's drawn again.
const root = document.documentElement;
const webkit = root.hasAttribute('data-webkit');
root.removeAttribute('data-webkit');
try {
  liveBoxes.forEach((box, i) => copyBoxes[i]?.replaceWith(drawBox(box)));
} finally {
  if (webkit) root.setAttribute('data-webkit', '');
}
const faces = await fontFaces();
if (faces) {
  const style = document.createElementNS(NS, 'style');
  style.textContent = faces;
  svg.insertBefore(style, svg.firstChild);
}

// Pictures, written in.
for (const img of svg.querySelectorAll('image')) {
  const href = img.getAttribute('href');
  if (!href || href.startsWith('data:')) continue;
  try {
    const blob = await (await fetch(href, { credentials: 'same-origin' })).blob();
    const data = await new Promise((ok, fail) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = fail; r.readAsDataURL(blob); });
    img.setAttribute('href', data);
  } catch (_) {
    img.remove();
  }
}

const g = svg.querySelector(':scope > g');
g.removeAttribute('transform');
svg.removeAttribute('id');
svg.removeAttribute('class');
svg.setAttribute('xmlns', NS);
svg.style.cssText = 'position:absolute;left:-99999px;top:0;visibility:hidden';
document.body.appendChild(svg);
// Measured without KaTeX's drawings, which `getBBox` takes whole, cut off
// or not (they're inside their text's box anyway).
const drawings = [...svg.querySelectorAll('svg[data-katex]')];
drawings.forEach((d) => d.setAttribute('display', 'none'));
const box = g.getBBox();
drawings.forEach((d) => { d.removeAttribute('display'); d.removeAttribute('data-katex'); });
svg.remove();
svg.style.cssText = '';
const pad = 20;
const width = Math.ceil(box.width + 2 * pad), height = Math.ceil(box.height + 2 * pad);
svg.setAttribute('viewBox', `${box.x - pad} ${box.y - pad} ${box.width + 2 * pad} ${box.height + 2 * pad}`);
svg.setAttribute('width', width);
svg.setAttribute('height', height);
let text = new XMLSerializer().serializeToString(svg);
const names = new Set([...text.matchAll(/var\((--[\w-]+)\)/g)].map(m => m[1]));
for (const n of names) text = text.split(`var(${n})`).join(resolve(`var(${n})`));
text = text.replace(/color-mix\([^;"]*\)\)?/g, (m) => resolve(m));
probe.remove();
if (!png) return text;

const scale = Math.min(2, 8000 / Math.max(width, height));
const image = new Image();
const url = URL.createObjectURL(new Blob([text], { type: 'image/svg+xml' }));
try {
  await new Promise((ok, fail) => { image.onload = ok; image.onerror = fail; image.src = url; });
} catch (_) {
  URL.revokeObjectURL(url);
  return null;
}
const out = document.createElement('canvas');
out.width = Math.ceil(width * scale);
out.height = Math.ceil(height * scale);
const ctx = out.getContext('2d');
ctx.fillStyle = bg;
ctx.fillRect(0, 0, out.width, out.height);
ctx.drawImage(image, 0, 0, out.width, out.height);
URL.revokeObjectURL(url);
return out.toDataURL('image/png').split(',')[1];
"#;

/// The file's name: the diagram's title, kept to what names can hold.
fn file_name(title: &str, extension: &str) -> String {
    let name: String =
        title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let name = name.trim();
    format!("{}.{extension}", if name.is_empty() { "Diagram" } else { name })
}
