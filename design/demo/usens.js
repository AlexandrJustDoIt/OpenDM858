// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// User sensors: curves of the user's own, from what the meter measures - DC volts, DC current, resistance on two or
// four wires, frequency - to the sensor's own unit. A sensor is a name, the function it reads, its unit and its points;
// the curve runs straight from point to point or is a least-squares fit through them, and past the first and the last
// point it carries on, the reading marked as extrapolated. As many are kept as are made. A point's input is typed, or measured by
// MEASURE (the mean of 32 readings, as the calibration's popup takes them); its output is typed.
'use strict';

// the functions a sensor reads, in the list's order; the unit each reads in; its name on the Help page's wiring
const US_FN = [['dcv', 'DC volts', 'DCV'], ['dci', 'DC current', 'DCI'], ['2w', 'Resistance 2-wire', '2WR'], ['4w', 'Resistance 4-wire', '4WR'],
  ['hz', 'Frequency', 'FREQ']];
const usFnName = fn => US_FN.find(f => f[0] === fn)[1];
const usFnShort = fn => US_FN.find(f => f[0] === fn)[2];
// the function as a sentence says it: "What DC current reads", "What 2-wire resistance reads"
const usFnWords = fn => ({ dcv: 'DC volts', dci: 'DC current', '2w': '2-wire resistance', '4w': '4-wire resistance', hz: 'frequency' })[fn];
const US_BASE = { dcv: 'V', dci: 'A', '2w': 'Ω', '4w': 'Ω', hz: 'Hz' };
const US_HELP = { dcv: 'dcv', dci: 'dci', '2w': '2w', '4w': '4w', hz: 'freq' };
const US_N = 32, US_DAY = 86400000;
// how many sensors, in words: "None yet", "1 sensor", "12 sensors"
const usCount = n => n ? `${n} sensor${n === 1 ? '' : 's'}` : 'None yet';
const usPt = (x, y, ago, sd = null) => ({ x, y, how: sd == null ? 'typed' : 'measured', sd, when: Date.now() - ago });

const usens = {
  list: [
    // a 4-20 mA transmitter for 0 to 10 bar, its points measured against a reference gauge
    { id: 1, name: 'Pressure', fn: 'dci', unit: 'bar', curve: 'lines', deg: 2, pts: [
      usPt(0.0040003, 0, 3 * US_DAY, 2.1e-7), usPt(0.0080118, 2.5, 3 * US_DAY, 2.4e-7), usPt(0.0120307, 5, 3 * US_DAY, 2.2e-7),
      usPt(0.0160182, 7.5, 3 * US_DAY, 2.6e-7), usPt(0.0199871, 10, 3 * US_DAY, 2.3e-7)] },
    // a humidity probe on volts: its data sheet's table, typed; a fit of degree 2 through it
    { id: 2, name: 'Humidity', fn: 'dcv', unit: '%RH', curve: 'fit', deg: 2, pts: [
      usPt(0.958, 5, 9 * US_DAY), usPt(1.597, 25, 9 * US_DAY), usPt(2.389, 50, 9 * US_DAY), usPt(3.172, 75, 9 * US_DAY), usPt(3.701, 92, 9 * US_DAY)] },
  ],
  cur: null,    // the user's sensor SENSOR reads by; null: a built-in type (sens.type)
  last: null,   // the one last used: picking Your sensors in the Sensor tab goes back to it
  nextId: 3,
  get(id) { return this.list.find(s => s.id === id) || null; },
};
const usKeyNow = () => JSON.stringify([usens.list, usens.cur, sens]);
const usPageId = page => { const m = /^usens-(\d+)$/.exec(page || ''); return m ? +m[1] : null; };

// ---------------------------------------------------------------- the curve
const usSort = s => s.pts.sort((a, b) => a.x - b.x);
// least squares: the polynomial of the sensor's degree (below the points' count) through its points, its input scaled
// to -1..1 over them, so the equations stay well conditioned in any unit
function usFit(s) {
  const p = s.pts, d = Math.min(s.deg, p.length - 1), n = d + 1, x0 = (p[0].x + p[p.length - 1].x) / 2, k = (p[p.length - 1].x - p[0].x) / 2 || 1;
  const A = Array.from({ length: n }, () => new Array(n + 1).fill(0));
  for (const q of p) { const u = (q.x - x0) / k, pw = [1]; for (let i = 1; i < 2 * n; i++) pw.push(pw[i - 1] * u);
    for (let i = 0; i < n; i++) { A[i][n] += q.y * pw[i]; for (let j = 0; j < n; j++) A[i][j] += pw[i + j]; } }
  for (let i = 0; i < n; i++) {
    const piv = A.slice(i).reduce((b, r, j) => Math.abs(r[i]) > Math.abs(A[b][i]) ? i + j : b, i); [A[i], A[piv]] = [A[piv], A[i]];
    for (let r = 0; r < n; r++) if (r !== i) { const f = A[r][i] / A[i][i]; for (let c = i; c <= n; c++) A[r][c] -= f * A[i][c]; }
  }
  return { x0, k, c: A.map((r, i) => r[n] / r[i]) };
}
// the output for an input, and where it is: -1 before the first point, 1 past the last, 0 among them
function usOut(s, x) {
  const p = s.pts; if (p.length < 2 || !isFinite(x)) return { y: NaN, past: 0 };
  const past = x < p[0].x ? -1 : x > p[p.length - 1].x ? 1 : 0;
  if (s.curve === 'fit') { const f = usFit(s), u = (x - f.x0) / f.k; let y = 0; for (let i = f.c.length - 1; i >= 0; i--) y = y * u + f.c[i]; return { y, past }; }
  // lines: the segment the input is on - the first or the last carried on past the points
  let i = 1; while (i < p.length - 1 && x > p[i].x) i++;
  const a = p[i - 1], b = p[i]; return { y: a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x), past };
}
// how steep the curve is there: the output's change for the input's (what carries the meter's uncertainty over)
const usSlope = (s, x) => { const h = 1e-5 * Math.max(Math.abs(x), s.pts[s.pts.length - 1].x - s.pts[0].x); return (usOut(s, x + h).y - usOut(s, x - h).y) / (2 * h); };
// how far the fit misses its points at most (lines go through every one)
const usWorst = s => s.curve === 'fit' ? Math.max(...s.pts.map(q => Math.abs(usOut(s, q.x).y - q.y))) : 0;
// the full scale the reading is shown on: the points' largest output, up to the next power of ten
const usFs = s => 10 ** Math.ceil(Math.log10(Math.max(...s.pts.map(q => Math.abs(q.y)), 1e-9)) - 1e-9);
// the output's places: the reading's own, as on its full scale (4 1/2 digits)
const usDec = s => Math.max(0, 5 - String(Math.floor(usFs(s) + 1e-9)).length);
const usOutText = (s, y) => isFinite(y) ? `${y < 0 ? MINUS : ''}${Math.abs(y).toFixed(usDec(s))} ${s.unit}` : `— ${s.unit}`;
// an input in the unit that keeps it at 1 or more, five figures (as a point's input is written everywhere)
function usInText(fn, x, figs = 5) {
  if (x == null || !isFinite(x)) return '—';
  const units = SI_UNITS[US_BASE[fn]], u = siUnit(x, units), v = Math.abs(x) / siScale(u);
  // (never in exponent form: 178 for 1.8e+2)
  let t = v.toPrecision(figs); if (t.includes('e')) t = String(Math.round(v));
  return `${x < 0 ? MINUS : ''}${t} ${u}`;
}
// a sensor's inputs in one unit with the same places, so they line up in its list: the unit that keeps its largest
// at 1 or more, five figures there (a measured mean one place more)
function usInFmt(s, extra = 0) {
  const big = Math.max(...s.pts.map(q => Math.abs(q.x)), 1e-30), u = siUnit(big, SI_UNITS[US_BASE[s.fn]]), k = siScale(u);
  const dec = Math.max(0, 5 - String(Math.floor(big / k + 1e-9)).length) + extra;
  return x => x != null && isFinite(x) ? `${x < 0 ? MINUS : ''}${(Math.abs(x) / k).toFixed(dec)} ${u}` : '—';
}
// the input's range on its function: the smallest that holds it, as autorange picks it
const usInRange = (fn, x) => FUNCS[fn].ranges.find(r => Math.abs(x) <= r[0]) || FUNCS[fn].ranges[FUNCS[fn].ranges.length - 1];
// the meter's own uncertainty of the input (the data sheet's 1-year terms), carried through the curve's slope
function usUnc(s, x) { const r = usInRange(s.fn, x); if (r[3] == null) return NaN; return Math.abs(usSlope(s, x)) * (r[3] / 100 * Math.abs(x) + r[4] / 100 * r[0] + (s.fn === '2w' ? 0.2 : 0)); }

