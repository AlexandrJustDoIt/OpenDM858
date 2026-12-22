// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// A simulated DM858 for the demo: functions and ranges, a signal, readings at the rate's pace, autorange, REL,
// statistics since Clear, a history for the trend, and a 2ND measurement.
'use strict';

// [full scale, unit, scale to the unit, 1-year accuracy: % of reading, % of range] - DM858 Series Data Sheet, 23 °C ± 5 °C
const RANGES = {
  volts: [[0.1, 'mV', 1e3, 0.03, 0.004], [1, 'V', 1, 0.03, 0.003], [10, 'V', 1, 0.03, 0.004], [100, 'V', 1, 0.03, 0.003], [1000, 'V', 1, 0.03, 0.003]],
  acvolts: [[0.1, 'mV', 1e3, 0.2, 0.1], [1, 'V', 1, 0.2, 0.1], [10, 'V', 1, 0.2, 0.1], [100, 'V', 1, 0.2, 0.1], [750, 'V', 1, 0.2, 0.1]],
  amps: [[1e-4, 'µA', 1e6, 0.055, 0.005], [1e-3, 'mA', 1e3, 0.055, 0.005], [1e-2, 'mA', 1e3, 0.095, 0.020], [0.1, 'mA', 1e3, 0.070, 0.008], [1, 'A', 1, 0.170, 0.020], [10, 'A', 1, 0.250, 0.010]],
  acamps: [[1e-4, 'µA', 1e6, 0.5, 0.1], [1e-3, 'mA', 1e3, 0.5, 0.1], [1e-2, 'mA', 1e3, 0.5, 0.1], [0.1, 'mA', 1e3, 0.3, 0.1], [1, 'A', 1, 0.5, 0.2], [10, 'A', 1, 0.5, 0.15]],
  ohms: [[100, 'Ω', 1, 0.05, 0.02], [1e3, 'kΩ', 1e-3, 0.05, 0.02], [1e4, 'kΩ', 1e-3, 0.05, 0.02], [1e5, 'kΩ', 1e-3, 0.1, 0.05], [1e6, 'MΩ', 1e-6, 1.0, 0.05], [1e7, 'MΩ', 1e-6, 1.5, 0.05], [5e7, 'MΩ', 1e-6, 3.0, 0.05]],
  farads: [[1e-9, 'nF', 1e9, 5, 1.5], [1e-8, 'nF', 1e9, 5, 1.5], [1e-7, 'nF', 1e9, 1, 0.5], [1e-6, 'µF', 1e6, 1, 0.5], [1e-5, 'µF', 1e6, 1, 0.5], [1e-4, 'µF', 1e6, 1, 0.5], [1e-3, 'mF', 1e3, 2, 0.5], [1e-2, 'mF', 1e3, 2, 0.5]],
  // power: a range is the amps' (its name on the rail), as the firmware's seven current ranges; the reading is watts -
  // the amps' full scale times the 40 V the volts' path takes; no data sheet line.
  // [watts' full scale, unit, scale, -, -, the amps' range, the amps' full scale]
  watts: [[0.004, 'mW', 1e3, null, null, '100 µA', 1e-4], [0.04, 'mW', 1e3, null, null, '1 mA', 1e-3], [0.4, 'mW', 1e3, null, null, '10 mA', 1e-2],
    [4, 'W', 1, null, null, '100 mA', 0.1], [40, 'W', 1, null, null, '1 A', 1], [120, 'W', 1, null, null, '3 A', 3], [400, 'W', 1, null, null, '10 A', 10]],
};
// the unit and scale amps of a full scale are written in: µA under a milliamp, mA under an amp
const ampsOf = fs => fs < 1e-3 ? [1e6, 'µA'] : fs < 1 ? [1e3, 'mA'] : [1, 'A'];
// how far past its full scale an amps range reads: 20 %, none on the 3 A and 10 A ranges
const ampsOver = fs => fs >= 3 ? 1.0 : 1.2;
// the load the power functions measure: its supply's volts, the current a pattern moves, the power factor of an AC
// load; leadR, the current lead's and the meter's fuse and wiring - with the range's shunt (SHUNT_R) the drop from the
// load's minus to COM, which the volts at the jacks include
const LOAD = { dcV: 5.02, dcA: 0.0846, acV: 12.0, acA: 0.045, pf: 0.87, sourceR: 0.4, leadR: 0.07 };
// each amps range's shunt: the 330 Ohm, the three 10 Ohm in parallel, R21 (9 mOhm) from 1 A up
const SHUNT_R = [330, 330, 3.33, 3.33, 0.009, 0.009, 0.009];
// the volts' path's limit in power (AD3 at gain 1)
const POWER_VOLTS = 40;
const FUNCS = {
  dcv: { short: 'DCV', long: 'DC volts', typ: 0.070, ranges: RANGES.volts, open: 'zero' },
  acv: { short: 'ACV', long: 'AC volts', typ: 230.4, ranges: RANGES.acvolts, open: 'zero' },
  dci: { short: 'DCI', long: 'DC current', typ: 0.01234, ranges: RANGES.amps, open: 'zero' },
  aci: { short: 'ACI', long: 'AC current', typ: 0.452, ranges: RANGES.acamps, open: 'zero' },
  '2w': { short: '2WR', long: 'Resistance 2-wire', typ: 4702, ranges: RANGES.ohms, open: 'ol' },
  '4w': { short: '4WR', long: 'Resistance 4-wire', typ: 100.12, ranges: RANGES.ohms.slice(0, 5), open: 'ol' },
  cap: { short: 'CAP', long: 'Capacitance', typ: 100.3e-9, ranges: RANGES.farads, open: 'ol' },
  cont: { short: 'CONT', long: 'Continuity', typ: 0.42, ranges: [[1000, 'Ω', 1, 0.3, 0.15]], open: 'ol' },
  diode: { short: 'DIODE', long: 'Diode', typ: 0.6123, ranges: [[2, 'V', 1, 0.05, 0.15]], open: 'ol' },
  per: { short: 'PERIOD', long: 'Period', typ: 1.0003e-3, ranges: [[0.001, 'ms', 1e3, 0.01, 0.003]], open: 'ol' },
  hz: { short: 'FREQ', long: 'Frequency', typ: 999.7, ranges: [[1000, 'Hz', 1, 0.01, 0.003]], open: 'ol' },
  temp: { short: 'SENSOR', long: 'Temperature', typ: 23.52, ranges: [[100, '°C', 1, null, null]], open: 'hold' },
  dcw: { short: 'DCW', long: 'DC power', typ: LOAD.dcV * LOAD.dcA, ranges: RANGES.watts, open: 'zero', power: 'dc' },
  acw: { short: 'ACW', long: 'AC power', typ: LOAD.acV * LOAD.acA * LOAD.pf, ranges: RANGES.watts, open: 'zero', power: 'ac' },
};
// the temperature's units: the sensor reads in °C and the screen shows the unit the settings choose - [scale, offset,
// full scale]; a value is converted, a difference (a deviation, a span) only scaled
const TUNITS = { '°C': [1, 0, 100], '°F': [1.8, 32, 212], 'K': [1, 273.15, 373.15] };
const tempIn = (c, u) => c * TUNITS[u][0] + TUNITS[u][1];
const RATES = [{ key: 'slow', label: 'Slow', per: 5, extra: 1 }, { key: 'medium', label: 'Medium', per: 20, extra: 0 }, { key: 'fast', label: 'Fast', per: 50, extra: 0 }];
const SCENARIOS = { sine: 'Sine', probe: 'Probing', steady: 'Steady', drift: 'Drift', ripple: 'Ripple', overload: 'Overload', flicker: 'Flicker at 8 Hz' };

