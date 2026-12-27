// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// The Calibration section's model: the factory's points of every range the meter decodes by a file (caldata.js), the
// user's own points over them - kept apart, the factory's files are never written - whether the meter reads by
// them, the guided step that measures a point, and the export to the USB stick.
'use strict';

// the functions read by a calibration file, in the section's order: the demo's key and the file's function number
// (frequency and period are counted against the crystal, the sensor has no file: none of them is here)
const CAL_FUNCS = [['dcv', 0], ['acv', 1], ['dci', 2], ['aci', 3], ['2w', 4], ['4w', 5], ['cap', 6], ['cont', 7], ['diode', 8]];
// the section's categories, in the meter's order: a function each, resistance's two together (frequency and power after
// them, as pages of their own)
const CAL_CATS = [['dcv', 'DC volts', ['dcv']], ['acv', 'AC volts', ['acv']], ['dci', 'DC current', ['dci']], ['aci', 'AC current', ['aci']],
  ['res', 'Resistance', ['2w', '4w']], ['cap', 'Capacitance', ['cap']], ['cont', 'Continuity', ['cont']], ['diode', 'Diode', ['diode']]];
const CAL_CAT_OF = fn => (fn === '2w' || fn === '4w' ? 'res' : fn);
// a day as the section's lines say it: "19 Dec", or "19 Dec 2026" with the year
const calDay = (d, year = false) => d ? `${d.getDate()} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][d.getMonth()]}${year ? ' ' + d.getFullYear() : ''}` : '';
// the file a range reads by: DC current's 3 A by 1 A's, 10 A and AC current's 3 A by the top one (the meter's own rule, range::stock_index)
const calKey = (fn, r) => { const fid = CAL_FUNCS.find(x => x[0] === fn)[1]; return `${fid}_${fid === 2 && r === 5 ? 4 : fid === 2 || fid === 3 ? Math.min(r, 5) : r}`; };
// the ranges that show to 140 % set by hand: a point at 130 % is offered on them (AC volts on its one side)
const CAL_SLOTS = { '0_0': [1.3, -1.3], '0_1': [1.3, -1.3], '1_0': [1.3], '1_1': [1.3] };
// the readings a point is the mean of
const CAL_N = 32;

const cal = {
  unc: null,        // the reference's uncertainty, % of its value: asked once, at the first point
  mine: {},         // a file's key -> the user's points: { ref, count, how: 'measured' | 'typed', when, over }
  step: null,       // the guided step: { key, fn, r, ref, over, phase: 'set' | 'run' | 'done', got, count, sd }
  exported: null,   // the folder of the last export

  // a range's unit and its scale from the base unit (mV, 1e3 on 100 mV); its full scale in that unit
  unit(fn, r) { const q = FUNCS[fn].ranges[r]; return { u: q[1], k: q[2], fs: q[0] * q[2] }; },
  label(fn, r) { const { u, fs } = this.unit(fn, r); return `${+fs.toPrecision(4)} ${u}`; },
  two(fn) { return ['dcv', 'dci'].includes(fn); },
  // a reference in its range's unit, signed where the function reads both ways
  refText(fn, r, ref) { const { u } = this.unit(fn, r), s = ref > 0 && this.two(fn) ? '+' : ref < 0 ? MINUS : '';
    return `${s}${+Math.abs(ref).toPrecision(6)} ${u}`; },
  countText(c) { const n = Math.round(c), t = String(Math.abs(n)).replace(/\B(?=(\d{3})+$)/g, '.'); return (n < 0 ? MINUS : '') + t; },

  // a range's points as it reads by them: the factory's, each the user's in its place where one replaces it, the
  // user's added ones, and the 130 % places nobody has measured yet - the largest reference first
  points(fn, r) {
    const key = calKey(fn, r), fac = CALDATA[key] || [], own = this.mine[key] || [], { fs } = this.unit(fn, r);
    const out = fac.map(([count, ref], i) => { const o = own.find(p => p.over === i);
      return o ? { ...o, i, fac: { count, ref } } : { ref, count, how: 'factory', i }; });
    own.filter(p => p.over == null).forEach(p => out.push({ ...p, i: null }));
    // (a point of the user's within 5 % of the range from the place fills it)
    for (const s of CAL_SLOTS[key] || []) if (!out.some(p => Math.abs(p.ref - s * fs) < 0.05 * fs)) out.push({ ref: s * fs, count: null, how: 'none', i: null });
    return out.sort((a, b) => b.ref - a.ref);
  },
  ownCount(key) { return (this.mine[key] || []).length; },
  ownRanges() { return Object.values(this.mine).filter(l => l.length).length; },
  // the meter reads this range by some point of the user's
  inUse(fn, r) { return CAL_FUNCS.some(x => x[0] === fn) && this.ownCount(calKey(fn, r)) > 0; },

  // the count the factory's points give a value (the inverse of the decode's straight lines), and what they read a
  // count as: the demo's factory is a little short past its outermost point (where a point of 130 % helps)
  countOf(fn, r, v) { const { k } = this.unit(fn, r), x = v * k, p = this.sorted(calKey(fn, r)); return lerp(p, x, 1, 0); },
  factoryReads(fn, r, v) { const { fs, k } = this.unit(fn, r), over = Math.max(0, Math.abs(v * k) - fs);
    return v * (1 - 1.4e-4 * over / (0.3 * fs)); },
  sorted(key) { return (CALDATA[key] || []).map(([c, f]) => [f, c]).sort((a, b) => a[0] - b[0]); },

  // the guided step: what it measures and over what point; MEASURE takes CAL_N readings (the input is the reference)
  open(fn, r, ref = null, over = null) {
    const { k } = this.unit(fn, r);
    this.step = { key: calKey(fn, r), fn, r, ref: ref == null ? null : { v: ref / k, u: this.unit(fn, r).u }, over, phase: 'set', got: [], count: null, sd: null };
  },
  ready() { return this.step && this.step.ref && this.unc != null; },
  measure() { const s = this.step; if (!this.ready()) return; s.phase = 'run'; s.got = []; s.was = [sim.scenario, sim.pin]; sim.scenario = 'pin'; sim.pin = s.ref.v; },
  // the signal the demo had before the reference was put on the input
  unpin() { const s = this.step; if (s && s.was) { [sim.scenario, sim.pin] = s.was; s.was = null; } },
  // a reading during the step: the factory's view of the reference, a little noise; CAL_N of them make the point
  tick() { const s = this.step; if (!s || s.phase !== 'run') return;
    const { fs, k } = this.unit(s.fn, s.r), v = this.factoryReads(s.fn, s.r, s.ref.v) + 3e-6 * fs / k * gauss();
    s.got.push(this.countOf(s.fn, s.r, v));
    if (s.got.length >= CAL_N) { const m = s.got.reduce((a, b) => a + b, 0) / s.got.length;
      s.count = m; s.sd = Math.sqrt(s.got.reduce((a, b) => a + (b - m) ** 2, 0) / (s.got.length - 1)); s.phase = 'done'; this.unpin(); }
  },
  // the point measured: in the factory's point's place (over), or the user's at the same reference replaced
  save() { const s = this.step, { k, fs } = this.unit(s.fn, s.r), ref = s.ref.v * k, same = p => Math.abs(p.ref - ref) < 1e-9 * fs;
    const l = (this.mine[s.key] = (this.mine[s.key] || []).filter(p => s.over != null ? p.over !== s.over : p.over != null || !same(p)));
    l.push({ ref, count: Math.round(s.count), how: 'measured', when: new Date(), over: s.over }); this.step = null; },
  discard() { this.unpin(); this.step = null; },
  // a point typed over: its reference or its count (a factory point becomes the user's, over it)
  type(fn, r, at, what, value) {
    const key = calKey(fn, r), p = this.points(fn, r).find(q => q.ref === at.ref && q.i === at.i), l = (this.mine[key] = this.mine[key] || []);
    const old = l.find(q => (at.i != null && q.over === at.i) || (at.i == null && q.ref === at.ref));
    const next = { ref: p.ref, count: p.count, how: 'typed', when: new Date(), over: at.i, [what]: value };
    if (old) Object.assign(old, next); else l.push(next);
  },
  // back to the factory's: one point, or a whole range
  undo(fn, r, at) { const key = calKey(fn, r); this.mine[key] = (this.mine[key] || []).filter(q => !((at.i != null && q.over === at.i) || (at.i == null && q.ref === at.ref))); },
  reset(fn, r) { delete this.mine[calKey(fn, r)]; },
  // the export: the factory's files as they are, the user's, and every point in a table, in a folder of its date
  export() { const d = nowD(), p = n => String(n).padStart(2, '0');
    this.exported = `OpenDM858/calibration/${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}`; },
};