// ---------------------------------------------------------------- the Sensor function reading by one
// the simulated function: the input made around the middle of the points (the signal's scenarios move it), its
// noise in the input's unit, then the curve
function usFunc(s) {
  const mid = (s.pts[0].x + s.pts[s.pts.length - 1].x) / 2;
  return { short: 'SENSOR', long: s.name, typ: mid, limTyp: usOut(s, mid).y, ranges: [[usFs(s), s.unit, 1, null, null]], open: 'ol', user: s.id };
}
function usMeasure(id) {
  const s = usens.get(id); if (!s) return;
  usens.cur = usens.last = id; sens.type = sens.view = 'user'; FUNCS.usr = usFunc(s);
  if (sim.fn === 'usr') sim.fn = '';
  sim.setFn('usr');
}
// one conversion: what the input's function reads (OL past its top range), then the curve
function usConvert(sm, t) {
  const s = usens.get(usens.cur); if (!s) return NaN;
  let x = sm.signal(t); if (x === null) { sm.usIn = NaN; return NaN; }
  x += gauss() * 1.6e-4 * usInRange(s.fn, x)[0];
  sm.usIn = x;
  const top = FUNCS[s.fn].ranges[FUNCS[s.fn].ranges.length - 1][0];
  if (Math.abs(x) > 1.2 * top) return NaN;
  const o = usOut(s, x); sm.usPast = o.past;
  return o.y;
}
// the reading card's left column: the meter's part of the uncertainty in the sensor's unit, the input it reads, the
// curve in use - or, past the points, that the reading is extrapolated (the warning colour)
function usColumn(L, inkTop, colW) {
  return `<div class="a" style="left:${L}px;top:${inkTop - 4.5}px;width:${colW}px;line-height:1.15">`
    + `<div style="font-size:26px;white-space:pre;font-variant-numeric:tabular-nums">&#177; ${v('usUnc')}</div>`
    + `<div class="dim" style="font-size:14px;margin-top:2px;white-space:pre;font-variant-numeric:tabular-nums">${v('usIn')}</div>`
    // (one line, the curve in use or, past the points, the reason in the warning colour; what it means under it)
    + `<div style="font-size:14px;line-height:16px;height:16px;white-space:pre"><span class="dim">${v('usState')}</span><span style="color:var(--warn)">${v('usWhy')}</span></div>`
    + `<div class="dim" style="font-size:14px;line-height:16px;white-space:pre-line">${v('usMeans')}</div></div>`;
}
function usValues(vals) {
  const s = usens.get(usens.cur); if (!s) return;
  const x = sim.usIn, shown = typeof sim.shown === 'number' && isFinite(sim.shown), U = shown ? usUnc(s, x) : NaN;
  const dec = Math.max(usDec(s), U > 0 ? 1 - Math.floor(Math.log10(U)) : 0);
  vals.usUnc = isFinite(U) ? `${U.toFixed(Math.min(dec, 6))} ${s.unit}` : `— ${s.unit}`;
  vals.usIn = isFinite(x) ? `Reads ${usInFmt(s)(x)}` : `Reads ${usFnWords(s.fn)}`;
  const past = shown ? sim.usPast : 0;
  vals.usState = past ? '' : s.curve === 'fit' ? `Fit of degree ${Math.min(s.deg, s.pts.length - 1)}, ${s.pts.length} points` : `Lines through ${s.pts.length} points`;
  const end = past < 0 ? s.pts[0] : s.pts[s.pts.length - 1];
  vals.usWhy = past ? 'Extrapolated' : '';
  vals.usMeans = past ? `${past < 0 ? 'Below the first' : 'Past the last'} point,\n${usInFmt(s)(end.x)}` : '';
}