function gauss() { let u = 0, v = 0; while (u === 0) u = Math.random(); while (v === 0) v = Math.random(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(2 * Math.PI * v); }
function fmtNum(x) { return Number.isInteger(x) ? String(x) : String(+x.toPrecision(4)); }

const HN = 40000;
const sim = {
  fn: 'dcv', rangeIdx: 0, auto: true, rate: 1, run: 'run', rel: false, relOffset: 0, tunit: '°C',
  scenario: 'sine', pin: null, sense: false, senseOpen: false, usIn: NaN, usPast: 0, t0: performance.now() / 1000, now: 0, nextAt: 0,
  last: null, lastAt: 0, shown: null, shownAt: 0, digitsHz: 4,
  hist: { t: new Float64Array(HN), v: new Float64Array(HN), head: 0, len: 0 },
  hist2: { t: new Float64Array(HN), v: new Float64Array(HN), head: 0, len: 0 },
  stats: null, view: { window: 60, live: true, end: 0 }, changed: 1,

  f() { return FUNCS[this.fn]; },
  r() { return this.f().ranges[this.rangeIdx]; },
  clock() { return performance.now() / 1000 - this.t0; },
  touch() { this.changed++; },

  push(h, t, v) { h.t[h.head] = t; h.v[h.head] = v; h.head = (h.head + 1) % HN; h.len = Math.min(h.len + 1, HN); },
  // mt, m2t, ct: the readings' mean time, its second moment and the time-value co-moment, for the drift (a least-squares
  // slope); tmin, tmax: when the min and the max came, since Clear; parts: what the limit test judged, and the lowest
  // and highest of them (live.js counts a part when a verdict has held for the steady time)
  clearStats() { this.stats = { n: 0, mean: 0, m2: 0, min: Infinity, max: -Infinity, tmin: 0, tmax: 0, since: this.now, ol: 0, low: 0, high: 0, mt: 0, m2t: 0, ct: 0,
    parts: { pass: 0, low: 0, high: 0, min: Infinity, max: -Infinity } }; this.touch(); },
  // the limits: absolute values (40 mV to 80 mV on DC volts), so they stay put when autorange changes the scale
  limits() { const t = this.f().limTyp ?? this.f().typ, nice = x => +x.toPrecision(2), u = x => this.fn === 'temp' ? nice(tempIn(x, this.tunit)) : nice(x); return { lo: u(t * 0.5715), hi: u(t * 1.143) }; },

  signal(t) {
    const typ = this.f().typ;
    switch (this.scenario) {
      case 'steady': return typ;
      case 'pin': return Array.isArray(this.pin) ? this.pin[Math.floor(t * 3) % this.pin.length] : this.pin;   // stress tests: a fixed value, or values in turn
      case 'sine': return typ * (0.857 + 0.6 * Math.sin(2 * Math.PI * t / 20));   // 60 mV ± 42 mV on DC volts, 20 s a cycle: in and out of the 40-80 mV window
      case 'drift': return typ * (1 + 0.004 * Math.sin(t / 9) + 0.0025 * Math.sin(t / 2.3));
      case 'ripple': return typ * (1 + 0.12 * Math.sin(2 * Math.PI * 0.5 * t));
      // a load that switches 8 times a second: power cannot follow it (the converters' window hides it), the rest reads it as noise
      case 'flicker': return typ * (1 + 0.35 * Math.sign(Math.sin(2 * Math.PI * 8 * t)));
      case 'overload': { const c = ((t % 16) + 16) % 16; return c < 8 ? typ * (1 + c * c * 3) : typ * 400; }
      default: {   // probing: two points, a spike, a point a decade higher (autorange), leads off
        const c = ((t % 16) + 16) % 16, multi = this.f().ranges.length > 1;
        if (c < 4) return typ * 0.714;
        if (c < 4.35) return typ * (1.43 - (c - 4) / 0.35 * 0.43);
        if (c < 9) return typ;
        if (c < 10.5) return multi ? typ * 2.2 : typ;
        if (c < 13) return typ;
        if (c < 14.6) return null;
        return typ;
      }
    }
  },

  // one conversion of a power function: the load's current from the signal's pattern, its supply's volts dropping a little
  // with it; autorange on the amps, every range; OL past the range's amps or the path's 40 V; the parts kept. The volts
  // at the jacks include the drop from the load's minus to COM; DC power with SENSE reads them at the load, through
  // Sense LO - OL with Sense LO open
  convertPower(t) {
    // (a load flickering at 8 Hz: the converters' means hide it - they read its mean, steady)
    const f = this.f(), ac = f.power === 'ac', pattern = this.scenario === 'flicker' ? 1 : (this.signal(t) ?? 0) / f.typ;
    let a = (ac ? LOAD.acA : LOAD.dcA) * pattern;
    const load = (ac ? LOAD.acV : LOAD.dcV) - LOAD.sourceR * a;
    let r = f.ranges[this.rangeIdx];
    a += gauss() * 1.6e-4 * r[6];
    if (this.auto) {
      const top = f.ranges.length - 1, x = Math.abs(a), lower = this.rangeIdx > 0 ? f.ranges[this.rangeIdx - 1][6] : 0;
      if (x > 1.15 * r[6] || (lower && x < 0.9 * lower)) {
        let k = f.ranges.findIndex(rr => x <= 1.1 * rr[6]);
        k = k < 0 ? top : Math.min(k, top);
        if (k !== this.rangeIdx) { this.rangeIdx = k; r = f.ranges[k]; this.touch(); }
      }
    }
    const atLoad = this.sense && !ac;
    const v = (atLoad ? load : load + (SHUNT_R[this.rangeIdx] + LOAD.leadR) * a) + gauss() * 2e-4;
    const pf = ac ? LOAD.pf + 0.004 * Math.sin(t / 3) : 1;
    // what spoils a reading, first the converters' limits: the amps past the range's, Sense LO open while SENSE reads
    // the volts there, the volts past the path's 40 V; then a load the rebuild cannot follow
    const over = Math.abs(a) > ampsOver(r[6]) * r[6] ? 'amps' : atLoad && this.senseOpen ? 'sense'
      : Math.abs(v) > POWER_VOLTS ? 'volts' : null;
    this.parts = { v, a, pf, s: Math.abs(v * a), over, unsteady: !over && this.scenario === 'flicker' };
    if (over || this.parts.unsteady) return NaN;
    return v * a * pf;
  },

  // one conversion: the signal, noise, autorange, OL; returns the value in base units or NaN for OL
  convert(t) {
    const f = this.f();
    if (f.power) return this.convertPower(t);
    // a user's sensor: its function's reading, then its curve (usens.js)
    if (this.fn === 'usr') return usConvert(this, t);
    let x = this.signal(t);
    if (x === null) {
      if (f.open === 'ol') return NaN;
      if (f.open === 'zero') x = 0;
      else x = f.typ;
    }
    if (this.fn === 'temp') x = tempIn(x, this.tunit);
    let r = f.ranges[this.rangeIdx];
    const noise = (this.fn === 'acv' || this.fn === 'aci' ? 4e-4 : 1.6e-4) * r[0];
    x += gauss() * noise;
    if (this.auto && f.ranges.length > 1) {
      const a = Math.abs(x);
      const lower = this.rangeIdx > 0 ? f.ranges[this.rangeIdx - 1][0] : 0;
      if (a > 1.15 * r[0] || (lower && a < 0.9 * lower)) {
        let k = f.ranges.findIndex(rr => a <= 1.1 * rr[0]);
        if (k < 0) k = f.ranges.length - 1;
        if (k !== this.rangeIdx) { this.rangeIdx = k; r = f.ranges[k]; this.touch(); }
      }
    }
    if (Math.abs(x) > 1.2 * r[0]) return NaN;
    return x;
  },

  tick() {
    this.now = this.clock();
    if (this.nextAt === 0) this.nextAt = this.now;
    const per = RATES[this.rate].per;
    let n = 0;
    while (this.nextAt <= this.now && n < 200) {
      const t = this.nextAt;
      this.nextAt += 1 / per;
      n++;
      if (this.run === 'hold') continue;
      let x = this.convert(t);
      // energy: the power and the current summed over the time a power function measures - DC's with their signs
      // (a battery's charge in and out), AC's current its RMS; a reading without a number adds its time to what was
      // not measured, which the Energy view shows: its sums cover the time measured, no more
      if (this.f().power && this.parts) {
        const e = this.energy, dt = 1 / per;
        if (isNaN(x)) e.gap += dt;
        else { e.wh += x * dt / 3600; e.ah += (this.f().power === 'ac' ? Math.abs(this.parts.a) : this.parts.a) * dt / 3600; e.secs += dt; }
      }
      if (this.rel && !isNaN(x)) x -= this.relOffset;
      this.last = x; this.lastAt = t;
      this.push(this.hist, t, x);
      const s = this.stats;
      const lim = this.limits();
      if (isNaN(x) || x > lim.hi) s.high++; else if (x < lim.lo) s.low++;
      if (isNaN(x)) s.ol++;
      else {
        s.n++; const d = x - s.mean; s.mean += d / s.n; s.m2 += d * (x - s.mean);
        const tt = t - s.since, dt = tt - s.mt; s.mt += dt / s.n; s.ct += dt * (x - s.mean); s.m2t += dt * (tt - s.mt);
        if (x < s.min) { s.min = x; s.tmin = t - s.since; }
        if (x > s.max) { s.max = x; s.tmax = t - s.since; }
      }
      // 2ND: AC volts riding on the same steps
      const y = this.signal(t);
      this.push(this.hist2, t, (y === null ? 0.004 : 2.533 * y / this.f().typ) + gauss() * 0.0008);
      if (this.run === 'single') { this.run = 'hold'; this.touch(); }
    }
    if (this.nextAt < this.now - 1) this.nextAt = this.now;
    if (this.last !== null && (this.shown === null || this.now - this.shownAt >= 1 / this.digitsHz)) { this.shown = this.last; this.shownAt = this.now; this.shownSeq = (this.shownSeq || 0) + 1; }
    if (this.view.live) this.view.end = this.now;
  },

  // ---- actions (from buttons, keys and gestures)
  setFn(k) {
    if (!FUNCS[k] || k === this.fn) return;
    this.fn = k; this.rangeIdx = 0; this.auto = this.f().ranges.length > 1; this.rel = false; this.relOffset = 0;
    this.hist.len = 0; this.hist.head = 0; this.last = null; this.shown = null; this.parts = null;
    this.clearStats(); this.resetEnergy(); this.touch();
  },
  // the energy since its own reset (a power function's Energy view): watt-hours, amp-hours, the seconds measured
  resetEnergy() { this.energy = { wh: 0, ah: 0, secs: 0, gap: 0, since: Date.now() }; this.touch(); },
  setRange(k) { if (k === 'auto') { this.auto = true; } else { this.auto = false; this.rangeIdx = k; } this.touch(); },
  toggleRun() { this.run = this.run === 'run' ? 'hold' : 'run'; this.touch(); },
  single() { this.run = 'single'; this.touch(); },
  toggleRel() {
    if (this.rel) { this.rel = false; this.relOffset = 0; }
    else if (this.last !== null && !isNaN(this.last)) { this.rel = true; this.relOffset = this.last; }
    this.clearStats(); this.touch();
  },
  // the unit of the temperature: what the trend holds is converted with it, the statistics start again
  setTempUnit(u) {
    if (!TUNITS[u] || u === this.tunit) return;
    const [a0, b0] = TUNITS[this.tunit], conv = v => tempIn((v - b0) / a0, u);
    FUNCS.temp.ranges = [[TUNITS[u][2], u, 1, null, null]];
    if (this.fn === 'temp') {
      for (let i = 0; i < HN; i++) this.hist.v[i] = conv(this.hist.v[i]);
      if (this.last !== null) this.last = conv(this.last);
      if (this.shown !== null) this.shown = conv(this.shown);
      this.relOffset *= TUNITS[u][0] / a0;
      this.clearStats();
    }
    this.tunit = u; this.touch();
  },
  goLive() { this.view.live = true; this.view.end = this.now; this.touch(); },

  // ---- what the screen shows
  rangeLabel() { const r = this.r(); return r[5] || fmtNum(r[0] * r[2]) + ' ' + r[1]; },
  decimals() { const ip = String(Math.floor(this.r()[0] * this.r()[2] + 1e-9)).length; return Math.max(0, 5 - ip + RATES[this.rate].extra); },
  fmt(x) {
    if (x === null || x === undefined) return '';
    if (isNaN(x)) return 'OL';
    return (x * this.r()[2]).toFixed(this.decimals());
  },
  // the slow state: what changes only with a key (the screen is rendered again when it does)
  slow() {
    const f = this.f(), r = this.r();
    return {
      fn: this.fn, unit: r[1], range: this.rangeLabel(), auto: this.auto, fixedRange: f.ranges.length < 2, rate: RATES[this.rate].label,
      run: this.run, runLabel: this.run === 'run' ? 'RUN' : 'HOLD', rel: this.rel,
      // the bar graph's scale: both full scales and their half
      lo: '-' + fmtNum(r[0] * r[2]), hi: fmtNum(r[0] * r[2]), half: fmtNum(r[0] * r[2] / 2),
    };
  },
  // the reading's uncertainty from the data sheet: ±(% of reading + % of range), plus 0.2 Ω on 2-wire without REL
  spec() {
    const r = this.r(), pr = r[3], pg = r[4];
    if (pr === null || pr === undefined) return null;
    const notes = [];
    if (this.fn === 'acv' || this.fn === 'aci') notes.push('45 Hz – 1 kHz sine');
    if (this.fn === '2w' && !this.rel) notes.push('+0.2 Ω without REL');
    if (this.fn === 'cap' && !this.rel) notes.push('the spec needs REL');
    return { pr, pg, add: this.fn === '2w' && !this.rel ? 0.2 : 0, notes };
  },
  uncertainty(x) { const sp = this.spec(); if (!sp || x === null || isNaN(x)) return NaN; return sp.pr / 100 * Math.abs(x) + sp.pg / 100 * this.r()[0] + sp.add; },
  slowKey() { const s = this.slow(); return [s.fn, s.unit, s.range, s.auto, s.rate, s.run, s.rel, this.changed].join('|'); },
};
sim.clearStats();
sim.resetEnergy();
// start with a minute and a half of history, so the charts are full from the first frame
sim.backfill = function (sec) {
  const now = this.clock(), save = this.clock;
  let fake = now - sec;
  this.clock = () => fake;
  this.stats.since = fake; this.nextAt = fake;
  for (; fake < now; fake += 0.25) this.tick();
  this.clock = save;
};