// y at x on the straight lines through points [x, y] sorted by x (extended past the ends); xi, yi: their indices
function lerp(pts, x, yi = 1, xi = 0) {
  if (pts.length < 2) return NaN;
  let a = pts[0], b = pts[1];
  for (let i = 1; i < pts.length; i++) { a = pts[i - 1]; b = pts[i]; if (x <= b[xi]) break; }
  return a[yi] + (x - a[xi]) / (b[xi] - a[xi]) * (b[yi] - a[yi]);
}

// ---------------------------------------------------------------- the section's pages
// the section: whether the meter reads by the user's points and the reference's uncertainty, a card per function with
// a row per range (its page), and the export. A range's page: its points, largest first - the user's in the factory's
// places, the 130 % places nobody has measured - then ADD and back to the factory's. The guided step's page: the
// reference, its true value and uncertainty, the reading now, MEASURE, and what the point came out as.
function calRows(page, { sw, typed, fact, cmd }) {
  const m = page && /^(cal|calstep)-([^-]+)-(\d+)$/.exec(page), unc = cal.unc == null ? '' : siText({ v: cal.unc, u: '%' });
  // the section: one line on what the meter reads by; a tile per category - its ranges, what of them is yours - then
  // the crystal's and power's; the export
  if (!page) {
    const st = cal.status(), pl = (x, w) => `${x} ${w}${x === 1 ? '' : 's'}`;
    const line = st.values ? `Yours on ${pl(st.values, 'value')} in ${pl(st.ranges, 'range')}, newest ${calDay(st.newest, true)}${st.out ? `; ${st.out} inactive` : ''}`
      : 'Every range reads by the factory’s calibration';
    return [{ t: 'note', sev: 'info', text: line }, { g: 'Functions' },
      ...CAL_CATS.map(([cat, name, fns]) => {
        const rs = fns.flatMap(fn => FUNCS[fn].ranges.map((q, r) => [fn, r])), own = rs.filter(([fn, r]) => cal.yours(fn, r)).length;
        const span = rs.length === 1 ? cal.label(...rs[0]) : `${cal.label(...rs[0])} to ${cal.label(...rs[rs.length - 1])}`;
        return { t: 'link', name, note: cat === 'res' ? `2-wire and 4-wire, ${span}` : span, value: own ? `${own} of ${rs.length} ranges yours` : 'Factory', act: `set:page:calf-${cat}` };
      }),
      { t: 'link', name: 'Frequency', note: 'The counter’s crystal', value: cal.xtalText(), act: 'set:page:calfreq' },
      { t: 'link', name: 'Power', note: 'Zeros, volts’ scale, amps’ reference ratio', value: 'Nominal', act: 'set:page:calpower' },
      { g: 'Files' },
      cmd('Export to the USB stick', 'EXPORT', 'set:cal:export', { off: !ui.usb,
        note: !ui.usb ? 'No USB stick' : cal.exported ? `Last: ${cal.exported}` : 'The factory’s files as they are, yours, and every point in a table' })];
  }
  // a category: its ranges, a tile each - resistance's 2-wire and 4-wire each under its title
  const fc = /^calf-(.+)$/.exec(page);
  if (fc) { const [, , fns] = CAL_CATS.find(c => c[0] === fc[1]);
    return fns.flatMap(fn => [{ g: fns.length > 1 ? (fn === '2w' ? '2-wire' : '4-wire') : '' }, ...FUNCS[fn].ranges.map((q, r) => {
      const own = cal.yours(fn, r), when = cal.newest(fn, r);
      return { t: 'link', name: cal.label(fn, r), value: own ? `${own} of yours, newest ${calDay(when)}` : 'Factory', act: `set:page:cal-${fn}-${r}` };
    })]);
  }
  // frequency: the counter's crystal - in use, the meter's own (timed against NTP, the factory's), yours
  if (page === 'calfreq') { const x = cal.xtal;
    return [{ g: '' }, fact('In use', cal.ppm(cal.xtalNow().ppm, 2), { note: `What the counter reads by: ${cal.xtalNow().from}` }),
      { g: 'The meter’s own' },
      fact('Timed against NTP', x.timed == null ? 'Not yet' : cal.ppm(x.timed, 1), { note: x.timed == null ? 'Timed while the network’s time holds the clock' : 'This run’s, timed again every few minutes' }),
      fact('The factory’s', cal.ppm(x.factory, 2), { note: 'From cali_10_0.cal' }),
      { g: 'Yours' },
      typed('Your figure', 'calxtal', x.yours == null ? '' : cal.ppm(x.yours, 2), { hint: 'not set', note: 'A crystal error you measured, + when fast; it goes before the meter’s own' }),
      cmd('Back to automatic', 'RESET', 'set:cal:xtalclear', { off: x.yours == null, note: 'Your figure goes: the counter reads by the meter’s own' })];
  }
  // power: its three steps, a tile each to the step's page, and back to nominal
  if (page === 'calpower') return [{ g: '' },
    { t: 'link', name: 'Zeros', note: 'Of every current range and of the volts, every lead out', value: 'Not taken', act: 'set:cal:pstep|Zeros' },
    { t: 'link', name: 'Volts’ scale', note: 'Against DC volts, 1 V to 40 V on HI and LO', value: 'Nominal', act: 'set:cal:pstep|Volts’ scale' },
    { t: 'link', name: 'Amps’ reference ratio', note: '1 A to 10 A, against DC current through A', value: 'Nominal', act: 'set:cal:pstep|Amps’ reference ratio' },
    { g: '' },
    cmd('Back to nominal', 'RESET', 'set:cal:preset', { off: true, note: 'Power reads on its nominal zeros and scales' })];
  const fn = m[2], r = +m[3], key = calKey(fn, r);
  if (m[1] === 'cal') {
    const gs = cal.groups(fn, r);
    const yours = gs.some(g => typeof g.use === 'number' || (g.fac && g.out));
    return [{ g: '' }, { t: 'calscale', fn, r },
      ...gs.flatMap(g => [{ g: '' }, { t: 'calhead', fn, r, val: g }, ...(g.place ? [{ t: 'calitem', fn, r, val: g, out: true }] : [...g.meas.map(x => ({ t: 'calitem', fn, r, val: g, m: x })), ...(g.fac ? [{ t: 'calitem', fn, r, val: g, m: null }] : []), { t: 'calitem', fn, r, val: g, out: true }])]),
      { g: '' },
      cmd('Add a value', 'ADD', `set:cal:addv|${fn}|${r}`, { note: 'A value of your own on this range, then its first measurement' }),
      { g: 'This range' },
      cmd('Back to the factory’s', ui.confirm === 'calreset' ? 'CONFIRM' : 'RESET', 'set:arm:calreset',
        { armed: ui.confirm === 'calreset', off: !yours, note: 'Every value uses the factory’s measurement; yours stay listed' })];
  }
  const s = cal.step; if (!s) return [];
  const ref = s.ref ? siText(s.ref) : '';
  const rows = [{ t: 'note', sev: 'info', text: `Put a steady ${ref || 'voltage'} on the input from your reference${ref ? '' : ' and type its true value'}. The point is the mean of ${CAL_N} readings.` },
    { g: 'Reference' },
    typed('True value', 'calstepref', ref, { hint: 'not set', off: s.phase === 'run' }),
    typed('Its uncertainty', 'calunc', unc, { hint: 'not set', off: s.phase === 'run', note: cal.unc == null ? 'Asked once: it goes with every point of yours' : '' }),
    { g: 'Measurement' },
    fact('Reading now', '', { hook: 'calNow' })];
  if (s.phase !== 'done') rows.push(cmd(s.phase === 'run' ? `Measuring: ${s.got.length} of ${CAL_N}` : 'Measure the point', 'MEASURE', 'set:cal:run',
    { off: !cal.ready() || s.phase === 'run', note: !s.ref ? 'Type the true value first' : cal.unc == null ? 'Type its uncertainty first' : '' }));
  else {
    const { k, u } = cal.unit(fn, r), was = lerp(cal.sorted(key), s.count, 0, 1), truth = s.ref.v * k, d = was - truth;
    rows.push(fact('Count', `${cal.countText(s.count)} ± ${Math.round(s.sd)}`),
      fact('The factory’s points read it as', cal.refText(fn, r, was)),
      fact('Off by', `${d >= 0 ? '+' : MINUS}${+Math.abs(d).toPrecision(3)} ${u}, ${(Math.abs(d / truth) * 100).toFixed(4)} %`),
      cmd('Save the point', 'SAVE', 'set:cal:save', { note: s.over != null ? 'In the factory’s point’s place' : 'Beside the factory’s points' }),
      cmd('Measure it again', 'AGAIN', 'set:cal:run'));
  }
  return rows;
}
// whose a point is: the factory's, or the user's - measured or typed, when, and over which factory point
function calWhose(fn, r, p) {
  if (p.how === 'factory') return 'Factory';
  const w = p.when ? `${p.when.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })}, ${p.when.toTimeString().slice(0, 5)}` : '';
  return `Yours, ${p.how} ${w}${p.fac ? ` — the factory’s was ${cal.countText(p.fac.count)}` : ''}`;
}
// a point's list: measure it again, type its reference or its count, and back to the factory's (or remove one added)
function calMenu(menu) {
  const [, fn, rr, ii, rf] = menu.split('|'), at = `${fn}|${rr}|${ii}|${rf}`, r = +rr;
  const p = cal.points(fn, r).find(q => String(q.i ?? '') === ii && String(q.ref) === rf), out = [
    { name: 'Measure it again', note: 'With your reference on the input', act: 'set:cal:again|' + at },
    { name: 'Type the reference', note: 'Its true value, as on a certificate', act: 'set:cal:edit|calref|' + at },
    { name: 'Type the count', note: 'The converter’s count for it', act: 'set:cal:edit|calcount|' + at }];
  if (p && p.how !== 'factory') out.push(p.i != null
    ? { name: 'Back to the factory’s', note: `${cal.refText(fn, r, p.fac.ref)} at ${cal.countText(p.fac.count)}`, act: 'set:cal:undo|' + at }
    : { name: 'Remove it', note: 'A point of yours beside the factory’s', act: 'set:cal:undo|' + at });
  return out;
}
// the keyboards: the reference's uncertainty (%), the step's true value and a point's reference (the range's units),
// a point's count (digits, signed)
function calKb(key) {
  if (key === 'calunc') return { kind: 'si', name: 'Reference uncertainty, % of its value', units: ['%'], min: 0, max: 1, hint: '0 to 1 %', cur: { v: cal.unc ?? 0, u: '%' }, set: q => { cal.unc = q.v; } };
  if (key === 'calxtal') return { kind: 'si', name: 'Your figure for the crystal', units: ['ppm'], min: -200, max: 200, neg: true, hint: '+ when fast', cur: { v: cal.xtal.yours ?? 0, u: 'ppm' },
    set: q => { cal.xtal.yours = q.v; } };
  const inUnits = (fn, r, cur, name, set) => { const { u, k, fs } = cal.unit(fn, r), units = SI_UNITS[siBase(u)] || [u], two = cal.two(fn), lim = 1.5 * fs / k;
    return { kind: 'si', name, units, min: two ? -lim : 0, max: lim, neg: two, hint: `${siAuto(two ? -lim : 0, units)} to ${siAuto(lim, units)}`, cur, set }; };
  // the measurement popup's boxes: the reference's exact value, its uncertainty (% and floor), a typed count
  const cp = ui.cpop;
  if (cp && key === 'calpat') { const { u, k } = cal.unit(cp.fn, cp.r);
    return { ...inUnits(cp.fn, cp.r, { v: cp.at / k, u }, 'Value', q => { const at = q.v * k; if (cp.ref === cp.at) cp.ref = at; cp.at = at; }), hint: 'the point on the range' }; }
  if (cp && key === 'calpref') { const { u, k } = cal.unit(cp.fn, cp.r);
    return { ...inUnits(cp.fn, cp.r, { v: cp.ref / k, u }, 'Reference’s exact value', q => { cp.ref = q.v * k; }), hint: 'as its certificate gives it' }; }
  if (cp && key === 'calppct') return { kind: 'si', name: 'Its uncertainty, % of the value', units: ['%'], min: 0, max: 1, hint: '0 to 1 %', cur: { v: cp.pct ?? 0, u: '%' }, set: q => { cp.pct = q.v; } };
  if (cp && key === 'calpfloor') { const { u } = cal.unit(cp.fn, cp.r), units = SI_UNITS[siBase(u)] || [u], low = units[units.length - 1];
    return { kind: 'si', name: 'Its uncertainty, the floor', units, min: 0, max: 1, hint: 'its fixed part', cur: { v: (cp.floor ?? 0) / siScale(low), u: low }, set: q => { cp.floor = q.v; } }; }
  if (cp && key === 'calpcount') return { kind: 'num', name: 'Count', sign: true, neg: (cp.count ?? 0) < 0, hint: 'up to 7 digits', cur: String(Math.abs(Math.round(cp.count ?? 0))),
    ok: t => /^\d{1,7}$/.test(t), set: (t, neg) => { cp.count = (neg ? -1 : 1) * +t; cp.read = false; } };
  if (key === 'calstepref' && cal.step) { const s = cal.step;
    return inUnits(s.fn, s.r, s.ref || { v: 0, u: cal.unit(s.fn, s.r).u }, 'True value of the reference', q => { s.ref = q; }); }
  const m = /^(calref|calcount)\|([^|]+)\|(\d+)\|(\d*)\|(.+)$/.exec(key); if (!m) return null;
  const fn = m[2], r = +m[3], at = { i: m[4] === '' ? null : +m[4], ref: +m[5] }, p = cal.points(fn, r).find(q => q.i === at.i && q.ref === at.ref);
  if (!p) return null;
  const { u, k } = cal.unit(fn, r), name = cal.refText(fn, r, p.ref);
  if (m[1] === 'calref') return inUnits(fn, r, { v: p.ref / k, u }, `${name}, true value`, q => { cal.type(fn, r, at, 'ref', q.v * k); });
  return { kind: 'num', name: `${name}, count`, sign: true, neg: p.count < 0, hint: 'up to 7 digits', cur: String(Math.abs(Math.round(p.count ?? 0))),
    ok: t => /^\d{1,7}$/.test(t), set: (t, neg) => { cal.type(fn, r, at, 'count', (neg ? -1 : 1) * +t); } };
}
// ---------------------------------------------------------------- a range's measurements, value by value
// Every value of a range keeps all its measurements: the factory's (its file's point) and each of the user's. One is in
// use: the newest, unless an older one - or the factory's - was made the one in use with USE; a value can be left out
// (the range reads between its neighbours). A measurement of the user's keeps its reference's true value and the
// uncertainty that reference had then, the converter's count and its spread.
const calHist = {};      // a file's key -> { meas: [{ id, at, when, ref, count, sd, pct, floor }], use: { at: id | 'f' }, out: { at: true } }
let calRun = null;       // a value being measured: { key, fn, r, at, got }
let calNextId = 1;

