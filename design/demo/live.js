// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// The live loop: renders the screen, fills its hooks every frame (the digits at the meter's 4 Hz, the bar and the charts
// every frame), draws the charts, and handles the buttons, the curtain, the trend's gestures, the keys and the page's
// own controls.
'use strict';

const app = { pal: 'dark', fps: 20, bright: 100, key: '', root: null, charts: [], hooks: [], bars: [], last: 0, drag: null };
const $ = id => document.getElementById(id);
const clamp = (x, a, b) => Math.max(a, Math.min(b, x));
// ---------------------------------------------------------------- render
function render() {
  const s = sim.slow();
  const host = $('screen');
  host.innerHTML = `<div class="scr">${screen(s)}</div><div id="toast"></div>`;
  app.root = host.firstElementChild;
  if ((app.toastUntil || 0) > performance.now()) { const t = $('toast'); t.textContent = app.toastMsg; t.classList.add('on'); }   // a notice still due
  app.root.setAttribute('style', styleVars(PAL[app.pal]));
  const cs = getComputedStyle(app.root);
  app.col = Object.fromEntries(KEYS.map(k => [k, cs.getPropertyValue('--' + k).trim()]));
  app.font = 'Roboto';
  app.hooks = [...app.root.querySelectorAll('[data-v]')].filter(e => e.dataset.v !== 'tx');
  app.bars = [...app.root.querySelectorAll('[data-bar]')];
  app.blinks = [...app.root.querySelectorAll('[data-blink]')];
  app.charts = [...app.root.querySelectorAll('canvas[data-chart]')].map(setupCanvas);
  if (app.bright < 100) app.root.style.filter = `brightness(${app.bright / 100})`;
  bindCurtain(); bindSlider(); bindSettings(); bindDial();
  // a list that opens on its choice (the Sensor tab's thermistor parts): the choice in its middle
  for (const l of app.root.querySelectorAll('[data-scroll-on]')) { const on = l.querySelector('.on'); if (on) l.scrollTop = on.offsetTop - (l.clientHeight - on.offsetHeight) / 2; }
  app.key = keyNow();
  updatePanel();
  writeHash();
}
const keyNow = () => sim.slowKey() + '|' + app.pal + JSON.stringify(ui) + calKeyNow() + usKeyNow();
function setupCanvas(cv) {
  const w = parseFloat(cv.style.width), h = parseFloat(cv.style.height), dpr = (window.devicePixelRatio || 1) * (app.scale || 1);
  cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr);
  const g = cv.getContext('2d'); g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const c = { cv, g, w, h, kind: cv.dataset.chart, o: JSON.parse(cv.dataset.o || '{}'), panel: cv.closest('[data-panel]') || cv.parentElement };
  if (c.kind === 'trend') bindGestures(c);
  return c;
}

// ---------------------------------------------------------------- the numbers on screen
function fmtTime(sec) { sec = Math.max(0, Math.floor(sec)); const m = Math.floor(sec / 60), s = sec % 60; return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}:${String(s).padStart(2, '0')}` : `${m}:${String(s).padStart(2, '0')}`; }
function fastValues() {
  const st = sim.stats, sc = sim.r()[2], dec = sim.decimals();
  // the statistics: the readings' values in the reading's places and a figure space for the place more the average
  // and the deviation carry, so a column's points line up
  const f = x => isFinite(x) ? (x * sc).toFixed(dec) + '\u2007' : '\u2014', fine = x => isFinite(x) ? (x * sc).toFixed(dec + 1) : '\u2014';
  const sd = st.n > 1 ? Math.sqrt(st.m2 / (st.n - 1)) : NaN, time = fmtTime(sim.now - st.since);
  const counted = (n, one, many) => n === 0 ? `No ${many}` : `${n} ${n === 1 ? one : many} in ${time}`;
  const vals = {
    max: st.n ? f(st.max) : '\u2014', min: st.n ? f(st.min) : '\u2014', avg: st.n ? fine(st.mean) : '\u2014', sdev: fine(sd),
    pp: st.n ? f(st.max - st.min) : '\u2014',
    // when the max and the min came, since Clear; the readings left out, while there are any
    maxAt: st.n ? 'at ' + fmtTime(st.tmax) : '', minAt: st.n ? 'at ' + fmtTime(st.tmin) : '',
    leftL: st.ol ? 'Left out' : '', left: st.ol ? String(st.ol) : '', leftU: st.ol ? (st.ol === 1 ? 'overload' : 'overloads') : '',
    // what CLEAR resets, over the tabs: the readings, or on the Limits tab the parts judged
    readText: counted(st.n, 'reading', 'readings'), partsText: counted(st.parts.pass + st.parts.low + st.parts.high, 'part', 'parts'),
    // readings per second since Clear; the second measurement's latest value
    rate: st.n > 1 && sim.now > st.since ? (r => r >= 100 ? r.toFixed(0) : r.toPrecision(3))(st.n / (sim.now - st.since)) : '\u2014',
    sec2: sim.hist2.len ? sim.hist2.v[(sim.hist2.head - 1 + HN) % HN].toFixed(4) : '\u2014',
    clock: nowD().toTimeString().slice(0, 5),
  };
  // on the user's calibration the reference's uncertainty adds to the data sheet's terms
  const mine = cal.inUse(sim.fn, sim.rangeIdx) && cal.unc != null;
  const U = sim.uncertainty(sim.shown) + (mine && typeof sim.shown === 'number' && isFinite(sim.shown) ? Math.abs(sim.shown) * cal.unc / 100 : 0), sp = sim.spec();
  const unitNow = sim.r()[1], base = unitNow.length > 1 && '\u00b5mkMn'.includes(unitNow[0]) ? unitNow.slice(1) : unitNow;
  // the uncertainty: one prefix and one number of decimals per range, the number padded to the range's widest with figure
  // spaces, so the line never changes width while the reading moves (only with the range): the prefix keeps the range's
  // widest under 1000 and its smallest at 0.1 or more; two significant digits at the smallest
  const places = () => { const fsr = sim.r()[0], U0 = sim.uncertainty(0), U1 = sim.uncertainty(1.2 * fsr);
    const pre = [['p', 1e12], ['n', 1e9], ['\u00b5', 1e6], ['m', 1e3], ['', 1], ['k', 1e-3], ['M', 1e-6]];
    const [p, k] = pre.find(([, k]) => U1 * k < 1000 && U0 * k >= 0.1) || ['', 1];
    return { p, k, d: Math.max(0, 1 - Math.floor(Math.log10(U0 * k) + 1e-9)), U1 }; };
  vals.uncF = (() => {
    if (!isFinite(U)) return '\u2014';
    const { p, k, d, U1 } = places(), w = (U1 * k).toFixed(d).length;
    return `${(U * k).toFixed(d).padStart(w, '\u2007')} ${p}${base}`;
  })();
  // the drift, the slope of a least-squares line through the readings, a minute: in the uncertainty's prefix and decimals
  // (fixed per range), signed
  vals.drift = (() => {
    if (!(st.n > 2 && st.m2t > 0)) return '\u2014';
    const { p, k, d } = places(), v = st.ct / st.m2t * 60 * k;
    vals.driftU = `${p}${base}/min`;
    return (v > 0 ? '+' : v < 0 ? '\u2212' : '') + Math.abs(v).toFixed(d);
  })();
  // under it two fixed lines, the tolerance, then its conditions and the period; while warming up the second says so
  // instead of the period, which does not hold yet
  const extra = sp ? sp.notes.filter(n => !n.startsWith('+0.2')).map(n => n === 'the spec needs REL' ? 'with REL' : n.replace(' sine', '')) : [];
  vals.uncSpecA = sp ? `${sp.pr} % + ${sp.pg} %${sp.add ? ' + 0.2 \u03a9' : ''}` : 'set by the sensor';
  calValues(vals);
  // on the user's calibration the line says so, with the reference's term, in the period's place
  const own = cal.inUse(sim.fn, sim.rangeIdx);
  vals.uncSpecB = (extra.length && sp ? extra.join(', ') + ' \u00b7 ' : '') + (ui.warming ? 'warming up' : own ? `My calibration${mine ? ` + ${+cal.unc.toPrecision(3)} %` : ''}` : '1 year');
  vals.valueU = sim.shown;
  // the curtain: the log's count and time; how long the meter has been on (18 min while it warms up in the demo)
  vals.logState = ui.logging ? `${String(logCount()).replace(/\B(?=(\d{3})+$)/g, '\u2009')} readings, ${fmtTime(sim.now - (app.logT0 ?? sim.now))}` : 'Off';
  { const m = (ui.warming ? 18 : 192) + Math.floor(sim.now / 60); vals.uptime2 = m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`; vals.uptime = 'On for ' + vals.uptime2; }
  limitValues(vals);
  if (sim.f().power) powerValues(vals);
  if (sim.fn === 'usr') usValues(vals);
  if (sim.fn === 'hz' || sim.fn === 'per') {
    // frequency and period are one measurement: the other one from the reading on show (before REL), in its own unit
    // and places; no reading, no number
    const r = FUNCS[sim.fn === 'hz' ? 'per' : 'hz'].ranges[0], raw = typeof sim.shown === 'number' && isFinite(sim.shown) ? sim.shown + (sim.rel ? sim.relOffset : 0) : NaN;
    const dec = Math.max(0, 5 - String(Math.floor(r[0] * r[2] + 1e-9)).length + RATES[sim.rate].extra);
    vals.fpOther = raw > 0 ? `${(r[2] / raw).toFixed(dec)} ${r[1]}` : `\u2014 ${r[1]}`;
  }
  return vals;
}
// A power function's parts and its energy. The volts and the amps in one field width - the amps' range's full scale
// at the rate's digits, the volts in those of the path's 40 V (10 mV, 1 mV on Slow) - right-aligned, so their units
// line up;
// DC's means with their signs, AC's RMS. AC power's power factor and apparent power (in the reading's places).
// A reading without a number has its reason under them, and nothing derived from it: the amps or the volts past their
// limit read OL; a load the rebuild cannot follow leaves DC's means (the converters measure them whatever the load
// does) and takes AC's RMS, which come from the same rebuild. The energy since its reset with the prefix that fits it,
// five digits; its averages over the time measured; the time without a number, when there was any.
function powerValues(vals) {
  const p = sim.parts, r = sim.r(), ac = sim.f().power === 'ac', fig = '\u2007', extra = RATES[sim.rate].extra;
  const [as, au] = ampsOf(r[6]), adec = Math.max(0, 5 - String(Math.floor(r[6] * as + 1e-9)).length + extra);
  const w = (r[6] * as).toFixed(adec).length, vdec = 2 + extra;
  const field = (x, dec) => ((x < 0 ? '\u2212' : '') + Math.abs(x).toFixed(dec)).padStart(w, fig);
  const dash = '\u2014'.padStart(w, fig), lost = p && ac && p.unsteady;
  vals.pV = !p ? '' : `${p.over === 'volts' || p.over === 'sense' ? 'OL'.padStart(w, fig) : lost ? dash : field(p.v, vdec)} V`;
  vals.pA = !p ? '' : `${p.over === 'amps' ? 'OL'.padStart(w, fig) : lost ? dash : field(p.a * as, adec)} ${au}`;
  const ok = p && ac && !p.over && !p.unsteady;
  vals.pPF = ok ? `PF ${p.pf.toFixed(3)}` : '';
  vals.pVA = ok ? `${sim.fmt(p.s)} ${r[1].replace('W', 'VA')}` : '';
  // the reason: a word, then what it means (as the uncertainty's block says why it has no figure); the amps' limit as
  // the range writes it
  const limit = ampsOver(r[6]) * r[6] * as;
  [vals.pWhy, vals.pMeans] = !p ? ['', ''] : p.unsteady ? ['Unsteady load', 'it changes at 7 to 12 Hz']
    : p.over === 'amps' ? ['Overload', `amps over ${+limit.toPrecision(4)} ${au}`]
    : p.over === 'sense' ? ['Sense LO open', "wire it to the load's\nminus, or SENSE off"]
    : p.over === 'volts' ? ['Overload', `volts over ${POWER_VOLTS} V`] : ['', ''];
  // five digits, the prefix picked once rounded: 999.996 uWh is 1.0000 mWh
  const e = sim.energy, sip = (x, u) => {
    const y = +x.toPrecision(5), pre = [['k', 1e3], ['', 1], ['m', 1e-3], ['\u00b5', 1e-6]];
    const [px, k] = pre.find(([, k]) => Math.abs(y) >= k) || pre[pre.length - 1];
    return [(y / k).toPrecision(5).replace('-', '\u2212'), px + u]; };
  [vals.eE, vals.eEU] = e.secs > 0 ? sip(e.wh, 'Wh') : ['\u2014', 'Wh'];
  [vals.eQ, vals.eQU] = e.secs > 0 ? sip(e.ah, 'Ah') : ['\u2014', 'Ah'];
  [vals.eP, vals.ePU] = e.secs > 0 ? sip(e.wh * 3600 / e.secs, 'W') : ['\u2014', 'W'];
  [vals.eI, vals.eIU] = e.secs > 0 ? sip(e.ah * 3600 / e.secs, 'A') : ['\u2014', 'A'];
  vals.eT = fmtTime(e.secs);
  // the start's time, its date before it from another day on
  const since = new Date(e.since), today = new Date().toDateString() === since.toDateString();
  vals.eS = today ? since.toTimeString().slice(0, 8)
    : `${since.getDate()} ${since.toLocaleString('en', { month: 'short' })} ${since.toTimeString().slice(0, 5)}`;
  vals.eGap = e.gap >= 1 ? fmtTime(e.gap) : '';
  vals.eGapL = e.gap >= 1 ? 'Without a reading' : '';
}
// The Limits tab: the lamp - its state and word; the tab's dot; why, in the reading's own unit and places (how far
// inside the nearer limit the value judged is, or past the one it failed); the parts judged since Clear, and the
// passed share
function limitValues(vals) {
  const l = sim.limits(), lo = Math.min(l.lo, l.hi), hi = Math.max(l.lo, l.hi), x = sim.last, v = limVerdict(), on = !ui.limitsoff;
  const q = d => `${sim.fmt(d)} ${sim.r()[1]}`;
  vals.lamp = !on ? ['', 'Off'] : !v ? ['', '\u2014'] : [v + (limHeld() ? ' held' : ''), v === 'pass' ? 'PASS' : 'FAIL'];
  vals.limdot = on && v ? v : '';
  vals.limWhy = !on ? 'The readings are not judged' : !v ? 'No reading to judge'
    : v === 'pass' ? (x - lo <= hi - x ? `${q(x - lo)} inside the low limit` : `${q(hi - x)} inside the high limit`)
    : x < lo ? `${q(lo - x)} under the low limit` : `${q(x - hi)} over the high limit`;
  const p = sim.stats.parts, judged = p.pass + p.low + p.high, n = k => on || judged ? String(p[k]) : '\u2014';
  vals.pPass = n('pass'); vals.pLow = n('low'); vals.pHigh = n('high');
  vals.pShare = judged ? `${(100 * p.pass / judged).toFixed(1)} %` : '';
}
function setText(el, t) { if (el._t !== t) { el._t = t; el.textContent = t; } }
function updateHooks(vals) {
  for (const el of app.hooks) {
    const k = el.dataset.v;
    if (k === 'sign') { el.style.opacity = sim.shown !== null && sim.shown < 0 ? 1 : 0; continue; }
    const t = vals[k]; if (t === undefined) continue;
    if (k === 'valueU') {   // the reading: its magnitude (the sign has its own slot), an overload in the danger colour
      const h = t === null ? '' : isNaN(t) ? '0L' : valueHtml(el, t);
      if (el._h !== h) { el._h = h; el.innerHTML = h; }
      el.style.color = t !== null && isNaN(t) ? 'var(--danger)' : ''; continue;
    }
    if (k === 'lamp') {   // the Limits tab's lamp: its state (pass, fail, held) and its word
      const [c, w] = t; if (el._t !== c + w) { el._t = c + w; el.className = 'a lamp ' + c; el.textContent = w; }
      continue;
    }
    if (k === 'limdot') {   // the Limits tab's dot: the verdict's colour while the test judges
      if (el._t !== t) { el._t = t; el.style.visibility = t ? '' : 'hidden'; el.style.background = t === 'pass' ? 'var(--pass)' : 'var(--fail)'; }
      continue;
    }
    setText(el, t);
  }
  if (sim.shownSeq !== app.blinkSeq) { app.blinkSeq = sim.shownSeq; for (const b of app.blinks) { b.style.opacity = sim.run === 'run' ? (sim.shownSeq % 2 ? 1 : 0.45) : 1; } }
}