// ---------------------------------------------------------------- the settings
// Measurement > User sensors: a tile each, and NEW; a sensor's page: what it reads, its curve drawn, its points, USE
// and DELETE
function usRows(page, { typed, menu, fact, cmd, link }) {
  const id = usPageId(page);
  if (id == null) {
    const n = usens.list.length;
    // (NEW first, above the sensors; with none yet, no empty card under it)
    return [{ g: '' }, cmd('A new sensor', 'NEW', 'set:us:new', { note: n ? `${usCount(n)} kept` : 'None kept yet' }),
      ...(n ? [{ g: '' }] : []),
      ...usens.list.map(s => link(s.name, `${usFnName(s.fn)} to ${s.unit}, ${s.pts.length} points`, usens.cur === s.id ? 'In use' : '', `set:page:usens-${s.id}`))];
  }
  const s = usens.get(id); if (!s) return [{ t: 'note', sev: 'info', text: 'This sensor was deleted.' }];
  const seg2 = (name, opts, note) => ({ t: 'seg', name, note, opts });
  const fitDeg = Math.min(s.deg, s.pts.length - 1), worst = usWorst(s);
  // (three cards, each under its title: what the sensor is, its curve, its points)
  const rows = [{ g: 'Sensor' }, typed('Name', 'usname', s.name),
    menu('Reads', 'usfn|' + id, usFnName(s.fn), { note: 'Its signal on the input, as that function measures it' }),
    typed('Unit', 'usunit', s.unit, { note: 'Shown after the number' }),
    // (with what the sensor is, its last row)
    cmd('Delete this sensor', ui.confirm === 'usdel' ? 'TAP AGAIN' : 'DELETE', `set:us:del|${id}`, { armed: ui.confirm === 'usdel' }),
    { g: 'Curve' }, { t: 'uscurve', id },
    seg2('Between the points', [['lines', 'Lines'], ['fit', 'Fit']].map(([k, w]) => ({ label: w, act: `set:us:curve|${id}|${k}`, on: s.curve === k })),
      s.curve === 'fit' ? `Least squares: misses the points by up to ${usOutText(s, worst)}` : 'Straight from point to point, through each')];
  if (s.curve === 'fit') rows.push(seg2('Degree', [1, 2, 3].map(d => ({ label: String(d), act: `set:us:deg|${id}|${d}`, on: fitDeg === d, off: d > s.pts.length - 1 }))
    .filter(o => !o.off), fitDeg === 1 ? 'A straight line' : fitDeg === 2 ? 'A gentle curve' : 'A curve that may bend twice'));
  rows.push(fact('Past the points', s.curve === 'fit' ? 'The fit carries on' : 'The end lines carry on', { note: 'Readings there are marked extrapolated' }),
    // (adding one is the list's own command, at its title's right end - not a row that could pass for a point)
    { g: 'Points', cmd: { label: 'ADD', act: `set:us:padd|${id}` } },
    ...s.pts.map((q, i) => link(usInFmt(s)(q.x), q.how === 'measured' ? `Measured ${dayText(q.when, { time: false })}, ± ${usInText(s.fn, q.sd, 2)}` : `Typed ${dayText(q.when, { time: false })}`,
      usOutText(s, q.y), `set:us:pedit|${id}|${i}`)));
  return rows;
}
// the list under Reads
const usFnMenu = menu => { const id = +menu.split('|')[1], s = usens.get(id);
  return US_FN.map(([fn, name]) => ({ name, note: `in ${US_BASE[fn]}`, on: s && s.fn === fn, act: `set:us:fn|${id}|${fn}` })); };
// the chart's row: the curve over the points, a little past them each side
function usCurveRow(r) {
  const w = GT.R - GT.keyL(3) - 32, h = 188;
  return `<div class="uscurve"><canvas data-chart="uscurve" data-o='${JSON.stringify({ id: r.id })}' style="width:${w}px;height:${h}px"></canvas></div>`;
}
// the curve drawn: its points as dots, the curve solid among them and dashed past them, the input now (while the Sensor
// function reads by it) as a line across; the outputs at the left, the inputs under the first and the last point
function drawUsCurve(c) {
  const { g, w, h } = c, col = app.col, s = usens.get(c.o.id); g.clearRect(0, 0, w, h); if (!s || s.pts.length < 2) return;
  const BH = 22, ph = h - BH, x0 = s.pts[0].x, x1 = s.pts[s.pts.length - 1].x, pad = (x1 - x0) * 0.12, xa = x0 - pad, xb = x1 + pad;
  const N = 160, xs = Array.from({ length: N + 1 }, (_, i) => xa + (xb - xa) * i / N), ys = xs.map(x => usOut(s, x).y);
  let lo = Math.min(...ys, ...s.pts.map(q => q.y)), hi = Math.max(...ys, ...s.pts.map(q => q.y)); const st = niceStep(hi - lo || 1, 6);
  lo = Math.floor(lo / st) * st; hi = Math.ceil(hi / st) * st;
  // the outputs' column: 64 px, or what its widest label needs
  g.font = '400 13px Roboto, sans-serif';
  const outs = []; for (let y = lo; y <= hi + st / 2; y += st) outs.push([y, `${+y.toFixed(6)} ${s.unit}`]);
  const LW = Math.max(64, ...outs.map(o => Math.ceil(g.measureText(o[1]).width) + 10)), pw = w - LW;
  const X = x => LW + (x - xa) / (xb - xa) * (pw - 1), at = y => 10.5 + (hi - y) / (hi - lo) * (ph - 18), Y = y => Math.floor(at(y)) + 0.5;
  // the grid: a row of dots at each step of the output, a column at each point
  dotLattice(g, s.pts.map(q => Math.round(X(q.x))), outs.map(o => Math.round(Y(o[0]) - 0.5)));
  g.fillStyle = col.dim; g.textBaseline = 'middle'; g.textAlign = 'right';
  for (const [y, t] of outs) g.fillText(t, LW - 10, Y(y));
  g.textAlign = 'center'; g.textBaseline = 'alphabetic';
  [s.pts[0], s.pts[s.pts.length - 1]].forEach(q => g.fillText(usInFmt(s)(q.x), Math.min(w - 40, Math.max(LW + 40, X(q.x))), h - 4));
  // the curve: solid among the points, dashed past them
  const seg = (from, to, dash) => { g.beginPath(); g.setLineDash(dash); let first = true;
    xs.forEach((x, i) => { if (x < from - 1e-12 || x > to + 1e-12) return; const p = [X(x), at(ys[i])]; if (first) { g.moveTo(...p); first = false; } else g.lineTo(...p); });
    g.stroke(); g.setLineDash([]); };
  g.lineWidth = 2; g.strokeStyle = col.plot; seg(x0, x1, []);
  g.strokeStyle = col.dim; seg(xa, x0, [5, 4]); seg(x1, xb, [5, 4]);
  // the points: dots in the text's colour, a ring of the card's colour around each
  for (const q of s.pts) { g.beginPath(); g.arc(X(q.x), Y(q.y), 5.5, 0, 2 * Math.PI); g.fillStyle = col.bg; g.fill(); g.beginPath(); g.arc(X(q.x), Y(q.y), 4, 0, 2 * Math.PI); g.fillStyle = col.text; g.fill(); }
  // the input now: a line across, the curve's point on it ringed
  if (sim.fn === 'usr' && usens.cur === s.id && isFinite(sim.usIn) && sim.usIn >= xa && sim.usIn <= xb) {
    const xn = Math.round(X(sim.usIn)) + 0.5, yn = Y(usOut(s, sim.usIn).y);
    g.strokeStyle = sim.usPast ? col.warn : col.label; g.lineWidth = 1; g.beginPath(); g.moveTo(xn, 0); g.lineTo(xn, ph); g.stroke();
    g.beginPath(); g.arc(xn, yn, 6, 0, 2 * Math.PI); g.lineWidth = 2; g.stroke();
  }
}

