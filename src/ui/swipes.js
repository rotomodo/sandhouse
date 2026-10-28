// Phone swipes (ui::swipes): the screen follows the finger sideways, and a
// swipe far or fast enough tells Rust which way the finger went, "left" or
// "right", for it to move to the next screen; the next screen then slides
// in from the other side. Rust says which ways lead anywhere from here
// (`window.shSwipeCan`); the others only give a little and spring back.
//
// Left alone, so the page gets it: drags that start on something that
// scrolls or drags sideways itself (kanban columns, wide tables, code,
// diagrams, draggable cards, text fields), mostly vertical ones, and ones
// that select text. In a browser, also ones from the screen's edges, which
// Safari keeps for back and forward.
//
// Installed once per page; a second install only points it at the newest
// channel to Rust (the shell remounts after signing in or out in the app).
(() => {
  window.shSwipeSend = (way) => dioxus.send(way);
  if (window.shSwipes) return;
  window.shSwipes = true;

  const IN_APP = __IN_APP__;
  const PHONE = 720; // the phone layout's breakpoint (shell.css, board.css)
  const EDGE = 24; // px from either edge where browsers keep the swipe
  const LOCK = 10; // px moved before deciding sideways or up and down
  const FAR = 0.3; // of the screen's width, to go on letting go
  const FLICK = 0.45; // px per ms, to go on a quick flick instead
  const STIFF = 0.2; // how much a way that leads nowhere gives
  const MS = 200; // the slide out and in
  const OWN = '[draggable="true"], input, textarea, select, [contenteditable="true"], .dg-canvas, .no-swipe';

  const can = (way) => Boolean(window.shSwipeCan && window.shSwipeCan[way]);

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

  // What moves: each piece of the page on its own, rather than the page as
  // a whole, so the fixed ones (the switch along the bottom) move in place
  // instead of jumping to the bottom of the page.
  const pieces = () => {
    const app = document.querySelector('.app');
    return app ? [...app.children] : [];
  };
  const shift = (x, ms) => {
    for (const el of pieces()) {
      el.style.transition = ms ? `transform ${ms}ms ease-out` : 'none';
      el.style.transform = `translateX(${x}px)`;
    }
  };
  const settle = () => {
    for (const el of pieces()) {
      el.style.transition = '';
      el.style.transform = '';
    }
  };

  let drag = null; // { x, y, axis, dx, lastX, lastAt, v }
  let arriving = null; // the way we left, until the next screen is in

  addEventListener('touchstart', (e) => {
    drag = null;
    if (arriving || innerWidth > PHONE || e.touches.length !== 1) return;
    const t = e.touches[0];
    if (!IN_APP && (t.clientX < EDGE || t.clientX > innerWidth - EDGE)) return;
    if (handledByPage(e.target)) return;
    drag = { x: t.clientX, y: t.clientY, axis: null, dx: 0, lastX: t.clientX, lastAt: e.timeStamp, v: 0 };
  }, { passive: true });

  // Not passive: a sideways drag stops the page scrolling up and down.
  addEventListener('touchmove', (e) => {
    if (!drag) return;
    const t = e.touches[0];
    const dx = t.clientX - drag.x;
    const dy = t.clientY - drag.y;
    if (!drag.axis) {
      if (Math.abs(dx) < LOCK && Math.abs(dy) < LOCK) return;
      drag.axis = Math.abs(dx) > Math.abs(dy) * 1.2 ? 'x' : 'y';
      if (drag.axis === 'y' || String(window.getSelection() || '')) {
        drag = null;
        return;
      }
    }
    e.preventDefault();
    const dt = e.timeStamp - drag.lastAt;
    if (dt > 0) drag.v = (t.clientX - drag.lastX) / dt;
    drag.lastX = t.clientX;
    drag.lastAt = e.timeStamp;
    drag.dx = dx;
    shift(can(dx < 0 ? 'left' : 'right') ? dx : dx * STIFF, 0);
  }, { passive: false });

  const release = () => {
    const d = drag;
    drag = null;
    if (!d || d.axis !== 'x') return;
    const way = d.dx < 0 ? 'left' : 'right';
    const far = Math.abs(d.dx) > innerWidth * FAR;
    const flick = Math.abs(d.v) > FLICK && Math.sign(d.v) === Math.sign(d.dx) && Math.abs(d.dx) > 40;
    if (!can(way) || !(far || flick)) {
      shift(0, MS);
      setTimeout(settle, MS);
      return;
    }
    arriving = way;
    shift(way === 'left' ? -innerWidth : innerWidth, MS);
    setTimeout(() => {
      window.shSwipeSend(way);
      // In case the next screen never says it's here.
      setTimeout(() => {
        if (arriving === way) {
          arriving = null;
          settle();
        }
      }, 1500);
    }, MS);
  };
  addEventListener('touchend', release, { passive: true });
  addEventListener('touchcancel', release, { passive: true });

  // A link tapped in a board's nav: close the nav onto what it opens. A new
  // page closes it anyway; this is for the one that's open already.
  addEventListener('click', (e) => {
    if (e.target.closest && e.target.closest('.bw[data-view="nav"] .bw-side a[href]')) {
      window.shSwipeSend('close');
    }
  });

  // Called by Rust once the next screen has rendered: slide it in from the
  // side the finger came from.
  window.shSwipeArrived = () => {
    if (!arriving) return;
    const from = arriving === 'left' ? innerWidth : -innerWidth;
    arriving = null;
    shift(from, 0);
    requestAnimationFrame(() => requestAnimationFrame(() => {
      shift(0, MS);
      setTimeout(settle, MS);
    }));
  };
})();