// the reading's digits, all alike: the uncertainty beside them says how far they can be trusted
function valueHtml(el, shown) { return sim.fmt(Math.abs(shown)); }

// ---------------------------------------------------------------- the curtain: drag the rail's handle or its own; it snaps shut or open
function applyCurtain() { if (app.curtainEl) app.curtainEl.style.height = curtain.h.toFixed(1) + 'px'; }
function bindCurtain() {
  app.curtainEl = app.root.querySelector('[data-curtain]');
  if (!app.curtainEl) return;
  const scale = () => app.root.getBoundingClientRect().height / 600;
  for (const h of [...app.root.querySelectorAll('[data-pull]'), app.curtainEl.querySelector('[data-handle]')]) {
    h.addEventListener('pointerdown', e => {
      if (ui.touchlock) { if (h.matches('[data-pull]')) holdUnlock(h, e); return; }
      h.setPointerCapture(e.pointerId); e.preventDefault();
      curtain.drag = { y0: e.clientY, h0: curtain.h, last: e.clientY, lastT: performance.now(), v: 0, moved: false }; app.drag = true;
    });
    h.addEventListener('pointermove', e => {
      const d = curtain.drag; if (!d) return;
      const dy = (e.clientY - d.y0) / scale(), now = performance.now();
      if (Math.abs(dy) > 5) d.moved = true;
      d.v = (e.clientY - d.last) / scale() / Math.max(1, now - d.lastT); d.last = e.clientY; d.lastT = now;
      curtain.h = curtain.target = clamp(d.h0 + dy, 0, CUR.full); applyCurtain();
    });
    const up = () => {
      const d = curtain.drag; if (!d) return; curtain.drag = null; app.drag = null; app.curtainGuard = performance.now();
      const snaps = [0, CUR.full];
      if (!d.moved) curtain.target = curtain.h > 10 ? 0 : CUR.full;
      else if (d.v > 0.4) curtain.target = snaps.find(x => x > curtain.h + 1) ?? CUR.full;
      else if (d.v < -0.4) curtain.target = [...snaps].reverse().find(x => x < curtain.h - 1) ?? 0;
      else curtain.target = snaps.reduce((a, b) => Math.abs(b - curtain.h) < Math.abs(a - curtain.h) ? b : a);
    };
    h.addEventListener('pointerup', up); h.addEventListener('pointercancel', up);
  }
}

// touch locked: a 2 s hold on the handle unlocks; the bar under the padlock fills meanwhile
function holdUnlock(h, e) {
  try { h.setPointerCapture(e.pointerId); } catch (err) { /* a pointer that is already gone */ } e.preventDefault();
  const bar = h.querySelector('[data-lockbar]'), t0 = performance.now(); app.drag = true;
  const stop = () => { cancelAnimationFrame(app.holdRaf); app.drag = null; app.curtainGuard = performance.now(); if (bar) bar.style.width = '0'; h.removeEventListener('pointerup', stop); h.removeEventListener('pointercancel', stop); };
  const step = () => { const p = Math.min(1, (performance.now() - t0) / 2000); if (bar) bar.style.width = (32 * p).toFixed(1) + 'px';
    if (p >= 1) { stop(); ui.touchlock = false; toast('Touch is unlocked'); } else app.holdRaf = requestAnimationFrame(step); };
  h.addEventListener('pointerup', stop); h.addEventListener('pointercancel', stop);
  app.holdRaf = requestAnimationFrame(step);
}
// the curtain's brightness slider: the thumb follows the finger, the screen follows the thumb
function bindSlider() { app.root.querySelectorAll('[data-slider]').forEach(bindOneSlider); }
function bindOneSlider(sl) {
  const x0 = +sl.dataset.x0, x1 = +sl.dataset.x1;
  const set = e => { const r = sl.getBoundingClientRect(), x = (e.clientX - r.left) / (r.width / sl.offsetWidth);
    app.bright = Math.round(30 + clamp((x - x0) / (x1 - x0), 0, 1) * 70); const q = (app.bright - 30) / 70;
    sl.querySelector('[data-fill]').style.width = (q * (x1 - x0)).toFixed(1) + 'px'; sl.querySelector('[data-thumb]').style.left = (x0 + q * (x1 - x0) - 10).toFixed(1) + 'px';
    sl.querySelector('[data-pct]').textContent = app.bright + ' %'; app.root.style.filter = app.bright < 100 ? `brightness(${app.bright / 100})` : ''; };
  const end = () => { if (app.sliding) { app.sliding = false; app.drag = null; } };
  sl.addEventListener('pointerdown', e => { try { sl.setPointerCapture(e.pointerId); } catch (err) { /* a pointer that is already gone */ } e.preventDefault(); app.sliding = true; app.drag = true; set(e); });
  sl.addEventListener('pointermove', e => { if (app.sliding) set(e); });
  sl.addEventListener('pointerup', end); sl.addEventListener('pointercancel', end);
}

