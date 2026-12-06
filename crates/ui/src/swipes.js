// Phone swipes back (ui::swipes): the screen follows the finger sideways.
//
// Inside a board, the nav is a drawer under what's open (board.css), so the
// finger drags the two directly, and Rust only hears "open" or "close" once
// they've come to rest. Ionic's menu gesture, more or less: it goes through
// past half the screen or on a flick, and finishes on iOS's curve.
//
// Anywhere else (Back), a swipe far or fast enough tells Rust which way
// the finger went, "left" or "right", for it to move to the next screen,
// which then slides in after the finger. Rust says which ways lead
// anywhere from here (`window.shSwipeCan`); the others only give a little
// and spring back.
//
// Left alone, so the page gets it: drags that start on something that
// scrolls or drags sideways itself (kanban columns, wide tables, code,
// diagrams, draggable cards, text fields being typed in), mostly vertical
// ones, and ones that select text. A page's text (CodeMirror's
// contenteditable) only counts while it has focus: most of a page is text,
// so otherwise a swipe could hardly start anywhere on it. In a browser,
// also ones from the screen's edges, which Safari keeps for back and
// forward. And every drag on a screen where neither way leads anywhere
// (diagrams and sketches, whose drags pan and draw).
//
// Installed once per page; a second install only points it at the newest
// channel to Rust (the shell remounts after signing in or out in the app).
(() => {
  window.shSwipeSend = (way) => dioxus.send(way);
  if (window.shSwipes) return;
  window.shSwipes = true;

  const IN_APP = __IN_APP__;
  // The phone layout's media query (see "Phones" in base.css): narrow, or
  // a phone turned sideways.
  const PHONE = matchMedia('(max-width: 720px), (max-height: 500px) and (pointer: coarse)');
  const EDGE = 24; // px from either edge where browsers keep the swipe
  const LOCK = 10; // px moved before deciding sideways or up and down
  const FAR = 0.3; // of the screen's width, to go on letting go
  const FLICK = 0.45; // px per ms, to go on a quick flick instead
  const STIFF = 0.2; // how much a way that leads nowhere gives
  const MS = 200; // the slide out and in
  // The drawer (Ionic's menu): half the screen or a flick this fast goes
  // through, in up to this long, on this curve; what's under moves this
  // much of the way less, for depth.
  const DRAWER_FAR = 0.5;
  const DRAWER_FLICK = 0.2;
  const DRAWER_MS = 300;
  const EASE = 'cubic-bezier(0.32, 0.72, 0, 1)';
  const PARALLAX = 0.3;
  const OWN = '[draggable="true"], input, textarea, select, .dg-canvas, .no-swipe';

  const can = (way) => Boolean(window.shSwipeCan && window.shSwipeCan[way]);
  const clamp = (n) => Math.min(1, Math.max(0, n));

  const handledByPage = (el) => {
    for (; el && el !== document.documentElement; el = el.parentElement) {
      if (el.matches && el.matches(OWN)) return true;
      if (el.isContentEditable && el.contains(document.activeElement)) return true;
      if (el.scrollWidth > el.clientWidth + 1) {
        const x = getComputedStyle(el).overflowX;
        if (x === 'auto' || x === 'scroll') return true;
      }
    }
    return false;
  };

  // ---- Between screens: each piece of the page moves on its own, rather
  // than the page as a whole, so any fixed ones move in place instead of
  // jumping to the bottom of the page.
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

  // ---- The drawer: what's open on top, and under it the nav.
  const drawer = () => {
    const bw = document.querySelector('.bw');
    const main = bw && bw.querySelector('.bw-main');
    if (!main) return null;
    const under = [bw.querySelector('.bw-side'), document.querySelector('.topbar-board')];
    return { open: bw.dataset.view === 'nav', main, under: under.filter(Boolean) };
  };
  // `p`: how far open, 0 to 1.
  const place = (dw, p, ms) => {
    const transition = ms ? `transform ${ms}ms ${EASE}` : 'none';
    const w = innerWidth;
    dw.main.style.transition = transition;
    dw.main.style.transform = `translateX(${p * w}px)`;
    for (const el of dw.under) {
      el.style.transition = transition;
      el.style.transform = `translateX(${(p - 1) * PARALLAX * w}px)`;
    }
  };
  // Back to the stylesheet's say, once Rust has it where the finger left it.
  const unplace = (dw) => {
    for (const el of [dw.main, ...dw.under]) {
      el.style.transition = '';
      el.style.transform = '';
    }
    document.body.classList.remove('sh-drawer');
  };

  let drag = null; // { x, y, axis, dx, lastX, lastAt, v, dw, p }
  let arriving = null; // { way, at } or { dw }: a swipe, until Rust has caught up

  addEventListener('touchstart', (e) => {
    drag = null;
    if (arriving || !PHONE.matches || e.touches.length !== 1) return;
    const t = e.touches[0];
    if (!IN_APP && (t.clientX < EDGE || t.clientX > innerWidth - EDGE)) return;
    if (handledByPage(e.target)) return;
    drag = { x: t.clientX, y: t.clientY, axis: null, dx: 0, lastX: t.clientX, lastAt: e.timeStamp, v: 0, dw: null, p: 0 };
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
      // Nor where no way leads anywhere (a canvas, ui::swipes): the page
      // keeps the drag, untouched.
      if (drag.axis === 'y' || String(window.getSelection() || '') || !(can('left') || can('right'))) {
        drag = null;
        return;
      }
      // The drawer, when it's open or the finger's opening it.
      const dw = drawer();
      if (dw && (dw.open || (dx > 0 && can('right')))) {
        drag.dw = dw;
        document.body.classList.add('sh-drawer');
      }
    }
    e.preventDefault();
    const dt = e.timeStamp - drag.lastAt;
    if (dt > 0) drag.v = (t.clientX - drag.lastX) / dt;
    drag.lastX = t.clientX;
    drag.lastAt = e.timeStamp;
    drag.dx = dx;
    if (drag.dw) {
      drag.p = clamp((drag.dw.open ? 1 : 0) + dx / innerWidth);
      place(drag.dw, drag.p, 0);
    } else {
      shift(can(dx < 0 ? 'left' : 'right') ? dx : dx * STIFF, 0);
    }
  }, { passive: false });

  const releaseDrawer = (d) => {
    const { dw, p, v } = d;
    // Ionic's: on through with a flick that way, or past half the screen
    // without one back.
    const through = dw.open
      ? v <= 0 && (v < -DRAWER_FLICK || d.dx < -innerWidth * DRAWER_FAR)
      : v >= 0 && (v > DRAWER_FLICK || d.dx > innerWidth * DRAWER_FAR);
    const open = dw.open !== through;
    const to = open ? 1 : 0;
    const ms = Math.max(120, DRAWER_MS * Math.abs(to - p));
    place(dw, to, ms);
    if (!through) {
      setTimeout(() => unplace(dw), ms);
      return;
    }
    // Held there until Rust says it's open (or closed) too.
    const swipe = { dw };
    arriving = swipe;
    setTimeout(() => {
      window.shSwipeSend(open ? 'open' : 'close');
      setTimeout(() => {
        if (arriving === swipe) {
          arriving = null;
          unplace(dw);
        }
      }, 1500);
    }, ms);
  };

  const release = () => {
    const d = drag;
    drag = null;
    if (!d || d.axis !== 'x') return;
    if (d.dw) {
      releaseDrawer(d);
      return;
    }
    const way = d.dx < 0 ? 'left' : 'right';
    const far = Math.abs(d.dx) > innerWidth * FAR;
    const flick = Math.abs(d.v) > FLICK && Math.sign(d.v) === Math.sign(d.dx) && Math.abs(d.dx) > 40;
    if (!can(way) || !(far || flick)) {
      shift(0, MS);
      setTimeout(settle, MS);
      return;
    }
    // Ask for the next screen straight away, leaving this one where the
    // finger let go; the next one picks up from there (shSwipeArrived), so
    // there's never an empty screen in between.
    const swipe = { way, at: d.dx };
    arriving = swipe;
    window.shSwipeSend(way);
    // In case the next screen never says it's here.
    setTimeout(() => {
      if (arriving === swipe) {
        arriving = null;
        shift(0, MS);
        setTimeout(settle, MS);
      }
    }, 1500);
  };
  // Called off by the system (iOS does that to a touch when the phone
  // turns): spring back and go nowhere, whatever the finger had done.
  const cancel = () => {
    const d = drag;
    drag = null;
    if (!d || d.axis !== 'x') return;
    if (d.dw) {
      const ms = Math.max(120, DRAWER_MS * Math.abs((d.dw.open ? 1 : 0) - d.p));
      place(d.dw, d.dw.open ? 1 : 0, ms);
      setTimeout(() => unplace(d.dw), ms);
    } else {
      shift(0, MS);
      setTimeout(settle, MS);
    }
  };
  addEventListener('touchend', release, { passive: true });
  addEventListener('touchcancel', cancel, { passive: true });
  // Turned mid-drag without a touchcancel: the drag's pixels are the old
  // width's, so let it go the same way.
  addEventListener('resize', cancel, { passive: true });

  // A link tapped in a board's nav: close the nav onto what it opens. A new
  // page closes it anyway; this is for the one that's open already. Not the
  // board switcher's, which open another board's nav (ui::swipes).
  addEventListener('click', (e) => {
    if (e.target.closest && e.target.closest('.bw[data-view="nav"] .bw-side a[href]:not(.board-switch-item)')) {
      window.shSwipeSend('close');
    }
  });

  // Called by Rust once the next screen has rendered (or the drawer's open
  // or shut). The drawer's already there: hand it back to the stylesheet.
  // A new screen comes in from the side the finger came from, its edge
  // where the finger let go of the last one, as if the two were side by
  // side.
  window.shSwipeArrived = () => {
    if (!arriving) return;
    const swipe = arriving;
    arriving = null;
    if (swipe.dw) {
      unplace(swipe.dw);
      return;
    }
    const { way, at } = swipe;
    shift(way === 'left' ? innerWidth + at : at - innerWidth, 0);
    requestAnimationFrame(() => requestAnimationFrame(() => {
      shift(0, MS);
      setTimeout(settle, MS);
    }));
  };
})();