// the demo's history for DC volts 100 mV: two of yours at +100 mV, one at +70, three at 0 V with an older one in use,
// -30 mV left out, -100 mV back on the factory's
(function calSeed() {
  const key = '0_0', d = (y, mo, da, h, mi) => new Date(y, mo - 1, da, h, mi), f = cal.sorted(key);
  // a measurement at the nominal value `at`, against a reference whose exact value is `ref` (a calibrator's or a
  // standard's, as its certificate gives it), the factory's line reading `corr` short of it
  const m = (at, ref, when, corr, pct, floor, sd) => ({ id: calNextId++, at, when, ref, count: Math.round(lerp(f, ref - corr, 1, 0)), sd, pct, floor });
  const a = m(100, 100.0012, d(2026, 12, 19, 14, 5), 0.0120, 0.002, 3e-6, 3), b = m(100, 99.9987, d(2026, 11, 3, 9, 12), 0.0098, 0.005, 5e-6, 4);
  const z1 = m(0, 0, d(2026, 12, 19, 14, 31), -0.0011, 0.002, 3e-6, 2), z2 = m(0, 0, d(2026, 12, 2, 10, 40), -0.0006, 0.002, 3e-6, 2), z3 = m(0, 0, d(2026, 10, 10, 16, 2), -0.0009, 0.005, 5e-6, 3);
  const n = m(-100, -100.0009, d(2026, 11, 3, 9, 40), -0.0102, 0.005, 5e-6, 4);
  calHist[key] = { meas: [a, b, m(70, 70.0006, d(2026, 12, 19, 14, 22), 0.0085, 0.002, 3e-6, 3), z1, z2, z3, n], use: { '0': z2.id, '-100': 'f' }, out: { '-30': true } };
})();

