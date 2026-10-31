// The LaTeX space's PDF preview: pdf.js pages stacked in a scroller, with
// lazy canvas rendering, a text layer (select / copy) and link areas.
// Bundled to crates/ui/assets/latex/pdf.js; the Dioxus UI imports it and
// drives it through the handle `mountPdf` returns (see README.md).

import {
  GlobalWorkerOptions,
  PDFWorker,
  PixelsPerInch,
  RenderingCancelledException,
  TextLayer,
  getDocument,
} from "pdfjs-dist";

const GAP = 12; // px between pages, and around them
const MIN_ZOOM = 0.25;
const MAX_ZOOM = 5;
const ZOOM_STEPS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5];
// Canvas size cap (pixels), under the browsers' limits (iOS: 16.7M).
const MAX_CANVAS_PIXELS = 16_000_000;

const CSS = `
.sh-pdf {
  position: relative; width: 100%; height: 100%; overflow: auto;
  background: var(--layer); scrollbar-gutter: stable; outline: none;
}
.sh-pdf-pages {
  position: relative; display: flex; flex-direction: column; align-items: center;
  gap: ${GAP}px; padding: ${GAP}px; min-width: min-content; box-sizing: border-box;
}
.sh-pdf-pages.sh-pdf-staging { position: absolute; top: 0; left: 0; right: 0; visibility: hidden; pointer-events: none; }
.sh-pdf-page {
  position: relative; flex: none; background: #fff; overflow: hidden;
  box-shadow: 0 0 0 1px var(--border), 0 1px 3px 0 var(--shadow-tint, rgb(0 0 0 / 0.08)), 0 2px 8px -2px var(--shadow-tint, rgb(0 0 0 / 0.08));
  --scale-round-x: 1px; --scale-round-y: 1px; --user-unit: 1;
}
.sh-pdf-page > canvas { position: absolute; inset: 0; width: 100%; height: 100%; display: block; }
.sh-pdf-links { position: absolute; inset: 0; z-index: 3; pointer-events: none; }
.sh-pdf-links > a { position: absolute; pointer-events: auto; cursor: pointer; border-radius: 2px; }
.sh-pdf-links > a:hover { background: color-mix(in oklch, var(--accent) 12%, transparent); }

/* pdf.js's text layer (from pdfjs-dist/web/pdf_viewer.css, trimmed). */
.sh-pdf .textLayer {
  color-scheme: only light; position: absolute; text-align: initial; inset: 0; overflow: clip;
  opacity: 1; line-height: 1; letter-spacing: normal; word-spacing: normal;
  -webkit-text-size-adjust: none; text-size-adjust: none; forced-color-adjust: none;
  transform-origin: 0 0; caret-color: CanvasText; z-index: 2;
  --min-font-size: 1;
  --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size));
  --min-font-size-inv: calc(1 / var(--min-font-size));
}
.sh-pdf .textLayer :is(span, br) {
  color: transparent; position: absolute; white-space: pre; cursor: text;
  transform-origin: 0% 0%; -webkit-user-select: text; user-select: text;
}
.sh-pdf .textLayer > :not(.markedContent),
.sh-pdf .textLayer .markedContent span:not(.markedContent) {
  z-index: 1; --font-height: 0;
  font-size: calc(var(--text-scale-factor) * var(--font-height));
  --scale-x: 1; --rotate: 0deg;
  transform: rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv));
}
.sh-pdf .textLayer .markedContent { display: contents; }
.sh-pdf .textLayer span[role="img"] { -webkit-user-select: none; user-select: none; cursor: default; }
.sh-pdf .textLayer ::selection { background: rgb(0 0 255 / 0.25); background: color-mix(in srgb, AccentColor, transparent 50%); color: transparent; }
.sh-pdf .textLayer br::selection { background: transparent; }
.sh-pdf .textLayer .endOfContent {
  display: block; position: absolute; inset: 100% 0 0; z-index: 0; cursor: default;
  -webkit-user-select: none; user-select: none;
}
.sh-pdf .textLayer.selecting .endOfContent { top: 0; }
`;

let styleInjected = false;
function injectStyle() {
  if (styleInjected) return;
  styleInjected = true;
  const style = document.createElement("style");
  style.dataset.shPdf = "";
  style.textContent = CSS;
  document.head.append(style);
}

const CSS_UNITS = PixelsPerInch.PDF_TO_CSS_UNITS; // 96 / 72

// pdf.js 6 closes a document through its loading task.
function closeDoc(doc) {
  doc?.loadingTask?.destroy().catch(() => {});
}

function isCancel(e) {
  return e instanceof RenderingCancelledException || e?.name === "RenderingCancelledException" || e?.name === "AbortException";
}