// the settings' pane: it keeps its place over a redraw, a mark at the screen's edge says where it is when it is longer
// than the pane, and a drag scrolls it (a finger does by itself; this is the mouse's). A list that is open goes under
// its button, its rows on the button's right edge - or over the button, where there is more room - and scrolls
// when it is longer than the room
function bindSettings() {
  const l = app.root.querySelector('[data-slist]'), mark = app.root.querySelector('[data-smark]'); if (!l) return;
  const nav = app.root.querySelector('[data-snav]');
  if (nav) { const on = nav.querySelector('.snav.on'); nav.scrollTop = app.navScroll || 0;
    if (on && (on.offsetTop < nav.scrollTop || on.offsetTop + on.offsetHeight > nav.scrollTop + nav.clientHeight)) nav.scrollTop = on.offsetTop + on.offsetHeight - nav.clientHeight;
    nav.addEventListener('scroll', () => { app.navScroll = nav.scrollTop; }); dragScroll(nav); }
  app.setScroll = app.setScroll || {};
  const place = () => { const over = l.scrollHeight - l.clientHeight; if (over <= 0) { mark.style.height = '0'; return; }
    const h = Math.max(24, l.clientHeight * l.clientHeight / l.scrollHeight); mark.style.height = h.toFixed(1) + 'px'; mark.style.transform = `translateY(${(l.scrollTop / over * (l.clientHeight - h)).toFixed(1)}px)`; };
  l.scrollTop = app.setScroll[l.dataset.slist] || 0; place();
  l.addEventListener('scroll', () => { app.setScroll[l.dataset.slist] = l.scrollTop; place(); });
  dragScroll(l);
  const m = app.root.querySelector('[data-smenu]'), a = m && app.root.querySelector(`[data-anchor="${m.dataset.smenu}"]`);
  if (m && a) { const root = app.root.querySelector('[data-settings]').getBoundingClientRect(), z = root.width / 1024, r = a.getBoundingClientRect();
    const right = (r.right - root.left) / z, at = (r.top - root.top) / z, ab = (r.bottom - root.top) / z, full = m.scrollHeight + 2, below = 596 - (ab + 8), above = at - 8 - 46;   // (not over the rail's row)
    let h = full, y = ab + 8;
    if (full > below) { if (full <= above) y = at - 8 - full; else if (below >= above) h = below; else { h = above; y = at - 8 - h; } }
    m.style.left = (right + 9 - m.offsetWidth).toFixed(1) + 'px'; m.style.top = y.toFixed(1) + 'px'; m.style.height = h.toFixed(1) + 'px'; m.style.visibility = 'visible';
    const on = m.querySelector('.on'); if (on && h < full) m.scrollTop = on.offsetTop - h / 2 + 22; }
}
// a mouse's drag scrolls a list as a finger does by itself (and a drag is no tap)
function dragScroll(l) {
  let from = null;
  l.addEventListener('pointerdown', e => { if (e.pointerType === 'mouse' && !e.target.closest('[data-slider]')) from = { y: e.clientY, top: l.scrollTop, moved: false }; });
  l.addEventListener('pointermove', e => { if (!from) return; const dy = (e.clientY - from.y) / (app.scale || 1);
    if (Math.abs(dy) > 6) from.moved = true; if (from.moved) l.scrollTop = from.top - dy; });
  const up = () => { if (from && from.moved) app.curtainGuard = performance.now(); from = null; };
  l.addEventListener('pointerup', up); l.addEventListener('pointerleave', up); l.addEventListener('pointercancel', up);
}
// the settings' taps: a section, a page under it, a switch, a choice, a list under a button, a keyboard and its
// keys, a command; the dangerous ones wait 3 s for a second tap
function setAct(k) {
  const c = ui.cfg, [verb, a, ...rest] = k.split(':'), b = rest.join(':');
  // (leaving the guided calibration step forgets what it measured)
  const open = (sec, page = null) => { if (cal.step && !(page || '').startsWith('calstep-')) cal.discard();
    ui.set = { sec, page, menu: null }; ui.kb = null; ui.confirm = null; ui.dd = 0; curtain.target = 0; };
  if (verb === 'open') open(a || (app.setLast || 'measure'), b || null);
  else if (verb === 'files') {
    if (a === 'open') { ui.files = { path: [], sort: ui.files.sort || { by: 'name', desc: false }, target: null }; open('usb', 'files'); }
    else if (a === 'go') { const e = stickEntry(b); if (!e) return;
      // (a folder opens; a file, its menu - the meter shows no file's contents)
      if (e.dir) { ui.files.path.push(b); ui.confirm = null; ui.set.menu = null; ui.set.page = 'files'; } else { ui.confirm = null; ui.set.menu = ui.set.menu === 'file|' + b ? null : 'file|' + b; } }
    // a column head: sorts by it (a name A to Z, a size largest first, a time newest first); again, the other way
    else if (a === 'sort') { const s = ui.files.sort; ui.files.sort = s.by === b ? { by: b, desc: !s.desc } : { by: b, desc: b !== 'name' }; }
    else if (a.startsWith('rename|')) { ui.files.target = a.slice(7); ui.set.menu = null; setAct('kb:fname'); }
    else if (a.startsWith('install|')) { ui.set.menu = null; toast('Install this update? The meter asks first, as it does today (demo)'); }
  }
  else if (verb === 'close') { cal.discard(); app.setLast = ui.set.sec; ui.set = null; ui.kb = null; ui.confirm = null; }
  else if (verb === 'sec') open(a);
  // the update's popup over the settings, on a tab: its notes from Updates' What's new; DOWNLOAD from its row
  else if (verb === 'upop') ui.upop = { tab: a || 'update' };
  else if (verb === 'older') ui.upop = { tab: 'update', old: +a };
  else if (verb === 'upd') updAct(a);
  else if (verb === 'dp') dpAct(a, b);
  else if (verb === 'tp') tpAct(a, b);
  else if (verb === 'page') open(ui.set.sec, a);
  // (in the stick's files BACK goes up a folder)
  else if (verb === 'back' && ui.set.page === 'files' && ui.files.path.length) { ui.files.path.pop(); ui.confirm = null; }
  // a crumb: the page it names (a folder of the stick: the path to it)
  else if (verb === 'crumb') { const [pg, d] = (a || '').split('|');
    if (pg === 'files') { ui.files.path = ui.files.path.slice(0, +d); ui.confirm = null; ui.set.page = 'files'; }
    else open(ui.set.sec, pg || null); }
  else if (verb === 'back') { const p = ui.set.page || '', st = /^calstep-(.+)$/.exec(p), rg = /^cal-([^-]+)-\d+$/.exec(p);
    open(ui.set.sec, st ? 'cal-' + st[1] : rg ? 'calf-' + CAL_CAT_OF(rg[1]) : usPageId(p) != null ? 'usens' : null); }
  // the user's sensors: their pages, the point popup (usens.js)
  else if (verb === 'us') usAct(a);
  // the calibration: a point measured (a 130 % place, again, one added), typed, back to the factory's,
  // the guided step's MEASURE and SAVE, the export
  else if (verb === 'cal') { const [op, ...p] = a.split('|'); ui.set.menu = null;
    if (op === 'xtalclear') { cal.xtal.yours = null; toast('The counter reads by the meter’s own figure'); }
    else if (op === 'pstep') toast(`${p[0]}: its page - the wiring, then MEASURE (as on the meter)`);
    else if (op === 'export') { cal.export(); toast(`Saved on the stick in ${cal.exported} (demo)`); }
    else if (op === 'measure' || op === 'again') { const [fn, r, i, ref] = p; cal.open(fn, +r, +ref, i === '' ? null : +i); open(ui.set.sec, `calstep-${fn}-${r}`); }
    else if (op === 'add') { const [fn, r] = p; cal.open(fn, +r); open(ui.set.sec, `calstep-${fn}-${r}`); }
    else if (op === 'edit') setAct('kb:' + p.join('|'));
    else if (op === 'undo') { const [fn, r, i, ref] = p; cal.undo(fn, +r, { i: i === '' ? null : +i, ref: +ref }); toast(i === '' ? 'Point removed' : 'The factory\u2019s point again'); }
    else if (op === 'run') cal.measure();
    // a range's values: MEASURE at one, LEAVE OUT / TAKE IN, USE a measurement, a value of the user's added
    else if (op === 'mv') { const [fn, r, at] = p; calPopOpen(fn, +r, +at); }
    // the measurement popup: its tabs, how it is made, MEASURE, OK, CANCEL; Edit from a measurement's menu
    else if (op === 'pedit') { const [fn, r, at, id] = p; calPopOpen(fn, +r, +at, +id); }
    else if (op === 'ptab') ui.cpop.tab = p[0];
    else if (op === 'phow') { const c = ui.cpop; if (c.phase !== 'run' && c.how !== p[0]) { c.how = p[0]; if (c.how === 'measured') c.phase = c.read ? 'done' : 'set'; } }
    else if (op === 'prun') Object.assign(ui.cpop, { phase: 'run', got: 0, counts: [] });
    else if (op === 'pok') { if (calPopCanOk(ui.cpop)) calPopOk(); }
    else if (op === 'pcancel') ui.cpop = null;
    else if (op === 'outon') { const [fn, r, at] = p, h = cal.hist(calKey(fn, +r)); h.out[String(+at)] = true; toast(`${cal.refText(fn, +r, +at)} inactive: the range reads between its neighbours`); }
    else if (op === 'usem') { const [fn, r, at, id] = p; cal.useAt(calKey(fn, +r), +at, id === 'f' ? 'f' : +id); toast(`${cal.refText(fn, +r, +at)} uses ${id === 'f' ? 'the factory\u2019s measurement' : 'that measurement'} now`); }
    else if (op === 'addv') { const [fn, r] = p, { fs } = cal.unit(fn, +r), gs = cal.groups(fn, +r);
      const at = [0.5, 0.15, 0.85, -0.5].map(x => x * fs).find(a => !gs.some(g => Math.abs(g.at - a) < 1e-9 * fs)) ?? 0.5 * fs; calPopOpen(fn, +r, at, null, true); }
    else if (op === 'save') { const { fn, r } = cal.step; cal.save(); open(ui.set.sec, `cal-${fn}-${r}`); toast('Point saved: this range reads by it now'); }
  }
  else if (verb === 'tog') {
    if (a === 'beeper') ui.beeper = !ui.beeper; else if (a === 'limits') ui.limitsoff = !ui.limitsoff;
    else if (a === 'remote') curAct('remote'); else c[a] = !c[a];
  }
  // the list under a row's button: its button again, or a touch beside it, shuts it
  else if (verb === 'menu') ui.set.menu = a && ui.set.menu !== a ? a : null;
  // a choice: of a few in the row, from the list under a button, or of a network on its page (which then goes back)
  else if (verb === 'pick') { c[a] = a === 'limSteady' ? +b : b; if (ui.set) ui.set.menu = null; if (a === 'ssid') { c.wifiOn = true; } if (a === 'tunit') sim.setTempUnit(b); limPreview(a, b); }
  else if (verb === 'theme') { app.pal = a; ui.set.menu = null; render(); }
  else if (verb === 'goto') { ui.set = null; ui.ttab = a; }
  else if (verb === 'kb') { const sp = kbSpec(a); ui.kb = { key: a, text: '', fresh: !!(sp.kind === 'si' || sp.cur), unit: sp.kind === 'si' ? sp.cur.u : '', neg: sp.kind === 'si' ? sp.cur.v < 0 : !!sp.neg, signed: false, shift: false, err: '' }; }
  else if (verb === 'key') kbKey(a, b);
  else if (verb === 'arm') {
    if (ui.confirm === a) { ui.confirm = null;
      if (a === 'forget') { c.ssid = ''; c.psk = ''; c.wifiOn = false; toast('Network forgotten'); }
      // a file goes, or a folder with what is in it; the page goes back to the folder it was in
      // a thing of the folder goes (a folder with what is in it)
      else if (a.startsWith('fdel|')) { const name = a.slice(5), d = stickDir(); d.kids = d.kids.filter(k => k.name !== name); ui.set.menu = null; toast(`Deleted: ${name}`); }
      else if (a === 'calreset') { const m = /^cal-([^-]+)-(\d+)$/.exec(ui.set.page); cal.resetAll(m[1], +m[2]); toast('Every value uses the factory\u2019s measurement again; yours stay listed'); }
      else if (a.startsWith('caldel|')) { const [, fn, r, at, id] = a.split('|'); cal.delAt(calKey(fn, +r), +id); ui.set.menu = null; toast(`${cal.refText(fn, +r, +at)}: the measurement is deleted`); }
      else toast({ restart: 'The meter restarts (demo)', down: 'The meter shuts down to standby (demo)', reset: 'Every setting is back to its default (demo)' }[a]); }
    else { ui.confirm = a; clearTimeout(app.confirmT); app.confirmT = setTimeout(() => { ui.confirm = null; }, 3000); }
  }
  else if (verb === 'cmd') {
    if (a === 'apply') { ui.applied = netNow(); ui.wifi = c.wifiOn && c.ssid ? (ui.nets.find(n => n[0] === c.ssid) || [0, 2])[1] : null; toast('Network settings applied'); }
    else if (a === 'discard') { const was = JSON.parse(ui.applied); NETKEYS.forEach((key, i) => { c[key] = was[i]; }); }
    else if (a === 'eject') curAct('eject');
    else if (a === 'check') toast(ui.update ? 'Version 0.0.7 is on offer' : 'Checked: 0.0.6 is the newest (demo)');
    else if (a === 'download') curAct('install');
    else if (a === 'whatsnew') ui.upop = { tab: 'notes' };
    else if (a === 'rescan') toast('Looking for networks (demo)');
    else toast({ usbupdate: 'The files on the stick open here (the firmware has its own browser)', save: 'Settings saved to the stick (not in the firmware yet)', load: 'Settings loaded from the stick (not in the firmware yet)',
      selftest: 'Self-test (not in the firmware yet)', licences: 'The licences open here (not in the firmware yet)' }[a] || a);
  }
}
// a keyboard's key. The first key replaces what stood there; a unit's key picks the unit and keeps the number; OK
// takes the value when it is one the field can hold, and says why not otherwise
function kbKey(a, b) {
  const k = ui.kb, sp = k && kbSpec(k.key); if (!sp) return;
  // (a new number starts without the old one's sign, unless the sign's key was touched; an offset's sign is its own)
  const start = () => { if (k.fresh) { k.text = ''; k.fresh = false; if (sp.kind === 'si' && !k.signed) k.neg = false; } k.err = ''; };
  const max = sp.kind === 'mask' ? [...sp.mask].filter(ch => ch === '_').length : sp.kind === 'text' ? 63 : sp.kind === 'num' ? 15 : 12;
  if (a === 'cancel') ui.kb = null;
  else if (a === 'del') { if (k.fresh) start(); else k.text = k.text.slice(0, -1); k.err = ''; }
  else if (a === 'sign') { k.neg = !k.neg; k.signed = true; k.err = ''; }
  else if (a === 'shift') k.shift = !k.shift;
  else if (a === 'unit') { if (k.fresh) { k.text = siNum(Math.abs(sp.cur.v) / siScale(sp.cur.u)); k.fresh = false; } k.unit = b; k.err = ''; }
  else if (a === 'dot') { start(); if (sp.kind === 'num' || !k.text.includes('.')) k.text = (k.text || (sp.kind === 'si' ? '0' : '')) + '.'; }
  else if (a === 'ch') { start(); if (k.text.length < max) k.text += String.fromCharCode(+b); k.shift = false; }
  else if (a === 'ok') {
    const t = k.fresh ? (sp.kind === 'si' ? siNum(Math.abs(sp.cur.v) / siScale(sp.cur.u)) : sp.cur) : k.text;
    if (sp.kind === 'si') { const v = (k.neg ? -1 : 1) * parseFloat(t) * siScale(k.unit);
      if (!isFinite(v)) k.err = 'type a number';
      else if (v < sp.min - 1e-12) k.err = `at least ${siAuto(sp.min, sp.units)}`;
      else if (v > sp.max + 1e-12) k.err = `at most ${siAuto(sp.max, sp.units)}`;
      else { sp.set({ v, u: siUnit(v, sp.units) }); ui.kb = null; if (k.key !== 'limsteady') sim.clearStats(); } }
    else if (sp.kind === 'mask' && t.length < max) k.err = sp.hint;
    else if (sp.ok && !sp.ok(t)) k.err = sp.kind === 'mask' ? 'no such ' + (k.key === 'utc' ? 'offset' : sp.name.toLowerCase()) : sp.hint;
    else { sp.set(t, k.neg); ui.kb = null; if (k.key === 'ssid') setAct('back'); }
  }
  else if (/^\d$/.test(a)) { start(); if (k.text.length < max) k.text += a; }
}