Object.assign(cal, {
  hist(key) { return calHist[key] || (calHist[key] = { meas: [], use: {}, out: {} }); },
  // a range's values, the largest first: each with the factory's point (where its file has one), whether it is a 130 %
  // place nobody has measured, the user's measurements newest first, the one in use ('f' the factory's, none when the
  // value is left out)
  groups(fn, r) {
    const key = calKey(fn, r), { fs } = this.unit(fn, r), h = this.hist(key), at = new Map();
    const near = a => [...at.keys()].find(x => Math.abs(x - a) < 1e-9 * fs);
    const add = a => { const k = near(a); if (k !== undefined) return at.get(k); const g = { at: a, fac: null, place: false }; at.set(a, g); return g; };
    (CALDATA[key] || []).forEach(([count, ref]) => { add(ref).fac = { count, ref }; });
    for (const s of CAL_SLOTS[key] || []) { const g = add(s * fs); if (!g.fac) g.place = true; }
    h.meas.forEach(x => add(x.at));
    return [...at.values()].sort((a, b) => b.at - a.at).map(g => {
      const meas = h.meas.filter(x => Math.abs(x.at - g.at) < 1e-9 * fs).sort((a, b) => b.when - a.when), k = String(g.at), out = !!h.out[k];
      let use = h.use[k];
      if (use === 'f' ? !g.fac : !meas.some(x => x.id === use)) use = meas.length ? meas[0].id : g.fac ? 'f' : null;
      return { ...g, key, meas, out, use: out ? null : use, place: g.place && !meas.length };
    });
  },
  // how far a measurement moves the reading from the factory's line: its true value less what the factory's points
  // read its count as (the range's unit)
  corr(key, x) { return x.ref - lerp(this.sorted(key), x.count, 0, 1); },
  // a range's values that read by a measurement of yours, and its newest measurement's date
  yours(fn, r) { return this.groups(fn, r).filter(g => typeof g.use === 'number' && !g.out).length; },
  newest(fn, r) { const h = calHist[calKey(fn, r)]; return h && h.meas.length ? new Date(Math.max(...h.meas.map(x => +x.when))) : null; },
  // the whole calibration: the values on yours, the ranges they are in, the newest of yours, the values left out
  status() { let values = 0, ranges = 0, out = 0, newest = null;
    for (const [fn] of CAL_FUNCS) FUNCS[fn].ranges.forEach((q, r) => { const gs = this.groups(fn, r), v = gs.filter(g => typeof g.use === 'number' && !g.out).length;
      values += v; ranges += v ? 1 : 0; out += gs.filter(g => g.out).length; const n = this.newest(fn, r); if (n && (!newest || n > newest)) newest = n; });
    return { values, ranges, out, newest }; },
  // the counter's crystal, ppm: yours, timed against NTP, the factory's - the first there is in use
  xtal: { yours: null, timed: null, factory: 37.07 },
  xtalNow() { const x = this.xtal; return x.yours != null ? { ppm: x.yours, from: 'yours' } : x.timed != null ? { ppm: x.timed, from: 'timed against NTP' } : { ppm: x.factory, from: 'the factory’s' }; },
  ppm(v, places) { return `${v >= 0 ? '+' : MINUS}${Math.abs(v).toFixed(places)} ppm`; },
  xtalText() { const n = this.xtalNow(); return `${this.ppm(n.ppm, 2)}, ${n.from}`; },
  useAt(key, at, id) { const h = this.hist(key); h.use[String(at)] = id; delete h.out[String(at)]; },
  outAt(key, at) { const h = this.hist(key), k = String(at); if (h.out[k]) delete h.out[k]; else h.out[k] = true; return !!h.out[k]; },
  delAt(key, id) { const h = this.hist(key); h.meas = h.meas.filter(x => x.id !== id); for (const k in h.use) if (h.use[k] === id) delete h.use[k]; },
  // back to the factory's: every value with a factory point uses it, the others are left out; nothing is deleted
  resetAll(fn, r) { const key = calKey(fn, r), h = this.hist(key);
    for (const g of this.groups(fn, r)) { const k = String(g.at); if (g.fac) { h.use[k] = 'f'; delete h.out[k]; } else if (g.meas.length) h.out[k] = true; } },
  // MEASURE at a value: the readings of the reference on the input - its exact value `ref`, typed first (the nominal
  // value until changed) - counted in place; the new measurement is the one in use
  measureAt(fn, r, at, ref = at) { calRun = { key: calKey(fn, r), fn, r, at, ref, got: 0 }; },
  runTick() {
    const s = calRun; if (!s) return;
    if (++s.got < CAL_N) return;
    const u = { pct: 0.002, floor: 3e-6 }, corr = 0.004 * gauss() * this.unit(s.fn, s.r).fs / 100, h = this.hist(s.key);
    const x = { id: calNextId++, at: s.at, when: nowD(), ref: s.ref, count: Math.round(lerp(this.sorted(s.key), s.ref - corr, 1, 0)), sd: 2 + Math.round(2 * Math.random()), pct: u.pct, floor: u.floor };
    h.meas.push(x); h.use[String(s.at)] = x.id; delete h.out[String(s.at)]; calRun = null;
    toast(`${this.refText(s.fn, s.r, s.at)}: your new measurement is in use`);
  },
  // a value in its range's unit to a digit past the display's five and a half (seven figures at full scale)
  fixText(fn, r, v) { const { u, fs } = this.unit(fn, r), places = Math.max(0, 7 - (Math.floor(Math.log10(Math.abs(fs))) + 1));
    return `${v > 0 && this.two(fn) ? '+' : v < 0 ? MINUS : ''}${Math.abs(v).toFixed(places)} ${u}`; },
});

// when a measurement was made: 21 Dec 2026, 14:05
const calWhen = d => `${d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' })}, ${d.toTimeString().slice(0, 5)}`;
const calAt = (fn, r, at) => `${fn}|${r}|${at}`;
const calSame = (a, b) => Math.abs(a - b) < 1e-12;