// ---------------------------------------------------------------- a point: its popup
// a new one starts measured, at the middle of the widest gap between the points (or past the last); one of the list
// opens as it was made
function usPopOpen(id, i) {
  const s = usens.get(id); if (!s) return;
  if (i == null) { const p = s.pts; let at = p[p.length - 1].x + (p[p.length - 1].x - p[0].x) / (p.length - 1), gap = 0;
    for (let k = 1; k < p.length; k++) if (p[k].x - p[k - 1].x > gap) { gap = p[k].x - p[k - 1].x; at = (p[k].x + p[k - 1].x) / 2; }
    ui.uspop = { id, i: null, tab: 'pt', how: 'measured', x: null, y: null, sd: null, phase: 'set', got: 0, vals: [], truth: at, armed: false }; }
  else { const q = s.pts[i]; ui.uspop = { id, i, tab: 'pt', how: q.how, x: q.x, y: q.y, sd: q.sd, phase: q.how === 'measured' ? 'done' : 'set', got: 0, vals: [], truth: q.x, armed: false, when: q.when }; }
}
// what the input reads now (the demo: the sensor at the point's place, a little noise)
const usPopLive = p => { const s = usens.get(p.id); return p.truth * (1 + 4e-5 * gauss()) + 1.6e-5 * usInRange(s.fn, p.truth)[0] * gauss(); };
function usPopTick() {
  const p = ui.uspop; if (!p || p.phase !== 'run') return;
  p.vals.push(usPopLive(p)); p.got = p.vals.length;
  if (p.got >= US_N) { const n = p.got, m = p.vals.reduce((a, b) => a + b, 0) / n;
    Object.assign(p, { x: m, sd: Math.sqrt(p.vals.reduce((a, b) => a + (b - m) ** 2, 0) / (n - 1)), phase: 'done', vals: [] }); }
}
// another point at the same input would leave the lines no slope
const usClash = p => { const s = usens.get(p.id); return p.x != null && s.pts.some((q, k) => k !== p.i && Math.abs(q.x - p.x) <= 1e-9 * Math.max(Math.abs(q.x), 1e-12)); };
const usPopCanOk = p => p.y != null && p.x != null && (p.how === 'typed' || p.phase === 'done') && !usClash(p);
function usPopOk() {
  const p = ui.uspop, s = usens.get(p.id), q = { x: p.x, y: p.y, how: p.how, sd: p.how === 'measured' ? p.sd : null, when: p.how === 'measured' && p.phase === 'done' && p.i != null && p.x === s.pts[p.i].x ? p.when : Date.now() };
  if (p.i == null) { s.pts.push(q); toast(`${s.name}: a point at ${usInText(s.fn, q.x)} added`); } else { s.pts[p.i] = q; toast(`${s.name}: the point is changed`); }
  usSort(s); if (usens.cur === s.id) FUNCS.usr = usFunc(s); ui.uspop = null;
}
function usPopHtml() {
  const p = ui.uspop, s = usens.get(p.id); if (!s) return '';
  const W = GT.KW * 2 + GT.GAP, bs = `flex:none;width:${W}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`;
  const btn = (act, cls, label, off = false) => off ? `<span class="b" style="${bs};color:var(--dim)">${label}</span>` : B(act, cls, bs, label);
  const box = (act, value, hint, w) => `<button class="sinput" data-act="${act}" style="width:${w}px">${value || `<span class="dim">${hint}</span>`}</button>`;
  const row = (n, note, ctl, warn = false) => `<div class="srow"><span class="sn"><span class="sn1">${n}</span>${note ? `<span class="sn2"${warn ? ' style="color:var(--warn)"' : ''}>${note}</span>` : ''}</span>${ctl}</div>`;
  const tab = (k, w) => `<button class="cptab${p.tab === k ? ' on' : ''}" data-act="set:us:ptab|${k}">${w}</button>`;
  const title = p.x != null && p.y != null ? `${usInFmt(s)(p.x)} → ${usOutText(s, p.y)}` : p.i == null ? 'A new point' : `Point ${p.i + 1}`;
  const sub = p.i == null ? `A new point on ${s.name}` : `Point ${p.i + 1} of ${s.pts.length} on ${s.name}`;
  let body;
  if (p.tab === 'help') {
    const fields = `<div class="cph">The fields</div>`
      + `<p><b>How it’s made.</b> Measured: put the sensor where it gives the output you know, then MEASURE has the meter read its signal ${US_N} times and take their mean. Typed: from its data sheet or a certificate.</p>`
      + `<p><b>Input.</b> What ${usFnWords(s.fn)} reads for the point.</p>`
      + `<p><b>Output.</b> What the sensor stands for there, in ${s.unit}.</p>`
      + `<p>Between the points the curve runs as its page sets it; past the first and the last it carries on, and the reading says it is extrapolated.</p>`;
    // a sensor on DC current: the amps Help, its own name in the drawings, its 4-20 mA loop after the steps
    if (s.fn === 'dci') body = `<div class="cphs">${ampsPopHtml('dci', { load: s.name, it: 'the sensor', loop: true })}${fields}</div>`;
    else { const w = helpWiring(US_HELP[s.fn]);
      body = `<div class="cphelp">${w.wires ? wiringSvg(w) : ''}<div class="cphtext"><div class="cph">Wiring</div><ol class="cpol">${w.steps.map(t => `<li>${t}</li>`).join('')}</ol>${fields}</div></div>`; }
  } else {
    const run = p.phase === 'run', how = `<span class="sseg">${[['measured', 'Measured'], ['typed', 'Typed']].map(([k, w]) => run && p.how !== k
      ? `<span class="b" style="flex:none;min-width:${GT.KW + 20}px;height:40px;padding:0 14px;font-size:14px;color:var(--dim)">${w}</span>`
      : B('set:us:phow|' + k, (p.how === k ? 'on ' : '') + 'hit44c', `flex:none;min-width:${GT.KW + 20}px;height:40px;padding:0 14px;font-size:14px;position:relative`, w)).join('')}</span>`;
    const clash = usClash(p), rows = [row('How it’s made', p.how === 'measured' ? 'The meter reads the sensor on the input' : 'From its data sheet or a certificate', how)];
    if (p.how === 'typed') rows.push(row('Input', clash ? 'Another point has this input' : `What ${usFnWords(s.fn)} reads for it`, box('set:kb:uspin', p.x == null ? '' : usInFmt(s)(p.x), 'not set', W + 40), clash));
    else if (p.phase === 'set') rows.push(row('Reading now', 'MEASURE takes the mean of 32', `<span class="sfact cpbig">${usInFmt(s)(usPopLive(p))}</span>`));
    else if (run) rows.push(row('Measuring', `${p.got} of ${US_N} readings`, `<span class="cpbar"><i style="width:${(100 * p.got / US_N).toFixed(1)}%"></i></span>`));
    else rows.push(row('Input', clash ? 'Another point has this input' : 'The mean, ± the readings’ deviation', `<span class="sfact cpbig">${usInFmt(s, 1)(p.x)} ± ${usInText(s.fn, p.sd, 2)}</span>`, clash));
    rows.push(row('Output', `What the sensor stands for there, in ${s.unit}`, box('set:kb:uspout', p.y == null ? '' : usOutText(s, p.y), 'not set', W + 40)));
    const del = p.i != null && s.pts.length > 2 ? btn('set:us:pdel', p.armed ? 'armed' : '', p.armed ? 'TAP AGAIN' : 'DELETE') : '';
    // (MEASURE whether it was measured before or not: the action keeps its name, as the calibration popup's does)
    const measure = p.how === 'measured' ? btn('set:us:prun', '', 'MEASURE', run) : '';
    body = `<div class="cprows">${rows.join('')}</div><div class="cpfoot">${btn('set:us:pcancel', '', 'CANCEL')}${del}<span style="flex:1"></span>${measure}${btn('set:us:pok', 'on', 'OK', !usPopCanOk(p))}</div>`;
  }
  return `<div class="a cpscrim"></div><div class="a cpop${p.tab === 'help' ? ' help' : ''}"><div class="cptabs">${tab('pt', 'Point')}${tab('help', 'Help')}</div>`
    + `<div class="cpanel"><div class="cptitle"><span class="cv">${title}</span><span class="cs">${sub}</span></div>${body}</div></div>`;
}
// the keyboards: a sensor's name and unit (letters), a point's input (the function's units) and output (the sensor's)
function usKb(key) {
  const ohms = SI_UNITS['\u03a9'], C = '\u00b0C', K = sim.touch.bind(sim);
  if (key === 'usr0') return { kind: 'si', name: 'R0', units: ohms, min: 49, max: 2100, hint: '49 \u03a9 to 2.1 k\u03a9',
    cur: { v: sens.r0, u: siUnit(sens.r0, ohms) }, set: q => { sens.r0 = +q.v.toPrecision(6); K(); } };
  if (key === 'usjc') return { kind: 'si', name: 'Fixed junction', units: [C], min: -20, max: 80, neg: true, hint: `-20 to 80 ${C}`,
    cur: { v: sens.jc, u: C }, set: q => { sens.jc = q.v; K(); } };
  if (key === 'usdcal') return { kind: 'si', name: 'Its temperature now', units: [C], min: -55, max: 150, neg: true, hint: `-55 to 150 ${C}`,
    cur: { v: sens.tref, u: C }, set: q => { sens.tref = q.v; sens.vf = 0.618; K(); toast(`1N4148: 0.6180 V at ${q.v} ${C}`); } };
  if (key === 'usdslope') return { kind: 'si', name: 'Slope', units: ['mV/K'], min: -10, max: -0.1, neg: true, hint: '-10 to -0.1 mV/K',
    cur: { v: sens.slope, u: 'mV/K' }, set: q => { sens.slope = q.v; K(); } };
  if (key === 'usr25') return { kind: 'si', name: 'R25', units: ohms, min: 100, max: 1e6, hint: '100 \u03a9 to 1 M\u03a9',
    cur: { v: sens.r25, u: siUnit(sens.r25, ohms) }, set: q => { sens.r25 = q.v; sens.ther = 'own'; K(); } };
  if (key === 'usbeta') return { kind: 'si', name: 'B constant', units: ['K'], min: 1000, max: 10000, hint: '1000 to 10000 K',
    cur: { v: sens.beta, u: 'K' }, set: q => { sens.beta = q.v; sens.ther = 'own'; K(); } };
  const s = ui.set && usens.get(usPageId(ui.set.page)); if (!s) return null;
  if (key === 'usname') return { kind: 'text', name: 'Sensor name', cur: s.name, hint: 'up to 24 characters; not one another sensor has',
    ok: t => t.trim().length > 0 && t.length <= 24 && !usens.list.some(o => o !== s && o.name.toLowerCase() === t.trim().toLowerCase()), set: t => { s.name = t.trim(); } };
  if (key === 'usunit') return { kind: 'text', name: 'Unit', cur: s.unit, hint: 'up to 8 characters: bar, %RH, kg', ok: t => t.trim().length > 0 && t.length <= 8, set: t => { s.unit = t.trim(); if (usens.cur === s.id) FUNCS.usr = usFunc(s); } };
  const p = ui.uspop; if (!p) return null;
  if (key === 'uspin') { const units = SI_UNITS[US_BASE[s.fn]], top = 1.2 * FUNCS[s.fn].ranges[FUNCS[s.fn].ranges.length - 1][0], neg = s.fn === 'dcv' || s.fn === 'dci';
    return { kind: 'si', name: `Input, ${usFnWords(s.fn)}`, units, min: neg ? -top : 0, max: top, neg, hint: `${siAuto(neg ? -top : 0, units)} to ${siAuto(top, units)}`,
      cur: p.x == null ? { v: 0, u: siUnit(p.truth, units) } : { v: p.x, u: siUnit(p.x, units) }, set: q => { p.x = q.v; } }; }
  if (key === 'uspout') return { kind: 'si', name: `Output, ${s.unit}`, units: [s.unit], min: -1e9, max: 1e9, neg: true, hint: `in ${s.unit}`,
    cur: { v: p.y ?? 0, u: s.unit }, set: q => { p.y = q.v; } };
  return null;
}
// the taps: on the pages, in the popup, in the list under the range button
function usAct(a) {
  const [op, ...p] = a.split('|'), id = +p[0], s = usens.get(id);
  // the sensor in use and its settings: from the Sensor tab and Settings alike (a pick closes the list it came from)
  const shut = () => { ui.dd = 0; if (ui.set) ui.set.menu = null; };
  if (op === 'cat') { shut(); usCat(p[0]); return; }
  if (op === 'tc') { shut(); sens.tc = p[0]; usCat('tc'); return; }
  if (op === 'jn') { sens.fixed = p[0] === '1'; sim.touch(); return; }
  if (op === 'rtdc') { shut(); sens.rtd = p[0]; sim.touch(); return; }
  if (op === 'wires') { sens.four = p[0] === '1'; sim.touch(); return; }
  if (op === 'ther') { shut(); const t = usTher(p[0]); sens.ther = p[0]; if (t && t[4]) { sens.r25 = t[2]; sens.beta = t[3]; } sim.touch(); return; }
  if (op === 'pick') { shut(); usMeasure(id); return; }
  if (op === 'edit') { const e = usens.cur ?? usens.last; if (e != null) setAct(`open:measure:usens-${e}`); return; }
  if (op === 'newsensor') { setAct('open:measure:usens'); usAct('new'); return; }
  if (op !== 'del') ui.confirm = null;
  if (op === 'new') {
    const n = { id: usens.nextId++, name: `Sensor ${usens.nextId - 1}`, fn: 'dcv', unit: 'V', curve: 'lines', deg: 2, pts: [usPt(0, 0, 0), usPt(1, 1, 0)] };
    usens.list.push(n); ui.set.page = `usens-${n.id}`; toast('A new sensor: its two points read 1:1 until you set them'); }
  else if (op === 'fn' && s) { s.fn = p[1]; shut(); if (usens.cur === id) usMeasure(id);
    toast(`${s.name} reads ${usFnWords(s.fn)} now: its points keep their numbers, check them`); }
  else if (op === 'curve' && s) { s.curve = p[1]; if (usens.cur === id) FUNCS.usr = usFunc(s); }
  else if (op === 'deg' && s) { s.deg = +p[1]; if (usens.cur === id) FUNCS.usr = usFunc(s); }
  else if (op === 'del' && s) {
    if (ui.confirm !== 'usdel') { ui.confirm = 'usdel'; clearTimeout(app.usDelT); app.usDelT = setTimeout(() => { if (ui.confirm === 'usdel') { ui.confirm = null; render(); } }, 3000); return; }
    ui.confirm = null; usens.list = usens.list.filter(o => o !== s);
    if (usens.last === id) usens.last = null;
    if (usens.cur === id) { usens.cur = null; sens.type = sens.view = 'tc'; if (sim.fn === 'usr') sim.setFn('temp'); }
    ui.set.page = 'usens'; toast(`${s.name} deleted`); }
  else if (op === 'padd' && s) usPopOpen(id, null);
  else if (op === 'pedit' && s) usPopOpen(id, +p[1]);
  else if (!ui.uspop) return;
  else if (op === 'ptab') ui.uspop.tab = p[0];
  else if (op === 'phow') { const q = ui.uspop; if (q.phase !== 'run' && q.how !== p[0]) { q.how = p[0]; q.armed = false; if (q.how === 'measured') { q.phase = q.sd != null ? 'done' : 'set'; } } }
  else if (op === 'prun') Object.assign(ui.uspop, { phase: 'run', got: 0, vals: [], armed: false });
  else if (op === 'pok') { if (usPopCanOk(ui.uspop)) usPopOk(); }
  else if (op === 'pcancel') ui.uspop = null;
  else if (op === 'pdel') { const q = ui.uspop, t = usens.get(q.id);
    if (!q.armed) { q.armed = true; clearTimeout(app.usPdT); app.usPdT = setTimeout(() => { if (ui.uspop) { ui.uspop.armed = false; render(); } }, 3000); return; }
    t.pts.splice(q.i, 1); if (usens.cur === t.id) FUNCS.usr = usFunc(t); ui.uspop = null; toast(`${t.name}: the point is deleted`); }
}
// ---------------------------------------------------------------- the sensor SENSOR reads by: its type and settings
// The Sensor tab (in the reading's section while SENSOR measures) and Settings > Measurement > Temperature show the
// same thing: the type in use - a thermocouple, an RTD, a thermistor, the 1N4148 or one of the user's sensors - and its
// settings. A category picked in the tab is what SENSOR reads by, at once.
const US_TC = ['B', 'E', 'J', 'K', 'N', 'R', 'S', 'T'];
const US_RTD = [['iec', '385 IEC', '385 (IEC 60751)', 'Alpha 0.00385055, -200 to 850 °C'],
  ['din', '385 DIN', '385 (DIN 43760)', 'Alpha 0.00385, -200 to 660 °C'], ['391', '391', '391', 'Alpha 0.003911, -200 to 660 °C'],
  ['392', '392', '392', 'Alpha 0.003926, -200 to 660 °C']];