// ---------------------------------------------------------------- bar graphs: every frame, from the latest conversion
function updateBars() {
  const last = sim.last, ol = last !== null && isNaN(last);
  for (const el of app.bars) {
    const kind = el.dataset.bar;
    if (kind === 'cont') {   // the fill from zero, the limits as lines with their values, the over-range at the ends
      const fs = sim.r()[0], lim = sim.limits(), on = !ui.limitsoff;
      const z = el._z || (el._z = { area: el.querySelector('[data-area]'), l: el.querySelector('[data-zl=lo]'), h: el.querySelector('[data-zl=hi]'), f: [...el.querySelectorAll('[data-f]')], ll: el.querySelector('[data-lim=lo]'), lh: el.querySelector('[data-lim=hi]') });
      const or = +el.dataset.or || 1, span = or * fs;   // the scale runs to ±span: full scale plus the over-range
      const W = z.area.clientWidth, X = v => (clamp(v / span, -1, 1) + 1) / 2 * W, x0 = X(lim.lo), x1 = X(lim.hi);
      const where = last === null ? '' : ol || last > lim.hi ? 'hi' : last < lim.lo ? 'lo' : 'pass';
      const rs = sim.f().ranges, nat = v => { const r = rs.find(q => Math.abs(v) <= q[0] * 1.0001) || rs[rs.length - 1]; return +(v * r[2]).toPrecision(3) + ' ' + r[1]; };
      // a limit's label: the number centred on its line and the unit hung after it (hang); outside the window the whole text
      const put = (lab, text, mode, x) => {
        const m = mode !== 'plain' && text.match(/^(-?)([\d.]+) (\S+)$/), html = m ? `${m[1] ? `<span class="lzs">${m[1]}</span>` : ''}${m[2]}<span class="lzu">${m[3]}</span>` : text;
        if (lab._h !== html) { lab._h = html; lab.innerHTML = html; }
        lab.classList.toggle('hang', mode === 'centre');
        lab.style.left = x + 'px'; lab.style.transform = mode === 'centre' ? 'translateX(-50%)' : mode === 'before' ? 'translateX(-100%)' : '';
      };
      z.l.style.display = z.h.style.display = on ? '' : 'none';
      if (on && (lim.lo >= span || lim.hi <= -span)) {   // the whole window past one end: one label at that end with an arrow
        const hi = lim.lo >= span; z.l.style.display = 'none';
        put(z.h, hi ? `${nat(lim.lo)} \u2013 ${nat(lim.hi)} \u25B8` : `\u25C2 ${nat(lim.lo)} \u2013 ${nat(lim.hi)}`, hi ? 'before' : 'after', hi ? x1 : x0);
      } else if (on) {
        // each number centred on its line; when the two would touch, both go outside the window, one each side, whole
        put(z.l, nat(lim.lo), 'centre', x0); put(z.h, nat(lim.hi), 'centre', x1);
        const full = e => e.offsetWidth + (e.querySelector('.lzu') ? e.querySelector('.lzu').offsetWidth : 0);
        if (x1 - x0 <= (full(z.l) + full(z.h)) / 2 + 8) { put(z.l, nat(lim.lo), 'before', x0); put(z.h, nat(lim.hi), 'after', x1); }
        if (lim.hi > span) put(z.h, nat(lim.hi) + ' \u25B8', 'plain', x1), z.h.style.transform = 'translateX(-100%)';
        if (lim.lo < -span) put(z.l, '\u25C2 ' + nat(lim.lo), 'plain', x0);
      }
      // the fill from zero to the reading: blue on PASS; on FAIL a quieter red, so the FAIL button stays the one loud signal
      const pieces = [];
      if (last !== null && ol) pieces.push([-span, span, 'var(--danger)']);
      else if (last !== null) {
        const a = clamp(Math.min(0, last), -span, span), b = clamp(Math.max(0, last), -span, span);
        pieces.push([a, b, on && where !== 'pass' ? 'color-mix(in srgb, var(--fail) 72%, var(--unlit))' : 'var(--fill)']);
      }
      z.f.forEach((d, i) => { const p = pieces[i]; if (!p) { d.style.display = 'none'; return; } d.style.display = 'block'; d.style.left = X(p[0]) + 'px'; d.style.width = Math.max(0, X(p[1]) - X(p[0])) + 'px'; d.style.background = p[2]; });
      // the limits as lines across the track; none for a limit past the scale's end (min and max live on the trend)
      for (const [d, v] of [[z.ll, lim.lo], [z.lh, lim.hi]]) { const show = on && Math.abs(v) < span; d.style.display = show ? 'block' : 'none'; if (show) { d.style.left = (X(v) - 1) + 'px'; d.classList.toggle('on', where === 'pass'); } }
    }
  }
}

// The Limits tab's window ruler, every frame: the window in the middle two thirds (a quarter of its width either side;
// limits alike: a window 2 % of their value wide around them), on whole pixels; the needle on the newest reading, or
// an arrow at the end it is past (none for an overload or no reading); the lowest and highest parts judged since Clear
function updateRuler() {
  const el = app.root.querySelector('[data-ruler]'); if (!el) return;
  const z = el._z || (el._z = { zones: [...el.querySelectorAll('.rz')], lims: [...el.querySelectorAll('.rlim')], needle: el.querySelector('.rneedle'), mm: el.querySelector('.rmm'), pin: el.querySelector('.rpin') });
  const l = sim.limits(), lo = Math.min(l.lo, l.hi), hi = Math.max(l.lo, l.hi), W = el.clientWidth, p = sim.stats.parts, x = sim.last;
  const c = (lo + hi) / 2, h = hi > lo ? (hi - lo) / 2 : Math.abs(c) * 0.01 || sim.r()[0] * 0.01;
  const X = v => (v - (c - 1.5 * h)) / (3 * h) * W, xl = Math.round(X(lo)), xh = Math.round(X(hi));
  const put = (e, left, width, bg) => { e.style.display = 'block'; e.style.left = left + 'px'; if (width !== undefined) e.style.width = width + 'px'; if (bg) e.style.background = bg; };
  const quiet = 'color-mix(in srgb, var(--unlit) 45%, var(--bg))';
  put(z.zones[0], 0, xl, quiet); put(z.zones[1], xl, xh - xl, 'var(--unlit)'); put(z.zones[2], xh, W - xh, quiet);
  put(z.lims[0], xl - 1); put(z.lims[1], xh - 1);
  const has = x !== null && !isNaN(x), at = has ? X(x) : NaN;
  z.needle.style.display = has && at >= 0 && at <= W ? 'block' : 'none';
  if (z.needle.style.display === 'block') z.needle.style.left = (Math.round(at) - 1) + 'px';
  z.pin.style.display = has && (at < 0 || at > W) ? 'block' : 'none';
  if (has && at > W) { z.pin.style.left = (W - 8) + 'px'; z.pin.style.transform = ''; }
  else if (has && at < 0) { z.pin.style.left = '0px'; z.pin.style.transform = 'scaleX(-1)'; }
  if (p.pass + p.low + p.high) { const a = Math.round(clamp(X(p.min), 0, W)), b = Math.round(clamp(X(p.max), 0, W)); put(z.mm, a, Math.max(2, b - a)); }
  else z.mm.style.display = 'none';
}