// The range as a scale: what reads it, the key, the track with each value's mark where it stands - the measurement in
// use (yours filled, the factory's a ring), a value left out dim, a place nobody has measured faint
function calScaleHtml({ fn, r }) {
  const key = calKey(fn, r), gs = cal.groups(fn, r), { fs } = cal.unit(fn, r), two = cal.two(fn);
  const share = a => two ? (a + 1.3 * fs) / (2.6 * fs) : a / (1.3 * fs), mine = gs.filter(g => typeof g.use === 'number').length, out = gs.filter(g => g.out).length;
  const reads = `${(CALDATA[key] || []).length} factory points from cali_${key}.cal${out ? `, ${out} inactive` : ''}${mine ? `; ${mine} ${mine === 1 ? 'value uses' : 'values use'} yours` : ''}`;
  const mark = (g, x) => { const k = g.place ? 'place' : g.out ? 'out' : typeof g.use === 'number' ? 'own' : 'fac';
    return `<span class="csm ${k}" style="left:calc(${(x * 100).toFixed(3)}% - 7px)"></span>`; };
  const key3 = [['own', 'Yours'], ['fac', 'Factory'], ['out', 'Inactive']].map(([k, w]) => `<span class="csk"><span class="csm ${k}" style="position:static"></span>${w}</span>`).join('');
  const lbl = (x, t, al) => `<span class="csl" style="left:${(x * 100).toFixed(3)}%;transform:translateX(${al})">${t}</span>`;
  return `<div class="cscale"><div class="csh"><span class="dim">${reads}</span><span class="cskeys">${key3}</span></div>`
    + `<div class="cstrack">${gs.map(g => mark(g, share(g.at))).join('')}</div>`
    + `<div class="cslabels">${lbl(0, cal.refText(fn, r, two ? -1.3 * fs : 0), '0')}${two ? lbl(0.5, '0', '-50%') : ''}${lbl(1, cal.refText(fn, r, 1.3 * fs), '-100%')}</div></div>`;
}

// A value's header: the value, what stands there while it is measured or when nothing is (a place nobody measured),
// and MEASURE, the card's one command
function calHeadHtml({ fn, r, val: g }) {
  const at = calAt(fn, r, g.at), note = '';
  // "+": a new measurement at this value (the popup); in the column of the items' menu buttons, under it
  const add = `<button class="b cadd" data-act="set:cal:mv|${at}" aria-label="Add a measurement">`
    + '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.5V14.5M1.5 8H14.5" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg></button>';
  if (app.calOne && !g.place) return `<div class="chead line${g.out ? ' idle' : ''}"><span class="cv">${cal.refText(fn, r, g.at)}</span>`
    + `<span class="clh">Reference</span><span class="clh">Uncertainty</span><span class="clh">Count</span><span class="cmslot">${add}</span></div>`;
  return `<div class="chead${g.out ? ' idle' : ''}"><span class="cv">${cal.refText(fn, r, g.at)}</span><span class="cvn">${note}</span><span class="cmslot">${add}</span></div>`;
}

// A value's measurements as a choice: a list item each - yours newest first, the factory's, then "Inactive" - the one
// in use chosen. A tap on an item makes it the one in use. Each item: the choice's mark; when it was made; under it,
// smaller, what it was made against (the true value and that reference's uncertainty then) and its count with their
// spread. Yours end in a menu: edit it, delete it.
// the choice's mark: a ring and its dot drawn as one picture, so they stay round one centre at any scale (the demo's
// screen is zoomed; a ring's border and a dot as two boxes land on different device pixels)
const CAL_RADIO = '<span class="cradio"><svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><circle class="crr" cx="10" cy="10" r="9"/><circle class="crd" cx="10" cy="10" r="5"/></svg></span>';
function calItemHtml({ fn, r, val: g, m, out }) {
  const base = calAt(fn, r, g.at), sel = out ? g.out || g.place : g.use === (m ? m.id : 'f');
  let title, detail, act, more = '';
  // (a value nobody has measured: Inactive is its only choice, and why a point there would count)
  if (out) { title = 'Inactive'; detail = g.place ? 'A point here takes the line past full scale' : 'The range reads between its neighbours'; act = g.place ? '' : 'set:cal:outon|' + base; }
  else if (m) { const at = `${base}|${m.id}`, key = 'calm|' + at;
    title = calWhen(m.when);
    detail = `${cal.fixText(fn, r, m.ref)}, ${m.pct} % + ${siText({ v: m.floor, u: siUnit(m.floor, SI_UNITS.V) })}; count ${cal.countText(m.count)}${m.how === 'typed' ? ', typed' : ` ± ${m.sd}`}`;
    act = 'set:cal:usem|' + at;
    const open = ui.set && ui.set.menu === key;
    more = `<button class="b cmore${open ? ' act' : ''}" data-act="set:menu:${key}" data-anchor="${key}" aria-label="More">`
      + '<i></i><i></i><i></i></button>'; }
  else { title = 'Factory'; detail = `cali_${g.key}.cal; count ${cal.countText(g.fac.count)}`; act = 'set:cal:usem|' + base + '|f'; }
  if (app.calOne) {
    const cols = out ? `<span class="cl wide3">${detail}</span>`
      : m ? `<span class="cl">${cal.fixText(fn, r, m.ref)}</span><span class="cl">${m.pct} % + ${siText({ v: m.floor, u: siUnit(m.floor, SI_UNITS.V) })}</span>`
        + `<span class="cl">${cal.countText(m.count)}${m.how === 'typed' ? ' <span class="dim">typed</span>' : ` ± ${m.sd}`}</span>`
      : `<span class="cl wide2">cali_${g.key}.cal</span><span class="cl">${cal.countText(g.fac.count)}</span>`;
    return `<div class="citem line${sel ? ' sel' : ''}" data-act="${act}">${CAL_RADIO}<span class="clw">${title}</span>${cols}<span class="cmslot">${more}</span></div>`;
  }
  // (inactive: one line, its reason beside it)
  if (out) return `<div class="citem one${sel ? ' sel' : ''}" data-act="${act}">${CAL_RADIO}<span class="cib">`
    + `<span class="ci1"><span class="cit">${title}<span class="ci2 inl">${detail}</span></span></span></span><span class="cmslot"></span></div>`;
  return `<div class="citem${sel ? ' sel' : ''}" data-act="${act}">${CAL_RADIO}<span class="cib">`
    + `<span class="ci1"><span class="cit">${title}</span></span><span class="ci2">${detail}</span></span>`
    + `<span class="cmslot">${more}</span></div>`;
}
const calMeasHtml = calItemHtml;

// a measurement's menu: its true value or its count typed over (from a certificate), or deleted - two taps
function calItemMenu(menu) {
  const at = menu.slice('calm|'.length), armed = ui.confirm === 'caldel|' + at;
  return [{ name: 'Edit', note: 'Its exact value, uncertainty or count', act: 'set:cal:pedit|' + at },
    { name: armed ? 'Tap again to delete it' : 'Delete it', note: 'This measurement only', act: 'set:arm:caldel|' + at }];
}

