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
// the file a range reads by: the two top current ranges share the top file (the meter's own rule, stock_hw)
const calKey = (fn, r) => { const fid = CAL_FUNCS.find(x => x[0] === fn)[1]; return `${fid}_${fid === 2 || fid === 3 ? Math.min(r, 5) : r}`; };
// the ranges that show to 140 % set by hand: a point at 130 % is offered on them (AC volts on its one side)
const CAL_SLOTS = { '0_0': [1.3, -1.3], '0_1': [1.3, -1.3], '1_0': [1.3], '1_1': [1.3] };
// the readings a point is the mean of
const CAL_N = 32;

const cal = {
  use: true,        // the meter reads by the user's points (off: the factory's alone, to compare)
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
  countText(c) { const n = Math.round(c), t = String(Math.abs(n)).replace(/\B(?=(\d{3})+$)/g, ' '); return (n < 0 ? MINUS : '') + t; },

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
  inUse(fn, r) { return this.use && CAL_FUNCS.some(x => x[0] === fn) && this.ownCount(calKey(fn, r)) > 0; },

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
  if (!m) {
    const n = Object.values(cal.mine).reduce((a, l) => a + l.length, 0), k = cal.ownRanges(), pl = (x, w) => `${x} ${w}${x === 1 ? '' : 's'}`;
    return [{ g: 'Use' },
      sw('Use my calibration', '', { on: cal.use, act: 'set:cal:use',
        note: !cal.use ? 'Off: every range reads by the factory’s points' : n ? `${pl(n, 'point')} of yours, in ${pl(k, 'range')}` : 'No points of yours yet' }),
      typed('Reference uncertainty', 'calunc', unc, { hint: 'not set', note: 'Your reference’s, added to the data sheet’s terms on your points' }),
      ...CAL_FUNCS.flatMap(([fn]) => [{ g: FUNCS[fn].long }, ...FUNCS[fn].ranges.map((q, r) => {
        const own = cal.ownCount(calKey(fn, r));
        return { t: 'val', kind: 'page', name: cal.label(fn, r), value: own ? `${own} of yours` : 'Factory', act: `set:page:cal-${fn}-${r}` };
      })]),
      { g: 'Files' },
      cmd('Export to the USB stick', 'EXPORT', 'set:cal:export', { off: !ui.usb,
        note: !ui.usb ? 'No USB stick' : cal.exported ? `Last: ${cal.exported}` : 'The factory’s files as they are, yours, and every point in a table' })];
  }
  const fn = m[2], r = +m[3], key = calKey(fn, r);
  if (m[1] === 'cal') {
    const own = cal.ownCount(key);
    return [{ t: 'note', sev: 'info', text: `${(CALDATA[key] || []).length} factory points, from cali_${key}.cal. A reading between two points lies on the straight line through them; past the last one, that line goes on.` },
      { g: 'Points' },
      ...cal.points(fn, r).map(p => {
        const at = `${fn}|${r}|${p.i ?? ''}|${p.ref}`, name = cal.refText(fn, r, p.ref);
        if (p.how === 'none') return cmd(name, 'MEASURE', 'set:cal:measure|' + at, { note: 'No calibration: past the last point, its line goes on' });
        return { t: 'val', kind: 'menu', name, key: 'calpt|' + at, value: cal.countText(p.count), act: 'set:menu:calpt|' + at, note: calWhose(fn, r, p) };
      }),
      cmd('Add a point', 'ADD', `set:cal:add|${fn}|${r}`, { note: 'At any reference on this range' }),
      { g: 'This range' },
      cmd('Back to the factory’s', ui.confirm === 'calreset' ? 'CONFIRM' : 'RESET', 'set:arm:calreset',
        { armed: ui.confirm === 'calreset', off: !own, note: own ? `Forgets your ${own === 1 ? 'point' : own + ' points'} here` : 'Every point is the factory’s' })];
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
  const inUnits = (fn, r, cur, name, set) => { const { u, k, fs } = cal.unit(fn, r), units = SI_UNITS[siBase(u)] || [u], two = cal.two(fn), lim = 1.5 * fs / k;
    return { kind: 'si', name, units, min: two ? -lim : 0, max: lim, neg: two, hint: `${siAuto(two ? -lim : 0, units)} to ${siAuto(lim, units)}`, cur, set }; };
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
// what the screen shows of it on the step's page: the reading of the reference
function calValues(vals) {
  const s = cal.step;
  if (s) { const { k } = cal.unit(s.fn, s.r);
    vals.calNow = s.ref ? cal.refText(s.fn, s.r, cal.factoryReads(s.fn, s.r, s.ref.v) * k * (1 + 2e-6 * gauss())) : '\u2014'; }
}
// the state the screen is drawn from, for the loop to redraw on a change
const calKeyNow = () => JSON.stringify([cal.use, cal.unc, cal.mine, cal.exported, cal.step && [cal.step.phase, cal.step.got.length, cal.step.ref]]);