// ---------------------------------------------------------------- charts
function niceStep(span, n) { const raw = span / n, p = Math.pow(10, Math.floor(Math.log10(raw))), m = raw / p; return (m < 1.5 ? 1 : m < 3 ? 2 : m < 7 ? 5 : 10) * p; }
function columns(h, t0, t1, ncol) {
  const cols = new Array(ncol);
  const dt = (t1 - t0) / ncol;
  for (let i = 0; i < h.len; i++) {
    const k = (h.head - 1 - i + HN) % HN, t = h.t[k];
    if (t < t0) break;
    if (t > t1) continue;
    const c = Math.min(ncol - 1, Math.floor((t - t0) / dt));
    const x = h.v[k];
    let col = cols[c];
    if (!col) col = cols[c] = { min: Infinity, max: -Infinity, sum: 0, sq: 0, n: 0, ol: false };
    if (isNaN(x)) { col.ol = true; continue; }
    col.min = Math.min(col.min, x); col.max = Math.max(col.max, x); col.sum += x; col.sq += x * x; col.n++;
  }
  for (const col of cols) if (col && col.n) { col.mean = col.sum / col.n; col.sd = col.n > 1 ? Math.sqrt(Math.max(0, col.sq / col.n - col.mean * col.mean)) : 0; }
  return cols;
}
function yRange(cols) {
  let lo = Infinity, hi = -Infinity;
  for (const c of cols) if (c && c.n) { lo = Math.min(lo, c.min); hi = Math.max(hi, c.max); }
  const count = Math.pow(10, -sim.decimals()) / sim.r()[2];
  if (!isFinite(lo)) { lo = -sim.r()[0]; hi = sim.r()[0]; }
  const minSpan = 40 * count;
  if (hi - lo < minSpan) { const m = (hi + lo) / 2; lo = m - minSpan / 2; hi = m + minSpan / 2; }
  const pad = (hi - lo) * 0.1; lo -= pad; hi += pad;
  const step = niceStep(hi - lo, 4);
  return { lo: Math.floor(lo / step) * step, hi: Math.ceil(hi / step) * step, step };
}
function drawTrend(c) {
  const { g, w, h, o } = c, col = app.col;
  // the 2nd measurement while it is off: its frame's dotted grid, no trace and no labels
  if (o.empty) { g.clearRect(0, 0, w, h); dotLattice(g, [0, 1, 2, 3, 4, 5, 6].map(k => Math.min(w - 1, Math.round(k * w / 6))), [0, Math.round(h / 2), h - 1]); return null; }
  const hist = o.second ? sim.hist2 : sim.hist, win = sim.view.window, end = sim.view.end, t0 = end - win;
  const ncol = Math.max(10, Math.floor(w));
  const cols = columns(hist, t0, end, ncol);
  const sc = o.second ? 1 : sim.r()[2], dec = o.second ? 3 : sim.decimals();
  let yr;
  if (o.second) { let lo = Infinity, hi = -Infinity; for (const cc of cols) if (cc && cc.n) { lo = Math.min(lo, cc.min); hi = Math.max(hi, cc.max); } if (!isFinite(lo)) { lo = 0; hi = 4; } const p = (hi - lo) * 0.12 + 0.01; const st = niceStep(hi - lo + 2 * p, 4); yr = { lo: Math.floor((lo - p) / st) * st, hi: Math.ceil((hi + p) / st) * st, step: st }; }
  else yr = yRange(cols);
  const Y = v => h - (v - yr.lo) / (yr.hi - yr.lo) * h, X = i => i * w / ncol;
  g.clearRect(0, 0, w, h);
  // the second measurement's trace in the text colour, like its value: the reading's colour stays the main reading's
  const color = o.second ? col.text : col.plot;
  {   // a dotted lattice: vertical lines on round times before now (1-2-5 steps) and the frame's two edges, a line on each
      // step of the value scale; the dots of every line fall on one grid, a dot on each crossing
    const xs = [0, ...timeTicks(win).map(t => Math.round(w - t / win * w)).filter(x => x > 2 && x < w - 3), w - 1].sort((a, b) => a - b);
    const ys = []; for (let v = yr.lo; v <= yr.hi + yr.step * 0.01; v += yr.step) ys.push(Math.max(0, Math.min(h - 1, Math.round(Y(v)))));
    ys.sort((a, b) => a - b);
    dotLattice(g, xs, ys);
  }
  {   // the band: each column's lowest to its highest reading
    g.fillStyle = color; g.globalAlpha = 0.22; g.beginPath();
    const flush = (from, to) => { if (to < from) return; g.moveTo(X(from), Y(cols[from].max)); for (let i = from; i <= to; i++) g.lineTo(X(i) + w / ncol, Y(cols[i].max)); for (let i = to; i >= from; i--) g.lineTo(X(i), Y(cols[i].min)); g.closePath(); };
    let start = -1;
    for (let i = 0; i <= ncol; i++) { const ok = i < ncol && cols[i] && cols[i].n; if (ok && start < 0) start = i; if (!ok && start >= 0) { flush(start, i - 1); start = -1; } }
    g.fill(); g.globalAlpha = 1;
  }
  if (!o.second && sim.stats && sim.stats.n) {   // one standard deviation either side of the average as a band, and the average's line, under the trace
    const st = sim.stats, sd = st.n > 1 ? Math.sqrt(st.m2 / (st.n - 1)) : 0, ya = Y(st.mean + sd), yb = Y(st.mean - sd);
    g.fillStyle = col.text; g.globalAlpha = 0.07; g.fillRect(0, Math.min(ya, yb), w, Math.abs(yb - ya));
    g.globalAlpha = 0.6; g.fillRect(0, Math.round(Y(st.mean)) - 0.75, w, 1.5); g.globalAlpha = 1;
  }
  g.strokeStyle = color; g.lineWidth = 2; g.lineJoin = 'round'; g.beginPath();
  let pen = false;
  for (let i = 0; i < ncol; i++) {
    const cc = cols[i]; if (!cc || !cc.n) { pen = false; continue; }
    const x = X(i) + w / ncol / 2, y = Y(cc.mean);
    if (!pen) { g.moveTo(x, y); pen = true; } else g.lineTo(x, y);
  }
  g.stroke();
  g.fillStyle = col.danger;   // overloads: a red tick at the top
  for (let i = 0; i < ncol; i++) if (cols[i] && cols[i].ol) g.fillRect(X(i), 0, Math.max(2, w / ncol), 5);
  // looking back: the trend says so, and how to return
  if (!sim.view.live) { const t = 'Looking back: double-tap for now'; g.fillStyle = col.warn; g.font = `500 12px ${app.font}`; g.fillText(t, w - g.measureText(t).width - 8, 14); }
  // the scale's unit follows its span (old readings from a higher range keep the numbers short: V, not 1000000 mV)
  let usc = sc, uu = o.second ? 'V' : sim.r()[1];
  if (!o.second) { const amax = Math.max(Math.abs(yr.lo), Math.abs(yr.hi)), opts = [...new Map(sim.f().ranges.map(q => [q[2], q[1]])).entries()].sort((a, b) => b[0] - a[0]);
    const pick = opts.find(([k]) => amax * k < 10000) || opts[opts.length - 1]; if (pick[0] < sc) { usc = pick[0]; uu = pick[1]; } }
  return { lo: yr.lo * usc, hi: yr.hi * usc, step: yr.step * usc, dec: o.second ? 2 : Math.max(0, dec - 1), win, unit: uu, ph: h, pw: w, blo: yr.lo, bhi: yr.hi,
    tticks: timeTicks(win).map(t => ({ t, x: w - t / win * w })).filter(q => q.x > -0.5 && q.x < w - 3) };   // a tick on the left edge is labelled too
}
// the marks right of the plot, on the plot's own scale; values pushed apart when they would touch, the arrows stay true
function placeMarks(c, r) {
  const p = c.panel; if (!p) return;
  const q = p._mk || (p._mk = { a: Object.fromEntries(['max', 'avg', 'min'].map(k => [k, p.querySelector(`[data-mk=${k}]`)])), l: Object.fromEntries(['max', 'avg', 'min'].map(k => [k, p.querySelector(`[data-mkl=${k}]`)])), sd: p.querySelector('[data-mkl=sd]') });
  const st = sim.stats, on = st && st.n > 0 && r && r.bhi !== undefined;
  for (const el of [...Object.values(q.a), ...Object.values(q.l), q.sd]) if (el) el.style.display = on ? 'block' : 'none';
  if (!on) return;
  const h = r.ph, Y = v => clamp(h - (v - r.blo) / (r.bhi - r.blo) * h, 0, h);
  const ys = { max: Y(st.max), avg: Y(st.mean), min: Y(st.min) };
  const raw = v => h - (v - r.blo) / (r.bhi - r.blo) * h, val = { max: st.max, avg: st.mean, min: st.min };
  for (const k of ['max', 'avg', 'min']) { q.a[k].style.top = (ys[k] - 5) + 'px'; const y = raw(val[k]); q.a[k].classList.toggle('out', y < -0.5 || y > h + 0.5); }   // hollow: off the scale
  // sigma in the strip too, level with the band's top edge; the four labels push apart in their order, the arrows stay true
  const sdv = st.n > 1 ? Math.sqrt(st.m2 / (st.n - 1)) : 0; if (q.sd) { ys.sd = Y(st.mean + sdv); q.l.sd = q.sd; }
  const order = Object.keys(ys).sort((a, b) => ys[a] - ys[b]), at = {};
  order.forEach((k, i) => { at[k] = i ? Math.max(ys[k], at[order[i - 1]] + 15) : Math.max(ys[k], 7); });
  const over = at[order[order.length - 1]] - h - 4; if (over > 0) order.forEach(k => { at[k] -= over; });
  for (const k of order) q.l[k].style.top = at[k] + 'px';
}
// round times before now for a time axis: a 1-2-5 step (or 15/20/30 s, whole minutes, hours) giving 3 to 7 ticks
function timeTicks(win) {
  const steps = [1, 2, 5, 10, 15, 20, 30, 60, 120, 300, 600, 900, 1200, 1800, 3600, 7200, 14400, 21600, 43200, 86400];
  const step = steps.find(s => win / s <= 7) || steps[steps.length - 1], out = [];
  for (let t = step; t <= win + 1e-6; t += step) out.push(t);
  return out;
}
function histValues(sinceT) {
  const h = sim.hist, out = [];
  for (let i = 0; i < h.len; i++) { const k = (h.head - 1 - i + HN) % HN; if (h.t[k] < sinceT) break; if (!isNaN(h.v[k])) out.push(h.v[k]); }
  return out;
}
// a dotted lattice: the dots of every line fall on one grid, a dot on each crossing (xs, ys in canvas pixels)
function dotLattice(g, xs, ys) {
  const dot = (x, y) => g.fillRect(Math.round(x), Math.round(y), 1, 1), along = (a, b, f) => { const n = Math.max(1, Math.round((b - a) / 7)); for (let j = 0; j <= n; j++) f(a + (b - a) * j / n); };
  g.fillStyle = app.col.dim; g.globalAlpha = 0.5;
  for (const y of ys) for (let i = 0; i + 1 < xs.length; i++) along(xs[i], xs[i + 1], x => dot(x, y));
  for (const x of xs) for (let i = 0; i + 1 < ys.length; i++) along(ys[i], ys[i + 1], y => dot(x, y));
  g.globalAlpha = 1;
}
function drawHist(c) {
  const { g, w, h } = c, col = app.col, sc = sim.r()[2], dec = sim.decimals();
  const vals = histValues(sim.stats.since);
  g.clearRect(0, 0, w, h);
  const yr = yRange([{ n: 1, min: vals.length ? Math.min(...vals) : -sim.r()[0], max: vals.length ? Math.max(...vals) : sim.r()[0] }]), lo = yr.lo, hi = yr.hi;
  const nb = 48, bins = new Array(nb).fill(0);
  for (const x of vals) { const b = Math.floor((x - lo) / (hi - lo) * nb); if (b >= 0 && b < nb) bins[b]++; }
  const mx = Math.max(1, ...bins);
  // the side scale in percent of the readings: the shape settles and the scale stops rescaling as the readings pile up.
  // Its top is a step of a ladder with whole halves; it goes up as soon as a bar passes it and comes down only once the
  // tallest bar is well under the step below (so it never flickers between two steps).
  const total = Math.max(1, vals.length), PLAD = [1, 2, 4, 6, 8, 10, 12, 16, 20, 30, 40, 50, 60, 80, 100];
  const share = mx / total * 100, need = PLAD.find(t => t >= share - 1e-9) || 100, i = PLAD.indexOf(c._ptop);
  const ptop = !c._ptop || need > c._ptop || (i > 0 && share < 0.8 * PLAD[i - 1]) ? need : c._ptop; c._ptop = ptop;
  const ntop = ptop / 100 * total;   // the top in readings
  // the lattice at quarters of the values, halves of the scale
  dotLattice(g, [0, 1, 2, 3, 4].map(k => Math.min(w - 1, Math.round(k * w / 4))), [0, Math.round(h / 2), h - 1]);
  const HX = v => (v - lo) / (hi - lo) * w;
  if (sim.stats && sim.stats.n > 1) {   // one standard deviation either side of the average as a band, under the bars
    const st = sim.stats, sd = Math.sqrt(st.m2 / (st.n - 1)); g.fillStyle = col.text; g.globalAlpha = 0.07;
    const a = clamp(HX(st.mean - sd), 0, w), b = clamp(HX(st.mean + sd), 0, w); g.fillRect(a, 0, b - a, h); g.globalAlpha = 1;
  }
  g.fillStyle = col.plot; g.globalAlpha = 0.8;
  for (let b = 0; b < nb; b++) { if (!bins[b]) continue; const x = b * w / nb, len = bins[b] / ntop * h; g.fillRect(x + 1, h - len, Math.max(1, w / nb - 2), len); }
  g.globalAlpha = 1;
  {   // over the bars: the average as a grey line, the limits as the bar graph's lines, each where it falls on the scale
    const st = sim.stats, lim = sim.limits();
    if (st && st.n) { const x = HX(st.mean); if (x >= 0 && x <= w) { g.fillStyle = col.text; g.globalAlpha = 0.6; g.fillRect(Math.round(x) - 0.75, 0, 1.5, h); g.globalAlpha = 1; } }
    if (!ui.limitsoff) for (const v of [lim.lo, lim.hi]) { const x = HX(v); if (x < 0 || x > w) continue; g.fillStyle = col.bg; g.fillRect(Math.round(x) - 2, 0, 4, h); g.fillStyle = col.lim; g.fillRect(Math.round(x) - 1, 0, 2, h); }
  }
  if (!vals.length) { g.fillStyle = col.dim; g.font = `500 14px ${app.font}`; g.fillText('no readings since Clear', 10, 20); }
  return { lo: lo * sc, hi: hi * sc, dec: Math.max(0, dec - 1), win: sim.view.window, unit: sim.r()[1], hist: true, ntop: ptop, ph: h };
}
function axisLabels(c, r) {
  if (!r || !c.panel) return;
  // the scale's values with as many decimals as the step needs, the same on every tick; its unit over them
  for (const el of c.panel.querySelectorAll('[data-v=ytk]')) { const v = r.lo + (r.step || 1) * (+el.dataset.k + 1); if (v >= r.hi - (r.step || 1) * 0.01 || !r.ph) { el.style.display = 'none'; continue; } el.style.display = ''; setText(el, v.toFixed(Math.max(0, Math.min(4, Math.ceil(-Math.log10(r.step || 1) - 1e-9))))); el.style.top = (r.ph - (v - r.lo) / (r.hi - r.lo) * r.ph - 7) + 'px'; }
  for (const el of c.panel.querySelectorAll('[data-v=tunit]')) setText(el, r.unit);
  // the time labels on the round ticks, t at the right edge; seconds up to 3 min, then minutes
  if (r.tticks) {
    const spans = [...c.panel.querySelectorAll('[data-v=tx][data-dyn]')];
    const tl = t => r.win <= 180 ? `-${t} s` : t % 60 ? `-${(t / 60).toFixed(1)} min` : t % 3600 || t < 7200 ? `-${t / 60} min` : `-${t / 3600} h`;
    const items = [{ x: r.pw, l: 't' }, ...r.tticks.map(q => ({ x: q.x, l: tl(q.t) }))];
    // each centred on its line by its digits alone: the minus and the unit hang outside the centring
    spans.forEach((el, i) => { const it = items[i]; if (!it) { el.style.display = 'none'; return; } el.style.display = ''; const html = hangNum(it.l); if (el._h !== html) { el._h = html; el.innerHTML = html; }
      el.style.width = 'auto'; el.style.transform = 'translateX(-50%)'; el.style.whiteSpace = 'nowrap'; el.style.left = (+el.dataset.x0 + it.x) + 'px'; });
  }
  // the histogram: values along the bottom at quarters, with the decimals their step needs, the unit hung after each
  // value but 0's, like the bar graph's scale; up the side the scale's middle alone (0 is the value scale's line, the top
  // line carries the unit)
  if (r.hist) {
    const q = (r.hi - r.lo) / 4, d = Math.max(0, Math.min(4, Math.ceil(-Math.log10(q || 1) - 1e-9)));
    for (const el of c.panel.querySelectorAll('[data-v=hx]')) { const t = (r.lo + q * +el.dataset.k).toFixed(d), html = hangNum(+t !== 0 ? `${t} ${el.dataset.unit}` : t); if (el._h !== html) { el._h = html; el.innerHTML = html; } }
    for (const el of c.panel.querySelectorAll('[data-v=hy]')) { const k = +el.dataset.k; if (!r.ntop || k !== 1) { el.style.display = 'none'; continue; }
      el.style.display = ''; setText(el, String(r.ntop * k / 2)); el.style.top = (r.ph * (1 - k / 2) - 7) + 'px'; }
  }
}
function drawCharts() {
  for (const c of app.charts) {
    if (c.kind === 'uscurve') { drawUsCurve(c); continue; }
    const r = c.kind === 'hist' ? drawHist(c) : drawTrend(c);
    axisLabels(c, r);
    if (c.panel && c.panel.querySelector('[data-mk]')) placeMarks(c, r);
  }
}