export function mountPdf(parent, { workerUrl } = {}) {
  if (workerUrl) GlobalWorkerOptions.workerSrc = workerUrl;
  injectStyle();

  const root = document.createElement("div");
  root.className = "sh-pdf";
  root.tabIndex = -1;
  parent.append(root);

  // One worker for every document this viewer loads.
  let worker = null;
  const getWorker = () => (worker ??= new PDFWorker());

  let doc = null; // the PDFDocumentProxy on screen
  let pages = []; // per page: { page, w, h (CSS px at scale 1), el, canvas, textEl, scale, task, visible }
  let pagesEl = null;
  let zoom = "fit-width";
  let scale = 1; // CSS px per PDF unit, i.e. the viewport scale
  let generation = 0; // bumped by each load(), to drop stale ones
  let destroyed = false;
  let renderGen = 0; // bumped on zoom changes

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const p = entry.target.__shPage;
        if (!p) continue;
        p.visible = entry.isIntersecting;
        if (p.visible) renderPage(p);
        else releasePage(p);
      }
    },
    { root, rootMargin: "100% 0px" },
  );

  // ------------------------------------------------------------ layout

  function scaleFor(z, list) {
    if (z === "fit-width") {
      const maxW = Math.max(1, ...list.map((p) => p.w));
      const avail = root.clientWidth - 2 * GAP;
      return Math.max(MIN_ZOOM * CSS_UNITS, Math.min(MAX_ZOOM * CSS_UNITS, avail / maxW));
    }
    return z * CSS_UNITS;
  }

  function sizePage(p, s) {
    p.el.style.width = `${Math.floor(p.w * s)}px`;
    p.el.style.height = `${Math.floor(p.h * s)}px`;
    p.el.style.setProperty("--total-scale-factor", String(s * p.userUnit));
  }

  function buildPages(list, s) {
    const el = document.createElement("div");
    el.className = "sh-pdf-pages";
    for (const p of list) {
      p.el = document.createElement("div");
      p.el.className = "sh-pdf-page";
      p.el.dataset.page = String(p.index + 1);
      p.el.__shPage = p;
      sizePage(p, s);
      el.append(p.el);
    }
    return el;
  }

  // Where the reader is: the page at the top of the view and how far down
  // it (0..1), plus the horizontal centre as a fraction of the width.
  function getPlace() {
    if (!pages.length) return null;
    const y = root.scrollTop;
    let best = pages[0];
    for (const p of pages) {
      if (p.el.offsetTop - GAP / 2 <= y) best = p;
      else break;
    }
    const frac = (y - best.el.offsetTop) / Math.max(1, best.el.offsetHeight);
    const x = (root.scrollLeft + root.clientWidth / 2) / Math.max(1, root.scrollWidth);
    return { index: best.index, frac, x, atTop: y <= 0 };
  }

  function placeTop(list, place) {
    const p = list[Math.min(place.index, list.length - 1)];
    if (place.atTop) return 0;
    return p.el.offsetTop + place.frac * p.el.offsetHeight;
  }

  function applyPlace(place) {
    if (!place) return;
    root.scrollTop = placeTop(pages, place);
    root.scrollLeft = place.x * root.scrollWidth - root.clientWidth / 2;
  }

  // ------------------------------------------------------------ rendering

  async function renderPage(p, force = false) {
    if (destroyed || p.destroyed) return;
    if (!force && p.scale === scale && (p.canvas || p.task)) return;
    if (p.task && p.taskScale === scale) return p.taskDone;
    p.task?.cancel();
    const s = scale;
    const viewport = p.page.getViewport({ scale: s });
    let ratio = window.devicePixelRatio || 1;
    const pixels = viewport.width * viewport.height * ratio * ratio;
    if (pixels > MAX_CANVAS_PIXELS) ratio *= Math.sqrt(MAX_CANVAS_PIXELS / pixels);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.floor(viewport.width * ratio));
    canvas.height = Math.max(1, Math.floor(viewport.height * ratio));
    const task = p.page.render({
      canvas,
      viewport,
      transform: ratio !== 1 ? [ratio, 0, 0, ratio, 0, 0] : undefined,
    });
    p.task = task;
    p.taskScale = s;
    p.taskDone = (async () => {
      try {
        await task.promise;
      } catch (e) {
        if (!isCancel(e)) console.warn("pdf: page render failed", e);
        return;
      } finally {
        if (p.task === task) p.task = null;
      }
      if (p.destroyed || destroyed) return;
      if (p.canvas) p.canvas.replaceWith(canvas);
      else p.el.prepend(canvas);
      p.canvas = canvas;
      p.scale = s;
      // The text layer is built once and scales with --total-scale-factor;
      // update() redoes its glyph-width fitting at the new scale.
      if (!p.textEl) buildTextLayer(p, viewport);
      else p.textLayer?.update({ viewport });
      if (!p.linksEl) buildLinks(p).catch((e) => console.warn("pdf: links failed", e));
    })();
    return p.taskDone;
  }

  function releasePage(p) {
    p.task?.cancel();
    p.task = null;
    if (p.canvas) {
      // Free the bitmap now rather than at GC.
      p.canvas.width = p.canvas.height = 0;
      p.canvas.remove();
      p.canvas = null;
    }
    p.scale = 0;
  }

  function buildTextLayer(p, viewport) {
    const textEl = document.createElement("div");
    textEl.className = "textLayer";
    p.textEl = textEl;
    p.el.append(textEl);
    const layer = new TextLayer({
      textContentSource: p.page.streamTextContent({ includeMarkedContent: true, disableNormalization: true }),
      container: textEl,
      viewport,
    });
    p.textLayer = layer;
    layer
      .render()
      .then(() => {
        const end = document.createElement("div");
        end.className = "endOfContent";
        textEl.append(end);
      })
      .catch((e) => {
        if (!isCancel(e)) console.warn("pdf: text layer failed", e);
      });
    // Selecting: let the selection extend to the end of the page, as pdf.js's viewer does.
    textEl.addEventListener("mousedown", () => {
      textEl.classList.add("selecting");
      window.addEventListener("mouseup", () => textEl.classList.remove("selecting"), { once: true });
    });
  }

  async function buildLinks(p) {
    const linksEl = document.createElement("div");
    linksEl.className = "sh-pdf-links";
    p.linksEl = linksEl;
    p.el.append(linksEl);
    let annotations;
    try {
      annotations = await p.page.getAnnotations({ intent: "display" });
    } catch {
      return;
    }
    if (p.destroyed) return;
    const vp = p.page.getViewport({ scale: 1 });
    for (const a of annotations) {
      if (a.subtype !== "Link" || !a.rect) continue;
      const [x1, y1] = vp.convertToViewportPoint(a.rect[0], a.rect[1]);
      const [x2, y2] = vp.convertToViewportPoint(a.rect[2], a.rect[3]);
      const left = Math.min(x1, x2) / vp.width;
      const top = Math.min(y1, y2) / vp.height;
      const width = Math.abs(x2 - x1) / vp.width;
      const height = Math.abs(y2 - y1) / vp.height;
      const link = document.createElement("a");
      Object.assign(link.style, {
        left: `${left * 100}%`,
        top: `${top * 100}%`,
        width: `${width * 100}%`,
        height: `${height * 100}%`,
      });
      if (a.dest) {
        const pdfDoc = p.doc;
        link.href = "#";
        link.title = "Go to destination";
        link.addEventListener("click", (e) => {
          e.preventDefault();
          goToDest(pdfDoc, a.dest);
        });
      } else if (typeof a.url === "string" && /^(https?:|mailto:)/i.test(a.url)) {
        link.href = a.url;
        link.target = "_blank";
        link.rel = "noopener noreferrer";
        link.title = a.url;
      } else {
        continue;
      }
      linksEl.append(link);
    }
  }

  async function goToDest(pdfDoc, dest) {
    try {
      const explicit = typeof dest === "string" ? await pdfDoc.getDestination(dest) : dest;
      if (!Array.isArray(explicit) || pdfDoc !== doc) return;
      const ref = explicit[0];
      const index =
        ref && typeof ref === "object" ? await pdfDoc.getPageIndex(ref) : Number.isInteger(ref) ? ref : null;
      if (index == null || pdfDoc !== doc || !pages[index]) return;
      const p = pages[index];
      // Top of the destination, if it names one (XYZ left top zoom; FitH top; FitBH top).
      const kind = explicit[1]?.name;
      const top = kind === "XYZ" ? explicit[3] : kind === "FitH" || kind === "FitBH" ? explicit[2] : null;
      let frac = 0;
      if (typeof top === "number") {
        const vp = p.page.getViewport({ scale: 1 });
        frac = Math.min(1, Math.max(0, vp.convertToViewportPoint(0, top)[1] / vp.height));
      }
      root.scrollTop = p.el.offsetTop + frac * p.el.offsetHeight - GAP;
    } catch (e) {
      console.warn("pdf: link destination failed", e);
    }
  }

  // ------------------------------------------------------------ zoom / resize

  function rescale(newScale) {
    if (!pages.length) {
      scale = newScale;
      return;
    }
    if (Math.abs(newScale - scale) < 1e-4) return;
    const place = getPlace();
    scale = newScale;
    renderGen++;
    for (const p of pages) sizePage(p, scale);
    applyPlace(place);
    // Old canvases stay, stretched, until the new ones are drawn.
    for (const p of pages) if (p.canvas || p.task) renderPage(p, true);
  }

  function setZoomInternal(z) {
    if (z === "fit-width") zoom = "fit-width";
    else {
      const n = Number(z);
      if (!Number.isFinite(n) || n <= 0) return;
      zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, n));
    }
    rescale(scaleFor(zoom, pages));
  }

  function currentZoom() {
    return zoom === "fit-width" ? scale / CSS_UNITS : zoom;
  }

  let resizeTimer = null;
  let lastWidth = root.clientWidth;
  const resizeObserver = new ResizeObserver(() => {
    if (zoom !== "fit-width") return;
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      if (destroyed || Math.abs(root.clientWidth - lastWidth) < 1) return;
      lastWidth = root.clientWidth;
      rescale(scaleFor(zoom, pages));
    }, 120);
  });
  resizeObserver.observe(root);

  // ------------------------------------------------------------ load

  async function load(data) {
    if (destroyed) return;
    const gen = ++generation;
    const params = { worker: getWorker(), isEvalSupported: false };
    if (typeof data === "string") params.url = data;
    else if (data instanceof Uint8Array) params.data = data.slice(); // pdf.js transfers (detaches) its buffer
    else if (data instanceof ArrayBuffer) params.data = new Uint8Array(data.slice(0));
    else throw new TypeError("load: expected a Uint8Array or a URL string");

    const task = getDocument(params);
    let newDoc;
    try {
      newDoc = await task.promise;
    } catch (e) {
      task.destroy().catch(() => {});
      if (gen !== generation || destroyed) return;
      throw e;
    }
    const stale = () => gen !== generation || destroyed;
    if (stale()) return void closeDoc(newDoc);

    const proxies = await Promise.all(Array.from({ length: newDoc.numPages }, (_, i) => newDoc.getPage(i + 1)));
    if (stale()) return void closeDoc(newDoc);

    const list = proxies.map((page, index) => {
      const vp = page.getViewport({ scale: 1 });
      return {
        page,
        doc: newDoc,
        index,
        w: vp.width,
        h: vp.height,
        userUnit: page.userUnit || 1,
        el: null,
        canvas: null,
        textEl: null,
        linksEl: null,
        task: null,
        scale: 0,
        visible: false,
        destroyed: false,
      };
    });

    const place = doc ? getPlace() : null;
    const newScale = scaleFor(zoom, list);
    const staging = buildPages(list, newScale);
    staging.classList.add("sh-pdf-staging");
    root.append(staging);

    // Draw the pages that will be on screen before showing anything.
    const top = place ? placeTop(list, place) : 0;
    const bottom = top + root.clientHeight;
    const oldScale = scale;
    scale = newScale;
    const first = list.filter((p) => p.el.offsetTop + p.el.offsetHeight >= top && p.el.offsetTop <= bottom);
    await Promise.all(first.map((p) => renderPage(p)));
    if (stale()) {
      for (const p of list) p.destroyed = true;
      staging.remove();
      scale = oldScale;
      closeDoc(newDoc);
      return;
    }

    // Swap, at the reader's place as it is now (they may have scrolled).
    const placeNow = doc ? getPlace() : null;
    const oldDoc = doc;
    const oldPages = pages;
    for (const p of oldPages) {
      p.destroyed = true;
      p.task?.cancel();
      p.textLayer?.cancel();
      observer.unobserve(p.el);
    }
    pagesEl?.remove();
    staging.classList.remove("sh-pdf-staging");
    pagesEl = staging;
    pages = list;
    doc = newDoc;
    lastWidth = root.clientWidth;
    if (placeNow) applyPlace(placeNow);
    else root.scrollTop = 0;
    for (const p of pages) observer.observe(p.el);
    for (const p of oldPages) if (p.canvas) p.canvas.width = p.canvas.height = 0;
    closeDoc(oldDoc);
  }

  return {
    load,
    setZoom: setZoomInternal,
    zoomIn() {
      const z = currentZoom();
      setZoomInternal(ZOOM_STEPS.find((s) => s > z + 1e-3) ?? MAX_ZOOM);
    },
    zoomOut() {
      const z = currentZoom();
      setZoomInternal([...ZOOM_STEPS].reverse().find((s) => s < z - 1e-3) ?? MIN_ZOOM);
    },
    pageCount() {
      return doc ? doc.numPages : 0;
    },
    destroy() {
      if (destroyed) return;
      destroyed = true;
      generation++;
      clearTimeout(resizeTimer);
      observer.disconnect();
      resizeObserver.disconnect();
      for (const p of pages) {
        p.destroyed = true;
        p.task?.cancel();
        p.textLayer?.cancel();
        if (p.canvas) p.canvas.width = p.canvas.height = 0;
      }
      pages = [];
      closeDoc(doc);
      doc = null;
      worker?.destroy();
      worker = null;
      root.remove();
    },
  };
}