// ---------------------------------------------------------------- the measurement popup
// One dialog takes a measurement and edits one. Two tabs. Measurement: the value (a new value's only), how it is made
// (Measured: the meter reads the reference on the input; Typed: its count, from a record), the reference's exact value
// (the value until changed), its uncertainty (% and a floor, the range's by default), then the reading now, the
// readings as they come, or the count taken - or the count's box. CANCEL at the foot's left; MEASURE (takes the
// reading, as often as wanted; Measured only) and OK (keeps it) at its right. Help: the wiring, as the meter's
// Connections widget draws it, and what each field means. State: ui.cpop = { mode: 'new' | 'edit', added, fn, r, at,
// id, tab, how, ref, pct, floor, count, sd, phase: 'set' | 'run' | 'done', got, counts, read (the count is a reading's),
// taken (read here) }.
function calPopOpen(fn, r, at, id = null, added = false) {
  // (a new one's uncertainty starts as the newest measurement's on this range - the same reference, most likely - or empty)
  const key = calKey(fn, r), u = cal.hist(key).meas.reduce((a, x) => (!a || x.when > a.when ? x : a), null) || {};
  const base = { fn, r, at, id, added, tab: 'meas', got: 0, counts: [], taken: false };
  if (id == null) ui.cpop = { ...base, mode: 'new', how: 'measured', ref: at, pct: u.pct ?? null, floor: u.floor ?? null, count: null, sd: null, phase: 'set', read: false };
  else { const m = cal.hist(key).meas.find(x => x.id === id); if (!m) return;
    const read = m.how !== 'typed';
    ui.cpop = { ...base, mode: 'edit', how: read ? 'measured' : 'typed', ref: m.ref, pct: m.pct, floor: m.floor, count: m.count, sd: m.sd, phase: read ? 'done' : 'set', read, when: +m.when }; }
}
// the reading of the reference now, as the calibration in use reads it, and its count (the demo: the reference a little
// off the factory's line, some noise)
function calPopLive(p) {
  const { fs } = cal.unit(p.fn, p.r), v = p.ref - 1.2e-4 * p.ref + 5e-7 * fs * gauss();
  return { v, count: lerp(cal.sorted(calKey(p.fn, p.r)), v, 1, 0) };
}
function calPopTick() {
  const p = ui.cpop; if (!p || p.phase !== 'run') return;
  p.counts.push(calPopLive(p).count); p.got = p.counts.length;
  if (p.got >= CAL_N) { const n = p.got, mean = p.counts.reduce((a, b) => a + b, 0) / n;
    Object.assign(p, { count: Math.round(mean), sd: Math.max(1, Math.round(Math.sqrt(p.counts.reduce((a, b) => a + (b - mean) ** 2, 0) / (n - 1)))), phase: 'done', read: true, taken: true }); }
}
const calPopReady = p => p.ref != null && p.pct != null && p.floor != null;
const calPopCanOk = p => calPopReady(p) && (p.how === 'typed' ? p.count != null : p.phase === 'done');
// OK: a new measurement goes in its value's list, in use; an edited one keeps its date unless it was read again here
function calPopOk() {
  const p = ui.cpop, key = calKey(p.fn, p.r), h = cal.hist(key), sd = p.how === 'typed' ? 0 : p.sd, at = cal.refText(p.fn, p.r, p.at);
  if (p.mode === 'new') { const x = { id: calNextId++, at: p.at, when: nowD(), ref: p.ref, count: p.count, sd, pct: p.pct, floor: p.floor, how: p.how };
    h.meas.push(x); h.use[String(p.at)] = x.id; delete h.out[String(p.at)]; toast(`${at}: your new measurement is in use`); }
  else { const m = h.meas.find(x => x.id === p.id);
    Object.assign(m, { ref: p.ref, pct: p.pct, floor: p.floor, count: p.count, sd, how: p.how }, p.taken ? { when: nowD() } : {}); toast(`${at}: the measurement is changed`); }
  ui.cpop = null;
}

// ---------------------------------------------------------------- wiring, as the meter's Connections widget draws it
// src/app/meter/src/app/wiring.rs's presets on src/app/meter/src/ui/wiring.rs's grid, in ui/connections.slint's look:
// columns 72 px, rows 70 px; the posts in the panel's places - the sense pair (LO, HI) over the input's A, LO, HI -
// each with its word over it, lit where a lead goes, a dim ring where none does; SENSE beside the sense pair; parts and
// leads in grid units.
const WG = { COL: 72, ROW: 70, TOP: 38, MARGIN: 8, R: 17, CAP_GAP: 12, CAP_W: 44, BELOW: 24 };
const W_A = 0, W_LO = 1, W_HI = 2, W_SENSE = 0, W_INPUT = 1;
const WPOSTS = [{ x: W_LO, y: W_SENSE, word: 'LO' }, { x: W_HI, y: W_SENSE, word: 'HI', red: true },
  { x: W_A, y: W_INPUT, word: 'A', red: true }, { x: W_LO, y: W_INPUT, word: 'LO' }, { x: W_HI, y: W_INPUT, word: 'HI', red: true }];
// an instrument under two posts, a lead up from each of its terminals
function wSource(name, plus, minus, signed) {
  const top = 2.2, l = Math.min(plus, minus) - 0.45, r = Math.max(plus, minus) + 0.45;
  return { parts: [{ kind: 'source', name, at: [l, top, r - l, 0.8], label: 'inside', pins: [[plus, top, 'red', signed ? '+' : ''], [minus, top, 'black', signed ? MINUS : '']] }],
    wires: [{ lead: 'red', path: [[plus, W_INPUT], [plus, top]] }, { lead: 'black', path: [[minus, W_INPUT], [minus, top]] }], dots: [] };
}
// a part with two ends across HI and LO, lying under them between their leads
function wAcross(kind, name) {
  const y = 2.5, [half, h] = kind === 'capacitor' ? [0.07, 0.34] : kind === 'diode' ? [0.22, 0.2] : [0.25, 0.2], l = 1.5 - half, r = 1.5 + half;
  return { parts: [{ kind, name, at: [l, y - h / 2, r - l, h], label: 'below', pins: [] }],
    wires: [{ lead: 'black', path: [[W_LO, W_INPUT], [W_LO, y], [l, y]] }, { lead: 'red', path: [[W_HI, W_INPUT], [W_HI, y], [r, y]] }], dots: [] };
}
// a four-terminal resistor: its current ends on HI and LO, its sense taps on the sense pair
function wFourWire(name) {
  const y = 2.8, l = 1.25, r = 1.75, top = y - 0.1;
  return { parts: [{ kind: 'resistor', name, at: [l, top, r - l, 0.2], label: 'below', pins: [] }],
    wires: [{ lead: 'black', path: [[W_LO, W_INPUT], [W_LO, y], [l, y]] }, { lead: 'red', path: [[W_HI, W_INPUT], [W_HI, y], [r, y]] },
      { lead: 'sblack', path: [[W_LO, W_SENSE], [1.36, W_SENSE], [1.36, top]] }, { lead: 'sred', path: [[W_HI, W_SENSE], [1.64, W_SENSE], [1.64, top]] }], dots: [] };
}
// a range's zero: the input shorted where the zero is no volts or no ohms (a 4-wire range's four posts at one point),
// nothing on the posts where it is no current or no capacitance - an open input is no 0 V (its leakage through its
// 10 MOhm makes some tenths of a mV)
function wZero(fn) {
  const y = 2.2, short = sense => ({ parts: [], dots: [[1.5, y, 'red']], wires: [{ lead: 'red', path: [[W_HI, W_INPUT], [W_HI, y], [1.5, y]] }, { lead: 'black', path: [[W_LO, W_INPUT], [W_LO, y], [1.5, y]] },
    ...(sense ? [{ lead: 'sblack', path: [[W_LO, W_SENSE], [1.36, W_SENSE], [1.36, y]] }, { lead: 'sred', path: [[W_HI, W_SENSE], [1.64, W_SENSE], [1.64, y]] }] : [])],
    ...(sense ? { dots: [[1.36, y, 'black'], [1.64, y, 'red']] } : {}) });
  const none = steps => ({ parts: [], wires: [], dots: [], steps });
  if (fn === 'dci' || fn === 'aci') return none(['Take every lead out of A and LO', 'No current flows: that is the zero']);
  if (fn === 'cap') return none(['Take the leads out of HI and LO', 'Nothing on them: that is the zero']);
  if (fn === '4w') return { ...short(true), steps: ['Short HI, LO, SENSE HI and SENSE LO together at one point', 'Not open: an open input is no zero'] };
  if (fn === '2w' || fn === 'cont') return { ...short(false), steps: ['Short HI to LO: a short wire, or the two leads clipped together', 'Not open: an open input is no zero'] };
  return { ...short(false), steps: ['Short HI to LO: a short wire, or the two leads clipped together', 'Or the calibrator at 0 V, its leads on HI and LO', 'Not open: an open input reads its own leakage, some tenths of a mV, not 0 V'] };
}
const calZeroHint = fn => fn === 'dci' || fn === 'aci' ? 'Nothing on A and LO, then MEASURE' : fn === 'cap' ? 'Nothing on HI and LO, then MEASURE'
  : fn === '4w' ? 'All four posts shorted together, then MEASURE' : 'Short HI to LO, then MEASURE: an open input is no 0 V';