// ---------------------------------------------------------------- gestures on the trend: drag to pan, wheel or pinch to zoom, double tap for live
function bindGestures(c) {
  const pts = new Map();
  const xOf = e => { const r = c.cv.getBoundingClientRect(); return (e.clientX - r.left) * c.w / r.width; };
  c.cv.style.touchAction = 'none';
  c.cv.addEventListener('pointerdown', e => {
    c.cv.setPointerCapture(e.pointerId); pts.set(e.pointerId, { x: xOf(e), x0: xOf(e), t: performance.now() });
    app.drag = { end0: sim.view.end, win0: sim.view.window, moved: false, d0: null };
    if (pts.size === 2) { const [a, b] = [...pts.values()]; app.drag.d0 = Math.abs(a.x - b.x); }
  });
  c.cv.addEventListener('pointermove', e => {
    const p = pts.get(e.pointerId); if (!p || !app.drag) return;
    p.x = xOf(e);
    if (pts.size === 2 && app.drag.d0) {
      const [a, b] = [...pts.values()], d = Math.max(10, Math.abs(a.x - b.x));
      sim.view.window = clamp(app.drag.win0 * app.drag.d0 / d, 3, 600); app.drag.moved = true; return;
    }
    const dx = p.x - p.x0;
    if (Math.abs(dx) > 6 || app.drag.moved) {
      app.drag.moved = true;
      const oldest = sim.hist.len ? sim.hist.t[(sim.hist.head - sim.hist.len + HN) % HN] : sim.now;
      sim.view.live = false;
      sim.view.end = clamp(app.drag.end0 - dx * sim.view.window / c.w, Math.min(sim.now, oldest + Math.min(5, sim.view.window * 0.1)), sim.now);
      if (sim.view.end >= sim.now - 0.05) sim.view.live = true;
    }
  });
  const up = e => {
    const p = pts.get(e.pointerId); pts.delete(e.pointerId);
    if (!app.drag) return;
    if (!app.drag.moved && p && pts.size === 0) {
      const now = performance.now();
      if (c.lastTap && now - c.lastTap < 320) { sim.goLive(); c.lastTap = 0; }
      else c.lastTap = now;
    }
    if (pts.size === 0) { app.drag = null; sim.touch(); }
  };
  c.cv.addEventListener('pointerup', up); c.cv.addEventListener('pointercancel', up);
  c.cv.addEventListener('wheel', e => { e.preventDefault(); sim.view.window = clamp(sim.view.window * (e.deltaY > 0 ? 1.15 : 1 / 1.15), 3, 600); }, { passive: false });
}

// ---------------------------------------------------------------- the curtain's messages and actions
// an event for the message list; one like the last merges into it with a count
function pushMsg(sev, text, o = {}) {
  const last = ui.msgs[ui.msgs.length - 1], now = Date.now();
  ui.msgs = last && last.text === text ? [...ui.msgs.slice(0, -1), { ...last, n: last.n + 1, t: now }] : [...ui.msgs, { sev, text, t: now, t0: now, n: 1, ...o }];
}
const logCount = () => Math.max(0, Math.floor((sim.now - (app.logT0 ?? sim.now)) * RATES[sim.rate].per));
function curAct(k) {
  if (k === 'lock') { ui.touchlock = true; curtain.target = 0; toast('Touch is locked: hold the handle for 2 s to unlock'); }
  // the curtain closes first, so it is never in the picture
  // (a screenshot and a log go to a USB stick: without one the tiles say so and do nothing)
  else if (k === 'shot') { if (!ui.usb) toast('No USB stick: a screenshot goes to one'); else { curtain.target = 0; setTimeout(() => { pushMsg('info', 'Screenshot saved: 2026-12-12_140502.png', { pane: 'usb' }); toast('Screenshot saved: 2026-12-12_140502.png'); }, 500); } }
  else if (k === 'log') { if (ui.logging) { pushMsg('info', `Logging stopped: ${logCount()} readings in 2026-12-12_140502.csv`, { pane: 'usb' }); ui.logging = false; } else if (!ui.usb) toast('No USB stick: a log goes to one'); else { ui.logging = true; app.logT0 = sim.now; } }
  // blocking control ends a remote user's control; viewing stays
  else if (k === 'remote') { ui.remoteCtl = !ui.remoteCtl; if (!ui.remoteCtl && ui.remote) { ui.remote = false; pushMsg('info', 'Remote control ended: control is blocked'); } }
  else if (k.startsWith('pane:')) { const p = k.slice(5); ui.pane = ui.pane === p ? null : p; ui.confirm = null; }
  else if (k === 'close') { ui.pane = null; ui.confirm = null; }
  else if (k === 'clear') ui.msgs = [];
  // TAKE BACK blocks remote control, as the tile does: watching stays
  else if (k === 'takeback') { ui.remote = false; ui.remoteCtl = false; pushMsg('info', 'Control is back at the meter: remote control is blocked', { pane: 'network' }); }
  else if (k === 'identoff') ui.ident = false;
  else if (k === 'install') toast('The update downloads and asks before it installs (demo)');
  else if (k === 'whatsnew') ui.upop = { tab: 'notes' };
  else if (k === 'check') toast('Checked: 0.0.6 is the newest (demo)');
  else if (k === 'files') setAct('files:open');
  else if (k === 'eject') { if (ui.logging) { pushMsg('info', `Logging stopped: ${logCount()} readings in 2026-12-12_140502.csv`, { pane: 'usb' }); ui.logging = false; } ui.usb = false; pushMsg('info', 'USB stick ejected: it is safe to remove', { pane: 'usb' }); }
  else if (k === 'menu') setAct('open');
  else if (k === 'netset') setAct('open:network');
  else if (k === 'setclock') setAct('open:time');
  // power: the first tap arms the button for 3 s, the second acts
  else if (k.startsWith('power:')) { const w = k.slice(6);
    if (ui.confirm === w) { ui.confirm = null; toast(w === 'restart' ? 'The meter restarts (demo)' : 'The meter shuts down to standby (demo)'); }
    else { ui.confirm = w; clearTimeout(app.confirmT); app.confirmT = setTimeout(() => { ui.confirm = null; }, 3000); } }
}
// a notice for 2.2 s; a redraw in that time (an action that also changed the state) keeps it: render() puts it back
function toast(t) { const el = $('toast'); if (!el) return; el.textContent = t; el.classList.add('on'); app.toastMsg = t; app.toastUntil = performance.now() + 2200;
  clearTimeout(app.toastT); app.toastT = setTimeout(() => { const e2 = $('toast'); if (e2) e2.classList.remove('on'); }, 2200); }