// the thermistor parts: YSI's 44000 series on their curves (a +/-0.1 C twin named with its part), then parts on the
// beta model - [word, name, R25, beta, maker]
const US_THER = [['ysi44001', 'YSI 44001A', 100, 2854], ['ysi44002', 'YSI 44002A', 300, 3118], ['ysi44003', 'YSI 44003A / 44035', 1000, 3271],
  ['ysi44004', 'YSI 44004 / 44033', 2252, 3891], ['ysi44005', 'YSI 44005 / 44030', 3000, 3891], ['ysi44007', 'YSI 44007 / 44034', 5000, 3891],
  ['ysi44017', 'YSI 44017 / 44037', 6000, 3891], ['ysi44016', 'YSI 44016 / 44036', 1e4, 3891], ['ysi44006', 'YSI 44006 / 44031', 1e4, 3574],
  ['ysi44008', 'YSI 44008 / 44032', 3e4, 3810], ['ysi44011', 'YSI 44011', 1e5, 3988], ['ysi44014', 'YSI 44014', 3e5, 4276], ['ysi44015', 'YSI 44015', 1e6, 4582],
  ['b10k', '10k 3950', 1e4, 3950, 'Generic probe'], ['b100k', '100k 3950', 1e5, 3950, 'Generic probe'], ['b103at', '103AT-2', 1e4, 3435, 'Semitec'],
  ['bncp', 'NCP18XH103', 1e4, 3380, 'Murata']];