// the calibration's: the reference on the posts its function reads through, and the steps; `truth`, its exact value
function calWiring(fn, truth) {
  const ac = fn === 'acv' || fn === 'aci', take = what => `Take a ${what} of ${truth}`;
  const set = `Set the calibrator to ${truth}${ac ? ' AC at 1 kHz' : fn === 'dcv' || fn === 'dci' ? ' DC' : ''} and turn its output on`;
  const ends = 'Red lead from one of its ends to HI, black lead from the other to LO';
  if (fn === 'dci' || fn === 'aci') return { ...wSource('Calibrator', W_A, W_LO, !ac), steps: ['Red lead from the calibrator’s current output to A', 'Black lead from the calibrator’s LO to LO', set] };
  if (fn === '2w' || fn === 'cont') return { ...wAcross('resistor', 'Reference resistor'), steps: [take('reference resistor'), ends, 'Keep the leads short: their resistance adds to it'] };
  if (fn === '4w') return { ...wFourWire('Reference resistor'), steps: [take('four-terminal reference resistor'), 'Its current terminals to HI (red) and LO (black)', 'Its sense terminals to SENSE HI and SENSE LO'] };
  if (fn === 'cap') return { ...wAcross('capacitor', 'Reference capacitor'), steps: [take('reference capacitor'), ends, 'Nothing else on the leads'] };
  return { ...wSource('Calibrator', W_HI, W_LO, !ac), steps: ['Red lead from the calibrator’s HI to HI', 'Black lead from the calibrator’s LO to LO', set] };
}
function wiringSvg(w) {
  // (a part's name measured in its own font, so a drawing's ink starts where its frame says)
  const { COL, ROW, TOP, MARGIN, R, CAP_GAP, CAP_W, BELOW } = WG;
  const tw = t => (wiringSvg.ctx ||= Object.assign(document.createElement('canvas').getContext('2d'), { font: '12px Roboto, sans-serif' })).measureText(t).width;
  const RED = '#c8312b', BLACK = '#121214', RIM = '#6b6b72', SGREY = '#8a8a90';
  // the extent: the posts and SENSE, every part with its name, every lead
  let l = -R / COL, rr = 2 + (R + CAP_GAP + CAP_W) / COL, foot = 1 + R / ROW;
  for (const p of w.parts) { const [x, y, pw, ph] = p.at;
    const nl = p.label === 'left' ? x - (tw(p.name) + 8) / COL : p.label === 'below' ? x + pw / 2 - tw(p.name) / 2 / COL : x;
    l = Math.min(l, x, nl); rr = Math.max(rr, x + pw); foot = Math.max(foot, y + ph + (p.label === 'below' ? BELOW / ROW : 0)); }
  for (const wire of w.wires) for (const [x, y] of wire.path) { l = Math.min(l, x); rr = Math.max(rr, x); foot = Math.max(foot, y); }
  const px = x => (x - l) * COL + MARGIN, py = y => y * ROW + TOP;
  const W = Math.ceil((rr - l) * COL + 2 * MARGIN), H = Math.ceil(foot * ROW + TOP + MARGIN);
  let s = '';
  for (const p of w.parts) { const x = px(p.at[0]), y = py(p.at[1]), pw = p.at[2] * COL, ph = p.at[3] * ROW, upright = ph > pw;
    if (p.kind === 'source') s += `<rect x="${x + 1}" y="${y + 1}" width="${pw - 2}" height="${ph - 2}" rx="5" style="fill:none;stroke:var(--unlit)" stroke-width="2"/>`;
    else if (p.kind === 'resistor') s += `<rect x="${x + 1}" y="${y + 1}" width="${pw - 2}" height="${ph - 2}" style="fill:var(--panel);stroke:var(--label)" stroke-width="2"/>`;
    else if (p.kind === 'capacitor') s += `<rect x="${x}" y="${y}" width="3" height="${ph}" style="fill:var(--label)"/><rect x="${x + pw - 3}" y="${y}" width="3" height="${ph}" style="fill:var(--label)"/>`;
    else s += `<rect x="${x + .5}" y="${y + .5}" width="${pw - 1}" height="${ph - 1}" rx="2.5" fill="${BLACK}" stroke="${RIM}"/><rect x="${x + 5}" y="${y + 1}" width="4" height="${ph - 2}" fill="#c8c8cc"/>`;
    const [lx, ly, al] = p.label === 'inside' ? (upright ? [x + pw / 2, y + ph / 2 - 8, 'middle'] : [x + 10, y + ph - 22, 'start'])
      : p.label === 'below' ? [x + pw / 2, y + ph + 6, 'middle'] : [x - 8, y + ph / 2 - 8, 'end'];
    s += `<text x="${lx}" y="${ly}" text-anchor="${al}" dominant-baseline="text-before-edge" font-size="12" style="fill:var(--dim)">${p.name}</text>`; }
  // the leads, straight runs: a black one's grey rim first, then every lead over the rims
  const run = (a, b, t, c) => { const x0 = Math.min(px(a[0]), px(b[0])), x1 = Math.max(px(a[0]), px(b[0])), y0 = Math.min(py(a[1]), py(b[1])), y1 = Math.max(py(a[1]), py(b[1]));
    return `<rect x="${x0 - t / 2}" y="${y0 - t / 2}" width="${x1 - x0 + t}" height="${y1 - y0 + t}" style="fill:${c}"/>`; };
  const runs = (wire, t, c) => wire.path.slice(1).map((b, i) => run(wire.path[i], b, t, c)).join('');
  for (const wire of w.wires) if (wire.lead === 'black') s += runs(wire, 6, RIM);
  for (const wire of w.wires) s += runs(wire, wire.lead === 'red' || wire.lead === 'black' ? 4 : 2, wire.lead === 'red' || wire.lead === 'sred' ? RED : wire.lead === 'black' ? BLACK : SGREY);
  // the dots where leads meet, a source's terminals with their signs
  const dot = (x, y, size, lead, sign) => { const black = lead === 'black' || lead === 'sblack';
    return `<circle cx="${px(x)}" cy="${py(y)}" r="${black ? size / 2 - 1 : size / 2}" fill="${black ? BLACK : RED}"${black ? ` stroke="${RIM}" stroke-width="2"` : ''}/>`
      + (sign ? `<text x="${px(x) + size / 2 + 4}" y="${py(y) - 9}" dominant-baseline="text-before-edge" font-size="14" font-weight="500" style="fill:var(--text)">${sign}</text>` : ''); };
  for (const [x, y, lead] of w.dots) s += dot(x, y, 10, lead, '');
  for (const p of w.parts) for (const [x, y, lead, sign] of p.pins) s += dot(x, y, 12, lead, sign);
  // the posts over the leads: HI and A red, LO black in a grey rim; their words over them; SENSE beside the sense pair
  const uses = q => w.wires.some(wire => wire.path.some(([x, y]) => x === q.x && y === q.y));
  for (const q of WPOSTS) { const x = px(q.x), y = py(q.y), lit = uses(q);
    const body = !lit ? 'fill:var(--panel);stroke:var(--unlit)' : q.red ? `fill:${RED};stroke:none` : `fill:${BLACK};stroke:${RIM}`;
    s += `<circle cx="${x}" cy="${y}" r="${lit && q.red ? R : R - 1}" style="${body}" stroke-width="2"/>`
      + `<circle cx="${x}" cy="${y}" r="9" style="fill:${!lit ? 'var(--unlit)' : q.red ? '#8c1f1a' : '#2a2a2e'}"/><circle cx="${x}" cy="${y}" r="4" fill="#050506"/>`
      + `<text x="${x}" y="${y - R - 3}" text-anchor="middle" dominant-baseline="text-after-edge" font-size="12" font-weight="500" style="fill:${lit ? 'var(--text)' : 'var(--dim)'}">${q.word}</text>`; }
  s += `<text x="${px(W_HI) + R + CAP_GAP}" y="${py(W_SENSE)}" dominant-baseline="central" font-size="11" letter-spacing="1" style="fill:var(--dim)">SENSE</text>`;
  return `<svg width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" aria-label="Wiring">${s}</svg>`;
}

