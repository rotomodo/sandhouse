// Phone swipes (ui::swipes): reports a quick sideways swipe to Rust as the
// way the finger went, "left" or "right"; Rust picks where that leads.
//
// Left alone, so the page gets it: swipes that start on something that
// scrolls or drags sideways itself (kanban columns, wide tables, code,
// diagrams, draggable cards, text fields), mostly vertical ones, slow ones,
// and ones that select text. In a browser, also ones from the screen's
// edges, which Safari keeps for back and forward.
//
// Installed once per page; a second install only points it at the newest
// channel to Rust (the shell remounts after signing in or out in the app).
(() => {
  window.shSwipeSend = (way) => dioxus.send(way);
  if (window.shSwipes) return;
  window.shSwipes = true;

  const IN_APP = __IN_APP__;
  const PHONE = 720; // the phone layout's breakpoint (shell.css, board.css)
  const MIN = 60; // px sideways
  const EDGE = 24; // px from either edge, browsers only
  const MAX_MS = 700;
  const OWN = '[draggable="true"], input, textarea, select, [contenteditable="true"], .dg-canvas, .no-swipe';

  const handledByPage = (el) => {
    for (; el && el !== document.documentElement; el = el.parentElement) {
      if (el.matches && el.matches(OWN)) return true;
      if (el.scrollWidth > el.clientWidth + 1) {
        const x = getComputedStyle(el).overflowX;
        if (x === 'auto' || x === 'scroll') return true;
      }
    }
    return false;
  };

  let start = null;
  addEventListener('touchstart', (e) => {
    start = null;
    if (innerWidth > PHONE || e.touches.length !== 1) return;
    const t = e.touches[0];
    if (!IN_APP && (t.clientX < EDGE || t.clientX > innerWidth - EDGE)) return;
    if (handledByPage(e.target)) return;
    start = { x: t.clientX, y: t.clientY, at: Date.now() };
  }, { passive: true });
  addEventListener('touchcancel', () => { start = null; }, { passive: true });
  addEventListener('touchend', (e) => {
    if (!start) return;
    const t = e.changedTouches[0];
    const dx = t.clientX - start.x;
    const dy = t.clientY - start.y;
    const ms = Date.now() - start.at;
    start = null;
    if (Math.abs(dx) < MIN || Math.abs(dx) < 2 * Math.abs(dy) || ms > MAX_MS) return;
    if (String(window.getSelection() || '')) return;
    window.shSwipeSend(dx > 0 ? 'right' : 'left');
  }, { passive: true });
})();