const usTher = w => US_THER.find(t => t[0] === w);
const US_CATS = [['tc', 'Thermocouple'], ['rtd', 'RTD'], ['ther', 'Thermistor'], ['diode', '1N4148'], ['user', 'Your sensors']];
const sens = { type: 'tc', view: 'tc', tc: 'K', fixed: false, jc: 20, rtd: 'iec', r0: 100, four: false, ther: 'ysi44006', r25: 1e4, beta: 3950,
  vf: 0.62, tref: 25, slope: -2 };
const usOhms = r => siAuto(r, SI_UNITS['Ω']);
const usTherName = () => sens.ther === 'own' ? 'Its own' : usTher(sens.ther)[1];
const usTherNote = t => t[4] ? `${t[4]}: ${usOhms(t[2])}, ${t[3]} K` : `${usOhms(t[2])}, B0/50 ${t[3]} K`;
// what the range button says: the type in use (4W on four wires), or the user's sensor by its name
function usLabel() {
  if (sens.type === 'user') { const s = usens.get(usens.cur); return s ? s.name : 'Your sensors'; }
  const w4 = (sens.type === 'rtd' || sens.type === 'ther') && sens.four ? ' 4W' : '';
  return ({ tc: `TC ${sens.tc}`, rtd: 'RTD', ther: 'Thermistor', diode: '1N4148' })[sens.type] + w4;
}
// a category picked: what SENSOR reads by from now on (the user's: the one last used, else the first)
function usCat(k) {
  sens.view = k;
  if (k === 'user') { const id = usens.get(usens.last) ? usens.last : (usens.list[0] || {}).id; if (id != null) usMeasure(id); else sim.touch(); return; }
  sens.type = k; usens.cur = null;
  if (sim.fn !== 'temp') sim.setFn('temp'); else sim.touch();
}
// The Sensor tab: the categories in a column at the left, the one in use lit; its choices and settings at the right, a
// row each - its name, its controls at the row's end; the user's sensors as tiles, EDIT (the one in use, on its page
// in Settings) and NEW at the right
function usSensorView(A, top, bottom) {
  const n = US_CATS.length, gap = 4, rh = Math.min(GT.RH, Math.floor((bottom - top - (n - 1) * gap) / n));
  const cats = US_CATS.map(([k, w], i) => B(`us:cat|${k}`, (sens.view === k ? 'on ' : '') + 'hit44c',
    `position:absolute;left:${A.x0}px;top:${top + i * (rh + gap)}px;width:${W2}px;height:${rh}px;padding:0 12px;justify-content:flex-start;font-size:14px`, w)).join('');
  const x0 = A.x0 + W2 + 24, w = A.x1 - x0;
  const seg = opts => `<span class="sseg">${opts.map(([act, label, on]) => B(act, (on ? 'on ' : '') + 'hit44c',
    `flex:none;min-width:${GT.KW}px;height:${CTL_H}px;padding:0 12px;font-size:14px;position:relative`, label)).join('')}</span>`;
  const box = (act, value, wd = W2) => `<button class="sinput" data-act="${act}" style="width:${wd}px">${value}</button>`;
  const fact = t => `<span class="sfact">${t}</span>`;
  const row = (i, name, ctl) => `<div class="a" style="left:${x0}px;top:${top + i * (GT.TH + 8)}px;width:${w}px;height:${GT.TH}px;display:flex;align-items:center;gap:12px;font-size:16px">`
    + `<span style="flex:1;min-width:0">${name}</span>${ctl}</div>`;
  const wires = seg([['us:wires|0', '2-wire', !sens.four], ['us:wires|1', '4-wire', sens.four]]);
  let right = '';
  if (sens.view === 'tc') right = row(0, 'Type', seg(US_TC.map(t => [`us:tc|${t}`, t, sens.tc === t])))
    + row(1, 'Cold junction', seg([['us:jn|0', 'Internal', !sens.fixed], ['us:jn|1', 'Fixed', sens.fixed]]))
    + (sens.fixed ? row(2, 'Fixed at', box('set:kb:usjc', `${sens.jc} °C`)) : row(2, '<span class="dim">Measured beside the jacks</span>', fact('24.1 °C')));
  else if (sens.view === 'rtd') right = row(0, 'Curve', seg(US_RTD.map(([k, short]) => [`us:rtdc|${k}`, short, sens.rtd === k])))
    + row(1, 'R0', box('set:kb:usr0', `${sens.r0} Ω`)) + row(2, 'Wires', wires);
  else if (sens.view === 'ther') { const t = usTher(sens.ther), beta = sens.ther === 'own' || (t && t[4]);
    right = row(0, 'Part', `<button class="b sdrop${ui.dd === 'thpart' ? ' act' : ''}" data-act="dd:thpart" style="width:${W3}px"><span class="sdt">${usTherName()}</span>${CARET}</button>`)
      + (beta ? row(1, 'R25 and B', box('set:kb:usr25', usOhms(sens.r25)) + box('set:kb:usbeta', `${sens.beta} K`))
        : row(1, '<span class="dim">Its curve</span>', fact(`Steinhart-Hart, ${usTherNote(t)}`)))
      + row(2, 'Wires', wires); }
  else if (sens.view === 'diode') right = row(0, 'Calibrate', box('set:kb:usdcal', `${sens.vf.toFixed(4)} V at ${sens.tref} °C`, W3))
    + row(1, 'Slope', box('set:kb:usdslope', `${sens.slope} mV/K`))
    + row(2, '<span class="dim">Type its temperature now: its forward voltage now is taken</span>', '');
  else {
    // the user's sensors: as many tiles a row as fit beside EDIT and NEW, in a grid that scrolls when there are more
    // rows than the panel holds (the next row cut at its foot says so)
    const cmdX = A.x1 - GT.RW, cols = Math.max(1, Math.floor((cmdX - 16 - x0 + 8) / (W2 + 8))), gw = cols * W2 + (cols - 1) * 8;
    right = (usens.list.length ? `<div class="a clist" style="left:${x0}px;top:${top}px;width:${gw}px;height:${bottom - top}px;display:grid;grid-template-columns:repeat(${cols},${W2}px);grid-auto-rows:${CTL_H}px;gap:8px;align-content:start">`
      + usens.list.map(u => B(`us:pick|${u.id}`, (sens.type === 'user' && usens.cur === u.id ? 'on ' : '') + 'hit44c',
        `height:${CTL_H}px;padding:0 12px;flex-direction:column;align-items:flex-start;justify-content:center;gap:1px`,
        `<span style="font-size:14px;line-height:16px">${u.name}</span><span style="font-size:12px;line-height:14px;opacity:.75;font-weight:400">${usFnShort(u.fn)} to ${u.unit}</span>`)).join('') + '</div>'
      : `<div class="a dim" style="left:${x0}px;top:${top + 10}px;font-size:16px">None yet: NEW makes one, its points measured or typed in Settings</div>`)
      + B('us:edit', usens.list.length ? '' : 'off', `${BTN_STYLE};position:absolute;left:${cmdX}px;top:${top}px`, 'EDIT')
      + B('us:newsensor', '', `${BTN_STYLE};position:absolute;left:${cmdX}px;top:${top + CTL_H + 8}px`, 'NEW');
  }
  return cats + right;
}
// the thermistor parts under the tab's Part button: over the reading's card, from under the rail, more than fit scroll
function usTherList() {
  // (down to the section's foot, over the rows it would half cover; it opens on the part in use)
  const w = W3 + 2 * GT.GAP, x = GT.R - 16 - w, y = GT.M + GT.RH + GT.GAP, h = GT.keysTop - GT.GAP - y;
  return `<div class="a" data-act="ui:dd:0" style="left:0;top:0;width:1024px;height:600px;z-index:34"></div>`
    + `<div class="a clist" data-scroll-on style="box-sizing:border-box;left:${x}px;top:${y}px;width:${w}px;height:${h}px;padding:${GT.GAP}px;z-index:35;background:var(--panel);border:1px solid var(--bl);border-radius:6px">`
    + US_THER.map(t => B(`us:ther|${t[0]}`, sens.ther === t[0] ? 'on' : '', `flex:none;height:${GT.TH + 4}px;padding:0 12px;flex-direction:column;align-items:flex-start;justify-content:center;gap:1px`,
      `<span style="font-size:15px">${t[1]}</span><span style="font-size:12px;opacity:.75;font-weight:400">${usTherNote(t)}</span>`)).join('') + '</div>';
}
// Settings > Measurement > Temperature: the same as the tab - the type in use (a list of them all, the user's sensors
// at its end), then its rows
const usTypeMenu = () => [...US_TC.map(t => ({ name: `TC ${t}`, note: 'Thermocouple', on: sens.type === 'tc' && sens.tc === t, act: `set:us:tc|${t}` })),
  { name: 'RTD', note: 'Platinum, on its curve', on: sens.type === 'rtd', act: 'set:us:cat|rtd' },
  { name: 'Thermistor', note: 'A YSI part or one on the beta model', on: sens.type === 'ther', act: 'set:us:cat|ther' },
  { name: '1N4148', note: 'A diode on a line', on: sens.type === 'diode', act: 'set:us:cat|diode' },
  ...usens.list.map(u => ({ name: u.name, note: `Yours: ${usFnShort(u.fn)} to ${u.unit}`, on: sens.type === 'user' && usens.cur === u.id, act: `set:us:pick|${u.id}` }))];