function calPopHtml() {
  const p = ui.cpop, { u } = cal.unit(p.fn, p.r), at = cal.refText(p.fn, p.r, p.at), name = `${FUNCS[p.fn].long}, ${cal.label(p.fn, p.r)}`;
  const W = GT.KW * 2 + GT.GAP, bs = `flex:none;width:${W}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`;
  const btn = (act, cls, label, off = false) => off ? `<span class="b" style="${bs};color:var(--dim)">${label}</span>` : B(act, cls, bs, label);
  const box = (act, value, hint, w) => `<button class="sinput" data-act="${act}" style="${w == null ? 'flex:1;min-width:0' : `width:${w}px`}">${value || `<span class="dim">${hint}</span>`}</button>`;
  const row = (n, note, ctl) => `<div class="srow"><span class="sn"><span class="sn1">${n}</span>${note ? `<span class="sn2">${note}</span>` : ''}</span>${ctl}</div>`;
  const sub = p.mode === 'edit' ? `Your measurement of ${calWhen(new Date(p.when))}` : `${p.added ? 'A new value' : 'A new measurement'} on ${name}`;
  const tab = (k, w) => `<button class="cptab${p.tab === k ? ' on' : ''}" data-act="set:cal:ptab|${k}">${w}</button>`;
  const corr = () => { const c = cal.corr(calKey(p.fn, p.r), p); return `Correction ${c >= 0 ? '+' : MINUS}${Math.abs(c).toFixed(4)} ${u}`; };
  let body;
  if (p.tab === 'help') {
    const zero = Math.abs(p.at) < 1e-9 * cal.unit(p.fn, p.r).fs, w = zero ? wZero(p.fn) : calWiring(p.fn, cal.fixText(p.fn, p.r, p.ref));
    body = `<div class="cphelp">${wiringSvg(w)}<div class="cphtext">`
      + `<div class="cph">Wiring</div><ol class="cpol">${w.steps.map(t => `<li>${t}</li>`).join('')}</ol><div class="cph">The fields</div>`
      + (p.added ? `<p><b>Value.</b> The point on the range this measurement is for: its card’s title.</p>` : '')
      + `<p><b>How it’s made.</b> Measured: MEASURE has the meter read your reference ${CAL_N} times, the filter and dB off and unsettled readings skipped, and take their mean count; again as often as you like. Typed: you type the count, from a record.</p>`
      + `<p><b>Reference’s exact value.</b> What your reference really gives, from its certificate: a little off the value it is set to. The correction is worked out against it.</p>`
      + `<p><b>Its uncertainty.</b> Your reference’s, % of the value plus a floor. Readings by this measurement carry it. A new measurement starts with the newest one’s on this range.</p>`
      + `<p>OK keeps the measurement; CANCEL leaves everything as it was.</p></div></div>`;
  } else {
    const run = p.phase === 'run', how = `<span class="sseg">${[['measured', 'Measured'], ['typed', 'Typed']].map(([k, w]) => run && p.how !== k
      ? `<span class="b" style="flex:none;min-width:${GT.KW + 20}px;height:40px;padding:0 14px;font-size:14px;color:var(--dim)">${w}</span>`
      : B('set:cal:phow|' + k, (p.how === k ? 'on ' : '') + 'hit44c', `flex:none;min-width:${GT.KW + 20}px;height:40px;padding:0 14px;font-size:14px;position:relative`, w)).join('')}</span>`;
    const unc = `<span style="flex:none;width:${W + 40}px;display:flex;align-items:center;gap:8px">${box('set:kb:calppct', p.pct == null ? '' : `${p.pct} %`, '%')}<span class="dim">+</span>`
      + `${box('set:kb:calpfloor', p.floor == null ? '' : siText({ v: p.floor, u: siUnit(p.floor, SI_UNITS[siBase(u)] || ['V']) }), 'floor')}</span>`;
    const rows = [];
    if (p.added) rows.push(row('Value', 'The point on the range: the card’s title', box('set:kb:calpat', at, '', W + 40)));
    const zero = Math.abs(p.at) < 1e-9 * cal.unit(p.fn, p.r).fs;
    rows.push(row('How it’s made', p.how === 'measured' ? (zero ? calZeroHint(p.fn) : 'The meter reads your reference on the input') : 'You type its count, from a record', how),
      row('Reference’s exact value', 'As its certificate gives it; the value until changed', box('set:kb:calpref', cal.fixText(p.fn, p.r, p.ref), '', W + 40)),
      row('Its uncertainty', p.pct == null || p.floor == null ? 'Your reference’s, from its certificate: needed for OK' : 'Your reference’s: % of the value, plus a floor', unc));
    if (p.how === 'typed') rows.push(row('Count', p.count == null ? 'The converter’s count for it' : corr(), box('set:kb:calpcount', p.count == null ? '' : cal.countText(p.count), 'not set', W + 40)));
    else if (p.phase === 'set') { const l = calPopLive(p); rows.push(row('Reading now', `Count ${cal.countText(l.count)}`, `<span class="sfact cpbig">${cal.fixText(p.fn, p.r, l.v)}</span>`)); }
    else if (run) rows.push(row('Measuring', `${p.got} of ${CAL_N} readings`, `<span class="cpbar"><i style="width:${(100 * p.got / CAL_N).toFixed(1)}%"></i></span>`));
    else rows.push(row('Count', corr(), `<span class="sfact cpbig">${cal.countText(p.count)} ± ${p.sd}</span>`));
    const measure = p.how === 'measured' ? btn('set:cal:prun', '', 'MEASURE', run) : '';
    body = `<div class="cprows">${rows.join('')}</div><div class="cpfoot">${btn('set:cal:pcancel', '', 'CANCEL')}<span style="flex:1"></span>${measure}${btn('set:cal:pok', 'on', 'OK', !calPopCanOk(p))}</div>`;
  }
  // (the page under it dimmed, and deaf: a stray tap must not lose a measurement)
  return `<div class="a cpscrim"></div><div class="a cpop${p.tab === 'help' ? ' help' : ''}"><div class="cptabs">${tab('meas', 'Measurement')}${tab('help', 'Help')}</div>`
    + `<div class="cpanel"><div class="cptitle"><span class="cv">${at}</span><span class="cs">${sub}</span></div>${body}</div></div>`;
}

// what the screen shows of it on the step's page: the reading of the reference
function calValues(vals) {
  const s = cal.step;
  if (s) { const { k } = cal.unit(s.fn, s.r);
    vals.calNow = s.ref ? cal.refText(s.fn, s.r, cal.factoryReads(s.fn, s.r, s.ref.v) * k * (1 + 2e-6 * gauss())) : '\u2014'; }
}
// the state the screen is drawn from, for the loop to redraw on a change
const calKeyNow = () => JSON.stringify([app.calOne, cal.unc, cal.mine, cal.exported, cal.step && [cal.step.phase, cal.step.got.length, cal.step.ref], calHist, calRun && calRun.got]);