// ---------------------------------------------------------------- buttons
// The power menu: SHUT DOWN and RESTART act at once (the menu is the question), CANCEL and a tap outside close it.
function powerAct(k) {
  ui.power = false;
  if (k === 'down') toast('The meter shuts down to standby (demo)');
  else if (k === 'restart') toast('The meter restarts (demo)');
}
// The update's popup: its tabs; LATER keeps it on offer (Settings > Updates and its dot say so), CLOSE leaves an older
// version; DOWNLOAD fetches it and the meter asks before it installs. A tap on the dimmed screen around it does nothing.
function updAct(k) {
  if (k.startsWith('tab:')) { if (ui.upop) ui.upop.tab = k.slice(4); }
  else if (k === 'later') { const offer = updOf() === UPD; ui.upop = null; if (offer) toast(`${UPD.v} stays on offer: Settings > Updates`); }
  else if (k === 'download') { const u = updOf(); ui.upop = null; toast(`Downloading ${u.v} (${u.size}); it asks before it installs (demo)`); }
}
// The panel's power key: the menu; pressed again while it is open, the meter shuts down.
function powerKey() {
  if (ui.power) powerAct('down');
  else ui.power = true;
}

// a program's control: LOCAL gives the meter back to the panel (and its display); the program stays connected, and its
// next command takes the meter again. A locked control, or LOCAL under a lockout, says why it does nothing
const LOCKED = 'A program controls the meter: LOCAL gives it back';
function local() {
  if (!ui.prog || ui.ctl === 'local') return;
  if (ui.ctl === 'lockout') { toast('The program has locked LOCAL out: only it can give the meter back'); return; }
  ui.ctl = 'local'; ui.dispOff = false; ui.ident = false; ui.dd = 0;
  pushMsg('info', `The panel has the meter again: ${ui.prog.at} stays connected`, { pane: 'network' });
}
// the panel's keys: SHIFT is LOCAL while a program has the meter, as on Keysight's meters; any other key is locked then
function panelKey(k) {
  if (ui.prog && ui.ctl !== 'local') { if (k === 'shift') local(); else toast(LOCKED); }
  else toast(k === 'shift' ? 'SHIFT: a key\u2019s second function (not in the demo)' : 'The panel\u2019s keys are not in the demo');
}

function act(a) {
  if (a === 'local' || a === 'lockedout') local();
  else if (a === 'locked') toast(LOCKED);
  else if (a.startsWith('fn:')) {
    const k = a.slice(3);
    // a shared key remembers the variant last measured
    if (k === '2w' || k === '4w') ui.fourWire = k === '4w';
    if (k === 'hz' || k === 'per') ui.period = k === 'per';
    // SENSOR on a user's sensor: its function made again from the sensor as it is now
    if (k === 'usr') usMeasure(usens.cur); else sim.setFn(k);
  }
  // the reading card's 4W: the other variant of resistance's key, which the key keeps
  else if (a === 'variant' && (sim.fn === '2w' || sim.fn === '4w')) { ui.fourWire = sim.fn === '2w'; sim.setFn(ui.fourWire ? '4w' : '2w'); }
  // a tap on the period beside a frequency (or the frequency beside a period) makes it the reading; the key keeps it
  else if (a === 'swapfp' && (sim.fn === 'hz' || sim.fn === 'per')) { ui.period = sim.fn === 'hz'; sim.setFn(ui.period ? 'per' : 'hz'); }
  // DC power's SENSE: the volts at the load, through Sense LO, or at the jacks - kept for the next time
  else if (a === 'sense' && sim.fn === 'dcw') { sim.sense = !sim.sense; sim.touch(); }
  else if (a === 'energy:reset') sim.resetEnergy();
  else if (a.startsWith('ui:')) { const [, k, val] = a.split(':'); ui[k] = val !== undefined ? +val : !ui[k]; }
  else if (a.startsWith('cur:')) curAct(a.slice(4));
  else if (a.startsWith('set:')) setAct(a.slice(4));
  else if (a.startsWith('upd:')) updAct(a.slice(4));
  else if (a.startsWith('pwr:')) powerAct(a.slice(4));
  else if (a.startsWith('tab:')) { ui.ttab = a.slice(4); ui.dd = 0; }   // the section's views
  // the 2nd measurement: a function or off; it keeps running on every tab
  else if (a.startsWith('second:')) { ui.second = a.slice(7) === 'off' ? null : a.slice(7); ui.dd = 0; }
  else if (a === 'swap') toast('SWAP trades the 2nd measurement with the main one (not in the demo)');
  // the lists under the range and rate buttons, and the 2nd's functions
  else if (a.startsWith('dd:')) ui.dd = ui.dd === a.slice(3) ? 0 : a.slice(3);
  // the Sensor tab: a category, a choice, a setting (usens.js)
  else if (a.startsWith('us:')) usAct(a.slice(3));
  else if (a.startsWith('setrange:')) { const v = a.slice(9); sim.setRange(v === 'auto' ? 'auto' : +v); ui.dd = 0; }
  else if (a.startsWith('setrate:')) { sim.rate = +a.slice(8); sim.touch(); ui.dd = 0; }
  // the curtain's theme list: a pick leaves the curtain open
  else if (a.startsWith('pal:')) { app.pal = a.slice(4); ui.dd = 0; render(); }
  else switch (a) {
    case 'run': sim.toggleRun(); break;
    case 'single': sim.single(); break;
    case 'range': toast(sim.f().long + ' has one range'); break;
    case 'rel': sim.toggleRel(); break;
    case 'clear': sim.clearStats(); break;
    case 'math': toast('Math (dB, dBm, statistics) opens its own page (not in the demo)'); break;
    case 'menu': setAct('open'); break;
    default: toast(a); break;
  }
  sim.touch();
}

// ---------------------------------------------------------------- the limit test's sounds
// As the firmware does: a verdict from each reading (none while the test is off, or for an overload), since when it
// holds, and one sound when it has held for the steady time (the rules at limitRows). The meter's buzzer is a square
// wave from a PWM, and so is this: the chime the beeper's 2 kHz and a fifth over it, the FAIL note an octave under it.
// Nothing while the beeper is off. A browser plays sound only after a first touch on its page.
const LIM_LEN = { Short: 0.06, Medium: 0.12, Long: 0.24 }, LIM_REMIND = 2, TONE = 2000;
const limSnd = { verdict: null, since: 0, passArmed: true, failArmed: true, remindAt: 0, seen: -1, heard: [] };
let audio = null;
function audioOn() { if (!audio) { const A = window.AudioContext || window.webkitAudioContext; if (A) audio = new A(); } if (audio && audio.state === 'suspended') audio.resume(); }
document.addEventListener('pointerdown', audioOn, true);
document.addEventListener('keydown', audioOn, true);
function limVerdict() {
  const x = sim.last; if (ui.limitsoff || x === null || isNaN(x)) return null;
  const l = sim.limits(); return x >= Math.min(l.lo, l.hi) && x <= Math.max(l.lo, l.hi) ? 'pass' : 'fail';
}
// the verdict has held for the steady time: the lamp fills
const limHeld = () => !!limSnd.verdict && limSnd.verdict === limVerdict() && sim.now - limSnd.since >= ui.cfg.limSteady;
// the chime: two rising notes, the second half as long again; the FAIL note: one, twice the length
function limPlay(kind, len = ui.cfg.limLen) {
  if (!ui.beeper) return;
  limSnd.heard = [`${new Date().toTimeString().slice(0, 8)}  ${kind === 'chime' ? 'PASS chime' : 'FAIL note'}, ${len.toLowerCase()}`, ...limSnd.heard].slice(0, 5);
  const el = $('heard'); if (el) el.textContent = limSnd.heard.join('\n');
  if (!audio) return;
  const L = LIM_LEN[len], t0 = audio.currentTime + 0.02;
  const notes = kind === 'chime' ? [[TONE, 0, L], [TONE * 1.5, 1.25 * L, 1.5 * L]] : [[TONE / 2, 0, 2 * L]];
  for (const [hz, at, d] of notes) {
    const o = audio.createOscillator(), g = audio.createGain(), a = t0 + at;
    o.type = 'square'; o.frequency.value = hz;
    g.gain.setValueAtTime(0, a); g.gain.linearRampToValueAtTime(0.05, a + 0.002); g.gain.setValueAtTime(0.05, a + d - 0.002); g.gain.linearRampToValueAtTime(0, a + d);
    o.connect(g).connect(audio.destination); o.start(a); o.stop(a + d + 0.01);
  }
}
function limSoundTick() {
  const c = ui.cfg;
  if (sim.lastAt !== limSnd.seen) {   // a new reading: its verdict, and since when the verdict holds
    limSnd.seen = sim.lastAt; const v = limVerdict();
    if (v !== limSnd.verdict) { limSnd.verdict = v; limSnd.since = sim.lastAt; }
    if (v !== 'pass') limSnd.passArmed = true;
    if (v !== 'fail') limSnd.failArmed = true;
  }
  const v = limSnd.verdict, now = sim.now;
  if (!v || now - limSnd.since < c.limSteady) return;
  // a verdict that has held is a part judged: counted, whatever sounds (FAIL by the side it failed on), and its value
  // kept for the parts' spread
  const parts = sim.stats.parts, l = sim.limits(), x = sim.last;
  const judged = () => { parts.min = Math.min(parts.min, x); parts.max = Math.max(parts.max, x); };
  if (v === 'pass' && limSnd.passArmed) { limSnd.passArmed = false; parts.pass++; judged(); if (c.limPass === 'Chime') limPlay('chime'); }
  else if (v === 'fail' && limSnd.failArmed) {
    limSnd.failArmed = false; parts[x < Math.min(l.lo, l.hi) ? 'low' : 'high']++; judged();
    limSnd.remindAt = now + LIM_REMIND; if (c.limFail !== 'Off') limPlay('fail');
  }
  else if (v === 'fail' && c.limFail === 'Repeat' && now >= limSnd.remindAt) { limSnd.remindAt = now + LIM_REMIND; limPlay('fail'); }
}
// a choice of the limit test's sound plays it, as the firmware's Tone does; a length plays the sound in use
function limPreview(key, val) {
  const c = ui.cfg;
  if (key === 'limPass' && val === 'Chime') limPlay('chime');
  else if (key === 'limFail' && val !== 'Off') limPlay('fail');
  else if (key === 'limLen') limPlay(c.limPass === 'Chime' || c.limFail === 'Off' ? 'chime' : 'fail', val);
}

// ---------------------------------------------------------------- the page: its controls, keys, the URL
// what the program does, as the page's list names it
const progNow = () => !ui.prog ? '' : ui.ctl === 'local' ? 'local' : ui.ctl === 'lockout' ? 'lockout' : ui.dispOff ? 'dispoff' : ui.ident ? 'ident' : 'remote';
function updatePanel() {
  $('palette').value = app.pal;
  $('program').value = progNow();
  $('smooth').checked = app.fps > 30;
}
function readHash() {
  const h = new URLSearchParams(location.hash.slice(1));
  if (PAL[h.get('pal')]) app.pal = h.get('pal');
  if (h.get('sig') && SCENARIOS[h.get('sig')]) sim.scenario = h.get('sig');
  // a settings section, or a page in it (set=cal:cal-dcv-0), opened at the start
  if (h.get('set')) setAct('open:' + h.get('set'));
}
function writeHash() { history.replaceState(null, '', `#pal=${app.pal}&sig=${sim.scenario}`); }