const usRtdMenu = () => US_RTD.map(([k, , name, note]) => ({ name, note, on: sens.rtd === k, act: `set:us:rtdc|${k}` }));
const usTherMenu = () => US_THER.map(t => ({ name: t[1], note: usTherNote(t), on: sens.ther === t[0], act: `set:us:ther|${t[0]}` }));
function usTypeRows({ menu, typed, seg, link }) {
  const wires = seg('Wires', 'uswires', [{ label: '2-wire', act: 'set:us:wires|0', on: !sens.four }, { label: '4-wire', act: 'set:us:wires|1', on: sens.four }],
    { note: sens.four ? 'Sense HI and LO to it as well' : 'HI and LO only: keep the leads short' });
  if (sens.type === 'tc') return [seg('Cold junction', 'usjn', [{ label: 'Internal', act: 'set:us:jn|0', on: !sens.fixed }, { label: 'Fixed', act: 'set:us:jn|1', on: sens.fixed }],
    { note: sens.fixed ? 'A temperature you know: an ice bath, a reference block' : 'Measured beside the jacks' }),
    ...(sens.fixed ? [typed('Fixed at', 'usjc', `${sens.jc} °C`, { note: 'In °C, -20 to 80' })] : [])];
  if (sens.type === 'rtd') return [menu('Curve', 'rtdcurve', US_RTD.find(r => r[0] === sens.rtd)[2], { note: 'The alpha it is sold with' }),
    typed('R0', 'usr0', `${sens.r0} Ω`, { note: 'Its resistance at 0 °C: a Pt100’s is 100 Ω' }), wires];
  if (sens.type === 'ther') { const t = usTher(sens.ther), beta = sens.ther === 'own' || (t && t[4]);
    return [menu('Thermistor', 'thpart', usTherName(), { note: beta ? 'A part sets R25 and B' : `Steinhart-Hart curve, ${usTherNote(t)}` }),
      ...(beta ? [typed('R25', 'usr25', usOhms(sens.r25), { note: 'Its resistance at 25 °C' }), typed('B constant', 'usbeta', `${sens.beta} K`)] : []), wires]; }
  if (sens.type === 'diode') return [typed('Calibrate', 'usdcal', `${sens.vf.toFixed(4)} V at ${sens.tref} °C`, { note: 'Type its temperature now' }),
    typed('Slope', 'usdslope', `${sens.slope} mV/K`)];
  const u = usens.get(usens.cur);
  return u ? [link(u.name, `yours, ${usFnName(u.fn)} to ${u.unit}`, 'Its page', `set:page:usens-${u.id}`)] : [];
}
