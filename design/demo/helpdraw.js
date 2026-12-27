// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Help's circuit drawings for current and power: a circuit with the meter in it, drawn from a small kit - the + rail
// and GND symbols, the load, the meter's binding posts in its case, its red and black leads. An SVG's box is its
// ink's, so a drawing's left edge is its caption's. The firmware draws the same (src/app/meter/src/ui/circuit.rs).
'use strict';
const HD = (() => {
  const RED = '#c8312b', BLACK = '#121214', RIM = '#6b6b72';
  const r1 = v => Math.round(v * 10) / 10;
  let ctx;
  const tw = (t, size, weight) => { ctx ||= document.createElement('canvas').getContext('2d'); ctx.font = `${weight} ${size}px Roboto, sans-serif`; return ctx.measureText(t).width; };

  // a run's path with its corners rounded to `rad` (each at most half its shorter side)
  function roundD(pts, rad) {
    let d = `M${r1(pts[0][0])} ${r1(pts[0][1])}`;
    for (let i = 1; i < pts.length - 1; i++) {
      const [px, py] = pts[i - 1], [cx, cy] = pts[i], [nx, ny] = pts[i + 1], l1 = Math.hypot(cx - px, cy - py), l2 = Math.hypot(nx - cx, ny - cy);
      const q = Math.min(rad, l1 / 2, l2 / 2), ax = cx - (cx - px) / l1 * q, ay = cy - (cy - py) / l1 * q, bx = cx + (nx - cx) / l2 * q, by = cy + (ny - cy) / l2 * q;
      d += `L${r1(ax)} ${r1(ay)}Q${r1(cx)} ${r1(cy)} ${r1(bx)} ${r1(by)}`;
    }
    const [lx, ly] = pts[pts.length - 1]; return d + `L${r1(lx)} ${r1(ly)}`;
  }
  // the kit: each piece adds its SVG and its ink's box
  function kit() {
    let s = '', x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    const box = (ax, ay, bx, by) => { x0 = Math.min(x0, ax, bx); y0 = Math.min(y0, ay, by); x1 = Math.max(x1, ax, bx); y1 = Math.max(y1, ay, by); };
    const P = pts => pts.map(([x, y], i) => `${i ? 'L' : 'M'}${r1(x)} ${r1(y)}`).join('');
    const k = {
      // a run of the circuit's own wire: thin, in the labels' grey
      wire(pts) { for (const [x, y] of pts) box(x - 1, y - 1, x + 1, y + 1);
        s += `<path d="${P(pts)}" fill="none" style="stroke:var(--label)" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>`; return k; },
      // a lead of the meter's: red, or black in a grey rim so it shows on a dark card; its corners rounded to `o.round`
      lead(pts, c, o = {}) { const w = o.w ?? 4, d = o.round ? roundD(pts, o.round) : P(pts); for (const [x, y] of pts) box(x - w / 2 - 1, y - w / 2 - 1, x + w / 2 + 1, y + w / 2 + 1);
        if (c === 'black') s += `<path d="${d}" fill="none" style="stroke:${RIM}" stroke-width="${w + 2}" stroke-linejoin="round" stroke-linecap="round"/>`;
        s += `<path d="${d}" fill="none" stroke="${c === 'red' ? RED : BLACK}" stroke-width="${w}" stroke-linejoin="round" stroke-linecap="round"/>`; return k; },
      // words: `base` top, bottom or middle; the dim grey unless `c` says
      text(x, y, t, o = {}) { const size = o.size ?? 12, wt = o.weight ?? 400, w = tw(t, size, wt), a = o.anchor ?? 'start';
        const lx = a === 'middle' ? x - w / 2 : a === 'end' ? x - w : x, top = o.base === 'top' ? y : o.base === 'bottom' ? y - size * 0.9 : y - size * 0.45;
        box(lx, top, lx + w, top + size * 0.9);
        const db = o.base === 'top' ? 'text-before-edge' : o.base === 'bottom' ? 'text-after-edge' : 'central';
        s += `<text x="${r1(x)}" y="${r1(y)}" text-anchor="${a}" dominant-baseline="${db}" font-size="${size}" font-weight="${wt}" style="fill:${o.c ?? 'var(--dim)'}">${t}</text>`; return k; },
      // a binding post as on the panel: red or black where a lead goes in, a dim ring where none does; its word over it
      post(x, y, r, word, st) { box(x - r, y - r, x + r, y + r);
        const body = st === 'red' ? `fill:${RED}` : st === 'black' ? `fill:${BLACK};stroke:${RIM}` : 'fill:var(--panel);stroke:var(--unlit)';
        s += `<circle cx="${r1(x)}" cy="${r1(y)}" r="${st === 'red' ? r : r - 1}" style="${body}" stroke-width="2"/>`
          + `<circle cx="${r1(x)}" cy="${r1(y)}" r="${r1(r * 0.52)}" style="fill:${st === 'red' ? '#8c1f1a' : st === 'black' ? '#2a2a2e' : 'var(--unlit)'}"/>`
          + `<circle cx="${r1(x)}" cy="${r1(y)}" r="${r1(r * 0.22)}" fill="#050506"/>`;
        if (word) k.text(x, y - r - 3, word, { anchor: 'middle', base: 'bottom', size: 12, weight: 500, c: st ? 'var(--text)' : 'var(--dim)' });
        return k; },
      // the + rail: a bar on the wire's end, its volts over it
      rail(x, y, label) { k.wire([[x - 9, y], [x + 9, y]]); return k.text(x, y - 5, label, { anchor: 'middle', base: 'bottom', size: 12, weight: 500, c: 'var(--text)' }); },
      // GND: three bars narrowing under the wire's foot
      gnd(x, y) { return k.wire([[x - 10, y], [x + 10, y]]).wire([[x - 6, y + 5], [x + 6, y + 5]]).wire([[x - 2, y + 10], [x + 2, y + 10]]); },
      // IEC's resistor, upright from (x, y) down `len`
      res(x, y, len) { box(x - 8, y - 1, x + 8, y + len + 1);
        s += `<rect x="${r1(x - 7)}" y="${r1(y)}" width="14" height="${len}" style="fill:var(--panel);stroke:var(--label)" stroke-width="2"/>`; return k; },
      // the current's way along a lead: a small head pointing where it flows
      arrow(x, y, dir) { const q = 5, b = q * 0.8;
        const pts = { right: [[x + q, y], [x - b, y - q], [x - b, y + q]], left: [[x - q, y], [x + b, y - q], [x + b, y + q]] }[dir];
        box(x - q, y - q, x + q, y + q); s += `<path d="M${pts.map(p => p.map(r1).join(' ')).join('L')}Z" style="fill:var(--text)"/>`; return k; },
      // the meter's case round its posts: a tonal fill, as the settings' tiles have
      body(x, y, w, h) { box(x, y, x + w, y + h);
        s += `<rect x="${r1(x)}" y="${r1(y)}" width="${r1(w)}" height="${r1(h)}" rx="8" style="fill:color-mix(in srgb, var(--text) 7%, var(--panel))"/>`; return k; },
      // a junction: a lead joining a wire
      dot(x, y, r, c) { box(x - r, y - r, x + r, y + r); s += `<circle cx="${r1(x)}" cy="${r1(y)}" r="${r}" style="fill:${c}"/>`; return k; },
      ext: () => [x0, y0, x1, y1],
      // the SVG, its box the ink's - over and under, a pair's shared extent when given, so their captions line up
      svg(o = {}) { const p = 1, ya = o.y0 ?? y0, yb = o.y1 ?? y1, w = Math.ceil(x1 - x0 + 2 * p), h = Math.ceil(yb - ya + 2 * p);
        return `<svg width="${w}" height="${h}" viewBox="${r1(x0 - p)} ${r1(ya - p)} ${w} ${h}" aria-label="Wiring">${s}</svg>`; },
    };
    return k;
  }

  // ---- the meter's posts where they are on its panel: the sense pair (LO, HI) over the input's A, LO, HI
  const panelAt = (ax, ay) => ({ A: [ax, ay], LO: [ax + 36, ay], HI: [ax + 72, ay], SLO: [ax + 36, ay - 42], SHI: [ax + 72, ay - 42] });
  // the posts: A red and LO black (the current's two), HI and the sense pair lit where a lead goes in (`lit`)
  function panel(k, P, lit) { const r = 10;
    k.post(...P.A, r, 'A', 'red').post(...P.LO, r, 'LO', 'black');
    k.post(...P.HI, r, 'HI', lit.HI).post(...P.SLO, r, 'LO', lit.SLO).post(...P.SHI, r, 'HI', '');
    k.text(P.SHI[0] + r + 7, P.SHI[1], 'SENSE', { size: 10, weight: 500 }); }

  // ---- the circuit as a column at x = 0: the + rail on top, the load, GND at the foot; the meter's gap under the load
  // (side 'low') or over it ('high'). The gap's upper end gives the current to A, its lower end takes it from LO.
  function column(k, side, o) {
    const LOAD = 40, GAP = 44, S = 30, TOP = 18;
    let y = TOP, g;
    const seg = to => { k.wire([[0, y], [0, to]]); y = to; };
    const load = () => { k.res(0, y, LOAD).text(-14, y + LOAD / 2, o.loadName, { anchor: 'end', size: 12 }); y += LOAD; };
    const gap = () => { g = { t: y, b: y + GAP, m: y + GAP / 2 }; y += GAP; };
    k.rail(0, 0, o.rail).wire([[0, 0], [0, TOP]]);
    if (side === 'low') { load(); seg(y + S); gap(); } else { gap(); seg(y + S); load(); }
    // into GND: the same air as after the load, closer where the meter is over it
    seg(y + (side === 'high' ? 18 : S));
    k.gnd(0, y);
    return g;
  }

  // one figure: the column, the meter's posts in its filled case beside the gap, the red lead an L out of the gap's
  // upper end into A, the black one out of LO, down, along and into the column - a bend at both its ends, as the red
  // turns out of the column; its tail lies over the column's wire toward GND. `o.flow` 'leads': a head on each lead
  // (DC); 'none' (AC). Power, `o.hi`: HI from the + side, out over the case and into HI from its right; `o.sense`:
  // SENSE LO from the load's GND end, straight along into SENSE LO.
  function caseFigure(side, o) {
    const k = kit(), r = 10, g = column(k, side, o), ax = 112, ay = g.m, P = panelAt(ax, ay);
    // the case round the posts and their words, its top over the sense row's words
    const left = ax - r - 12, bottom = ay + r + 6, right = P.SHI[0] + r + 7 + tw('SENSE', 10, 500) + 10;
    const top = P.SLO[1] - r - 16 - 8;
    k.body(left, top, right - left, bottom - top);
    k.lead([[0, g.t], [0, ay], [ax, ay]], 'red', { round: 8 });
    if (o.hi) { const yh = 9, xr = right + 18; k.lead([[0, yh], [xr, yh], [xr, ay], [P.HI[0], ay]], 'red', { round: 8 }).dot(0, yh, 3.5, RED); }
    if (o.sense) { const ys = P.SLO[1]; k.lead([[0, ys], [P.SLO[0], ys]], 'black', { w: 2.5 }).dot(0, ys, 3, 'var(--label)'); }
    k.lead([[P.LO[0], ay], [P.LO[0], g.b], [0, g.b], [0, g.b + 12]], 'black', { round: 8 });
    if (o.flow === 'leads') { const lx = (left - 6) / 2; k.arrow(lx, ay, 'right').arrow(lx, g.b, 'left'); }
    panel(k, P, { HI: o.hi ? 'red' : '', SLO: o.sense ? 'black' : '' });
    return k;
  }

  const pairSvgs = (a, b) => { const A = a.ext(), B = b.ext(), y = { y0: Math.min(A[1], B[1]), y1: Math.max(A[3], B[3]) }; return [a.svg(y), b.svg(y)]; };
  // `topic` dci, aci, dcw, dcws, acw; `o.load` names the load (a sensor's point names its sensor). Current: [under the
  // load, over it]; power: [its one figure].
  function helpFigs(topic, o = {}) {
    const ac = topic === 'aci' || topic === 'acw', base = { rail: ac ? 'V~' : '+V', flow: ac ? 'none' : 'leads', loadName: o.load ?? 'Load' };
    if (topic === 'dci' || topic === 'aci') return pairSvgs(caseFigure('low', base), caseFigure('high', base));
    return [caseFigure('low', { ...base, hi: true, sense: topic === 'dcws' }).svg()];
  }
  return { helpFigs };
})();