function buildPanel() {
  $('palette').innerHTML = Object.entries(PAL).map(([k, p]) => `<option value="${k}">${p.name}</option>`).join('');
  $('palette').addEventListener('change', e => { app.pal = e.target.value; render(); });
  $('signal').innerHTML = Object.entries(SCENARIOS).map(([k, n]) => `<option value="${k}">${n}</option>`).join('');
  $('signal').value = sim.scenario;
  $('signal').addEventListener('change', e => { sim.scenario = e.target.value; sim.pin = null; $('stress').value = ''; sim.clearStats(); writeHash(); });
  // hard cases, pinned so they stay on screen: the widest values, a state at a time
  const pinned = (fn, range, rate, pin) => { if (sim.rel) sim.toggleRel(); sim.setFn(fn); if (FUNCS[fn].ranges.length > 1) sim.setRange(range); sim.rate = rate;
    sim.scenario = 'pin'; sim.pin = pin; sim.hist.len = 0; sim.hist.head = 0; sim.clearStats(); };
  const STRESS = [
    ['', 'None: the signal above', () => { if (sim.rel) sim.toggleRel(); sim.setFn('dcv'); sim.setRange('auto'); sim.rate = 1; sim.pin = null; sim.scenario = $('signal').value; sim.sense = false; sim.senseOpen = false; sim.clearStats(); ui.lan = true; ui.wifi = 2; ui.remote = false; ui.warming = false; ui.usb = true; ui.update = true; ui.clockSet = true; ui.remoteCtl = true; ui.logging = false; ui.touchlock = false; ui.pane = null;  ui.set = null; ui.confirm = null; Object.assign(ui.cfg, { mode: 'DHCP', ip: '192.0.2.10', wifiOn: true, ssid: 'lab-net' }); ui.applied = netNow(); ui.nets = ui.nets.slice(0, 6);  ui.kb = null; ui.cfg.lims = {}; ui.cfg.skew = 0; }],
    ['sense', 'DC power with SENSE on: the volts at the load', () => { sim.setFn('dcw'); sim.sense = true; sim.senseOpen = false; }],
    ['senseopen', 'DC power with SENSE on and Sense LO open', () => { sim.setFn('dcw'); sim.sense = true; sim.senseOpen = true; }],
    ['status', 'Status: LAN and Wi-Fi, remote control on, warming up', () => { ui.lan = true; ui.wifi = 3; ui.remote = true; ui.warming = true; }],
    // the curtain in its states
    ['cur1', 'Curtain: a remote user in control, the clock not set, warming up', () => { ui.lan = true; ui.remoteCtl = true; ui.remote = true; ui.clockSet = false; ui.warming = true; ui.update = true; }],
    ['cur2', 'Curtain: no network, no USB stick, nothing to report', () => { ui.lan = false; ui.wifi = null; ui.usb = false; ui.update = false; ui.remote = false; ui.clockSet = true; ui.warming = false; ui.logging = false; ui.msgs = []; }],
    ['cur3', 'Curtain: many messages', () => { for (let i = 0; i < 3; i++) pushMsg('warn', 'Overload on DC volts'); pushMsg('info', 'Network connected: 192.0.2.10', { pane: 'network' }); pushMsg('warn', 'Remote command error: -113, undefined header'); pushMsg('error', 'Logging failed: the USB stick is full', { pane: 'usb' }); pushMsg('info', 'Screenshot saved to the USB stick', { pane: 'usb' }); }],
    // the settings in their states
    ['set1', 'Settings: network changes waiting for APPLY', () => { ui.cfg.mode = 'Static'; ui.cfg.ip = '192.0.2.77'; ui.set = { sec: 'network', page: null }; }],
    ['set2', 'Settings: 20 Wi-Fi networks, a 32-character name', () => { ui.nets = [['lab-net', 3, 1], ['A network name of thirty-two chars', 3, 1], ...Array.from({ length: 18 }, (_, i) => [`Network ${i + 3}`, 3 - Math.floor(i / 6), i % 3 ? 1 : 0])]; ui.set = { sec: 'network', page: 'wifi' }; }],
    ['set3', 'Settings: no network, no USB stick, the clock not set, an update', () => { ui.lan = false; ui.wifi = null; ui.cfg.wifiOn = false; ui.applied = netNow(); ui.usb = false; ui.clockSet = false; ui.update = true; ui.set = { sec: 'time', page: null }; }],
    ['set4', 'Settings: the list of themes, open under its button', () => { ui.kb = null; ui.set = { sec: 'display', page: null, menu: 'theme' }; }],
    ['set5', 'Settings: typing a limit, with its units', () => { ui.set = { sec: 'measure', page: null, menu: null }; setAct('kb:limhi'); }],
    ['set6', 'Settings: typing the Wi-Fi password', () => { ui.set = { sec: 'network', page: null, menu: null }; setAct('kb:psk'); }],
    ['neg', 'Negative over-range: -119 mV', () => pinned('dcv', 0, 1, -0.119)],
    ['slow', 'Slow rate, over-range: 119.000 mV', () => pinned('dcv', 0, 0, 0.119)],
    ['slowneg', 'Slow + negative: -119.000 mV', () => pinned('dcv', 0, 0, -0.119)],
    ['slowi', 'Slow + negative current: -1.19000 mA', () => pinned('dci', 1, 0, -1.19e-3)],
    ['rel', 'REL on resistance: -119 Ω', () => { pinned('2w', 0, 1, 119); setTimeout(() => { sim.toggleRel(); sim.pin = 0; sim.clearStats(); }, 1200); }],
    ['lim', 'Limits outside the range: AC volts on 100 mV', () => pinned('acv', 0, 1, 0.05)],
    // the section's Statistics and Limits in their hard states
    ['stats1', 'Statistics: the widest values, readings left out', () => { pinned('dcv', 4, 0, [-1000.5, 1000.5, 5000]); ui.ttab = 'stats'; }],
    ['stats2', 'Statistics: no readings yet (held)', () => { pinned('dcv', 0, 1, 0.05); sim.run = 'hold'; sim.clearStats(); ui.ttab = 'stats'; }],
    ['lim1', 'Limits: the test off', () => { ui.limitsoff = true; ui.ttab = 'limits'; }],
    ['lim2', 'Limits: the reading far past the high limit', () => { pinned('dcv', 0, 1, 0.115); ui.limitsoff = false; ui.ttab = 'limits'; }],
    ['lim3', 'Limits: a 2 % window, the reading near its edges', () => { pinned('dcv', 0, 1, [0.0700, 0.07065, 0.06935]); ui.cfg.lims.dcv = { lo: { v: 0.0693, u: 'mV' }, hi: { v: 0.0707, u: 'mV' } }; ui.limitsoff = false; ui.ttab = 'limits'; }],
    ['lim4', 'Limits: 1234 parts judged', () => { ui.limitsoff = false; ui.ttab = 'limits'; sim.stats.parts = { pass: 1187, low: 21, high: 26, min: 0.0372, max: 0.0841 }; }],
  ];
  // a program over SCPI and what it does to the screen
  const PROGRAM = [['', 'None connected'], ['remote', 'Has the meter, over VXI-11 (REMOTE)'], ['lockout', 'Has it, LOCAL locked out (SYST:RWLock)'],
    ['dispoff', 'Has it, the display off (DISPlay OFF)'], ['ident', 'Has it, asks where it is (LXI identify)'], ['local', 'Connected; the panel has the meter (after LOCAL)']];
  $('program').innerHTML = PROGRAM.map(([k, n]) => `<option value="${k}">${n}</option>`).join('');
  $('program').addEventListener('change', e => { const k = e.target.value;
    ui.prog = k ? { at: '192.0.2.50', via: 'VXI-11' } : null; ui.ctl = !k || k === 'local' ? 'local' : k === 'lockout' ? 'lockout' : 'remote';
    ui.dispOff = k === 'dispoff'; ui.ident = k === 'ident'; ui.dd = 0; render(); });
  $('shiftkey').addEventListener('click', () => { panelKey('shift'); render(); });
  $('otherkey').addEventListener('click', () => panelKey('other'));
  $('stress').innerHTML = STRESS.map(([k, n]) => `<option value="${k}">${n}</option>`).join('');
  $('stress').addEventListener('change', e => { STRESS.find(x => x[0] === e.target.value)[2](); render(); });
  $('smooth').addEventListener('change', e => { app.fps = e.target.checked ? 60 : 20; });
  $('later').addEventListener('change', e => { app.markLater = e.target.checked; render(); });
  app.calOne = $('calone').checked;
  $('calone').addEventListener('change', e => { app.calOne = e.target.checked; render(); });
  $('screen').addEventListener('pointerdown', () => { app.curTouch = performance.now(); }, true);   // the curtain's idle timer
  $('screen').addEventListener('click', e => {
    if (!app.root || !app.root.contains(e.target)) return;
    if (performance.now() - (app.curtainGuard || 0) < 350) return;   // the click that ends a curtain drag or tap
    // the power menu takes every touch while it is open: over the curtain, and through the touch lock
    if (ui.power) { const p = e.target.closest('[data-act^="pwr:"]'); if (p) act(p.dataset.act); return; }
    // (the theme list opened from the curtain is the curtain's)
    const inCurtain = e.target.closest('[data-curtain],[data-curlist]'), onPull = e.target.closest('[data-pull]');
    // the open curtain leaves the function keys in sight and in use; a touch anywhere else outside it closes it
    if (curtain.target > 0 && !inCurtain && !onPull && !e.target.closest('[data-act^="fn:"]')) { curtain.target = 0; return; }
    if (ui.touchlock && !inCurtain) { toast('Touch is locked: hold the handle for 2 s to unlock'); return; }
    const b = e.target.closest('[data-act]'); if (b) act(b.dataset.act);
  });
  $('powerkey').addEventListener('click', () => powerKey());
  // a release found at the start: the meter offers it in its popup
  $('updkey').addEventListener('click', () => { ui.update = true; ui.upop = { tab: 'update' }; render(); });
  window.addEventListener('keydown', e => {
    if (e.target.tagName === 'SELECT') return;
    if (e.key === 'p') { const ks = Object.keys(PAL); app.pal = ks[(ks.indexOf(app.pal) + 1) % ks.length]; render(); }
    else if (e.key === 'h' || e.key === ' ') { sim.toggleRun(); e.preventDefault(); }
    else if (e.key === 'o') powerKey();
    else if (e.key === 's') { panelKey('shift'); render(); }
    else return;
  });
}
function fit() {
  const panel = window.innerWidth >= 1300 ? 380 : 0, s = clamp(Math.min((window.innerWidth - panel - 48) / 1024, (window.innerHeight - 48) / 600), 0.5, 2);
  $('bezel').style.zoom = s; app.scale = s;
  document.body.classList.toggle('narrow', panel === 0);
}

function frame(ts) {
  sim.tick();
  limSoundTick();
  // the guided calibration step takes its readings at 10 a second
  if (cal.step && cal.step.phase === 'run' && ts - (app.calT || 0) >= 100) { app.calT = ts; cal.tick(); }
  if (calRun && ts - (app.calT || 0) >= 100) { app.calT = ts; cal.runTick(); }
  if (ui.cpop && ui.cpop.phase === 'run' && ts - (app.cpT || 0) >= 100) { app.cpT = ts; calPopTick(); }
  if (ui.uspop && ui.uspop.phase === 'run' && ts - (app.usT || 0) >= 100) { app.usT = ts; usPopTick(); }
  if (!app.drag && keyNow() !== app.key) render();
  if (ts - app.last >= 1000 / app.fps - 2) {
    app.last = ts;
    updateHooks(fastValues()); updateBars(); updateRuler(); drawCharts();
    // the curtain: opening and closing it marks the messages seen; closed, it forgets the open pane; left alone for
    // 60 s it closes itself
    { const open = curtain.target > 0;
      if (open !== !!app.curOpen) { app.curOpen = open; ui.seen = Date.now(); app.curTouch = performance.now(); if (!open) { ui.pane = null; ui.confirm = null; } }
      if (open && !curtain.drag && performance.now() - (app.curTouch || 0) > 60000) curtain.target = 0; }
    if (!curtain.drag && Math.abs(curtain.target - curtain.h) > 0.3) { curtain.h += (curtain.target - curtain.h) * 0.45; if (Math.abs(curtain.target - curtain.h) < 1) curtain.h = curtain.target; applyCurtain(); }
  }
  requestAnimationFrame(frame);
}

(function start() {
  readHash(); sim.backfill(90); buildPanel(); fit(); window.addEventListener('resize', () => { fit(); clearTimeout(app.rz); app.rz = setTimeout(render, 150); });
  render();
  document.fonts && document.fonts.ready.then(() => render());
  requestAnimationFrame(frame);
})();
