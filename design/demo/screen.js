// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// The meter's screen: its markup from the meter's slow state `s` (sim.slow()). What changes every frame is a hook the
// live loop fills: data-v (text), data-bar (the bar graph), data-chart (canvases).
'use strict';

// the palettes' colours as CSS variables on the screen; FAIL's text black or white, whichever stands out more on FAIL
const PAL = window.OD.palettes, KEYS = [...Object.keys(Object.values(PAL)[0]).filter(k => !['name', 'ui', 'num'].includes(k)), 'failfg'];
function hexRGB(h) { return [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16) / 255); }
function lin(c) { return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; }
function mixHex(a, b, t) {   // t of b into a
  const g = c => Math.round(255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055));
  const A = hexRGB(a).map(lin), Bc = hexRGB(b).map(lin);
  return '#' + A.map((v, i) => g(v * (1 - t) + Bc[i] * t).toString(16).padStart(2, '0')).join('');
}
function contrast(a, b) { const L = h => { const [r, g, b2] = hexRGB(h).map(lin); return 0.2126 * r + 0.7152 * g + 0.0722 * b2; }; const [x, y] = [L(a), L(b)].sort((p, q) => p - q); return (y + 0.05) / (x + 0.05); }
for (const p of Object.values(PAL)) p.failfg = contrast('#000000', p.fail) >= contrast('#ffffff', p.fail) ? '#000000' : '#ffffff';
function styleVars(p) { return KEYS.map(k => `--${k}:${p[k]}`).join(';'); }

// ---------------------------------------------------------------- pieces
const v = (name, style = '', cls = '') => `<span data-v="${name}"${cls ? ` class="${cls}"` : ''}${style ? ` style="${style}"` : ''}></span>`;
const B = (act, cls, style, inner, aria = '') => `<button class="b${cls ? ' ' + cls : ''}" data-act="${act}" style="${style}"${aria ? ` aria-label="${aria}"` : ''}>${inner}</button>`;
const burger = (color = 'var(--text)') => [0, 1, 2].map(() => `<i style="display:block;width:20px;height:2px;background:${color}"></i>`).join('');
// a number centred on its mark: only the digits count. A minus sign hangs before them (hs), a unit after them (hu); the
// element that holds it must be positioned, and centred with translateX(-50%)
function hangNum(text) {
  const m = String(text).match(/^([-\u2212]?)(\d[\d.,]*)(?: (.+))?$/);
  if (!m) return String(text);
  return (m[1] ? `<span class="hs">${m[1]}</span>` : '') + m[2] + (m[3] ? `<span class="hu">${m[3]}</span>` : '');
}
const canvas = (kind, x, y, w, h, o = {}) => `<canvas data-chart="${kind}" data-o='${JSON.stringify(o)}' style="position:absolute;left:${x}px;top:${y}px;width:${w}px;height:${h}px"></canvas>`;
// the functions: their keys and the names on them
const FNS = [['dcv', 'DCV'], ['acv', 'ACV'], ['dci', 'DCI'], ['aci', 'ACI'], ['2w', '2WR'], ['4w', '4WR'], ['cap', 'CAP'], ['cont', 'CONT'], ['diode', 'DIODE'], ['per', 'PERIOD'], ['hz', 'FREQ'], ['temp', 'SENSOR']];
// the keys' symbols, one system: every symbol's ink is IH px tall, strokes 2.8 px; unit letters set so their capitals are IH tall
const IH = 18, IS = 2.8;   // the stroke matches the capitals' stems at this size
function keyIcon(k) {
  const svg = (w, body) => `<svg width="${w}" height="${IH}" viewBox="0 0 ${w} ${IH}" aria-hidden="true" style="display:block;overflow:visible">${body}</svg>`;
  const st = (d, sw = IS) => `<path d="${d}" stroke="currentColor" stroke-width="${sw}" fill="none"/>`;
  // Roboto Medium's capitals are 0.71875 of the size (measured at 1000 px); with line-height 1 their middle sits 0.018 of the
  // size above the box's middle, so the letters move down by that much to share the symbols' middle line
  const letters = t => `<span style="font-size:${(IH / 0.71875).toFixed(2)}px;line-height:1;font-weight:500;display:block;position:relative;top:${(0.018 * IH / 0.71875).toFixed(2)}px">${t}</span>`;
  // the DC and AC marks beside V and A: 10 px tall, on the letters' middle
  const dc = `<svg width="16" height="10" viewBox="0 0 16 10" aria-hidden="true" style="display:block">${st('M0 1.2 H16')}${st('M0 8.8 H4 M6 8.8 H10 M12 8.8 H16')}</svg>`;
  const ac = `<svg width="18" height="10" viewBox="0 0 18 10" aria-hidden="true" style="display:block;overflow:visible">${st('M0 5 C1.5 1.2 3 1.2 4.5 1.2 C6 1.2 7.5 5 9 5 C10.5 5 12 8.8 13.5 8.8 C15 8.8 16.5 5 18 5'.replace(/C1\.5 1\.2 3 1\.2 4\.5 1\.2 C6 1\.2 7\.5 5 9 5 C10\.5 5 12 8\.8 13\.5 8\.8 C15 8\.8 16\.5 5 18 5/, 'C1.6 2.1 2.9 1.2 4.5 1.2 C6.1 1.2 7.4 2.1 9 5 C10.6 7.9 11.9 8.8 13.5 8.8 C15.1 8.8 16.4 7.9 18 5'))}</svg>`;
  const pair = (a, b) => `<span style="display:flex;align-items:center;gap:4px">${letters(a)}${b}</span>`;
  switch (k) {
    case 'dcv': return pair('V', dc); case 'acv': return pair('V', ac); case 'dci': return pair('A', dc); case 'aci': return pair('A', ac);
    case '2w': return letters('2&#937;'); case '4w': return letters('4&#937;'); case 'hz': return letters('Hz');
    // the C centred on its own, the degree sign hung to its left: centring "°C" as a block pushes the C off the middle
    case 'temp': return letters('<span style="position:relative;display:inline-block">C<span style="position:absolute;right:100%;margin-right:-2px">&#176;</span></span>');
    case 'cap': return svg(28, st('M0 9 H10.6 M17.4 9 H28') + `<rect x="10.6" y="0" width="${IS}" height="${IH}" fill="currentColor"/><rect x="${17.4 - IS}" y="0" width="${IS}" height="${IH}" fill="currentColor"/>`);
    case 'diode': return svg(32, st('M0 9 H8 M22 9 H32') + `<path d="M8 0 L8 18 L21 9 Z" fill="currentColor"/><rect x="20.4" y="0" width="${IS}" height="${IH}" fill="currentColor"/>`);
    case 'cont': {   // a source and three waves, the outer one just touching the top and bottom
      const a = 35 * Math.PI / 180, rmax = (9 - IS / 2) / Math.sin(a), arc = r => { const x = 2.8 + r * Math.cos(a), y = r * Math.sin(a); return `M${x.toFixed(2)} ${(9 - y).toFixed(2)} A${r.toFixed(2)} ${r.toFixed(2)} 0 0 1 ${x.toFixed(2)} ${(9 + y).toFixed(2)}`; };
      return svg(Math.ceil(2.8 + rmax + IS / 2), `<circle cx="2.8" cy="9" r="2.8" fill="currentColor"/>` + st([rmax * 0.38, rmax * 0.69, rmax].map(arc).join(' ')));
    }
    case 'per': return svg(30, st('M0 10.6 H3.5 V1.4 H15 V10.6 H26.5 V1.4 H30') + st('M3.5 13 V18 M26.5 13 V18 M3.5 15.5 H26.5', 2));   // a square wave, one period marked under it
  }
  return '';
}

// ---------------------------------------------------------------- the grid
// 4 px at the screen's edges, 8 px between things, twelve key columns. The rail's buttons are two groups of four, each
// group spanning five key columns (0-4 and 7-11) so its outer edges sit on the keys'; the curtain's handle has the
// middle. RH: the rail's height; TH: a button's height in the content.
const GT = (() => {
  const M = 4, GAP = 8, KW = (1024 - 2 * M - 11 * GAP) / 12, KH = 64, RH = 34, TH = 44, keysTop = 600 - M - KH;
  const keyL = i => M + i * (KW + GAP), RG = GAP, RW = (keyL(4) + KW - keyL(0) - 3 * RG) / 4;
  const railX = i => (i < 4 ? keyL(0) : keyL(7)) + (i % 4) * (RW + RG);
  return { M, GAP, KW, KH, RH, TH, keysTop, R: 1024 - M, keyL, RG, RW, railX };
})();

// ---------------------------------------------------------------- the screen's own state
// What the meter's simulated state does not hold: the list that is open (dd), the section's tab and the 2nd
// measurement's function; the curtain's open pane, its messages (the events) and when they were last looked at; and the
// meter around the measurement: the network, the USB stick, an update waiting, the clock set, control from the network
// allowed and taken, viewers, logging, the touch lock, a command waiting for its second tap, warming up
const ui = { dd: 0, ttab: 'trend', second: 'acv', pane: null, seen: 0, update: true, clockSet: true, remoteCtl: true, viewers: 1, logging: false, touchlock: false, confirm: null,
  msgs: [{ sev: 'info', text: 'Warm-up done: the specification holds', t: Date.now() - 172 * 60000, t0: Date.now() - 172 * 60000, n: 1, pane: 'accuracy' },
    { sev: 'info', text: 'USB stick inserted: KINGSTON, 14.2 GB free', t: Date.now() - 25 * 60000, t0: Date.now() - 25 * 60000, n: 1, pane: 'usb' }],
  lan: true, wifi: 2, usb: true, remote: false, warming: false, beeper: true, limitsoff: false };
const clock = (style = '') => v('clock', style);
// the curtain: how far it is open and where it is going (0 shut, CUR.full open down to the function keys)
const curtain = { h: 0, target: 0, drag: null };
const CUR = { full: GT.keysTop - GT.M };

// ---------------------------------------------------------------- the function keys
// every symbol centred on one line, every name on one line under it, the same in every key
function keys(s) {
  const inner = GT.KH - 4, iy = (inner - (IH + 8 + 13)) / 2, ly = iy + IH + 8;
  const cells = FNS.map(([k, lab]) => B('fn:' + k, s.fn === k ? 'on' : '', `height:${GT.KH}px;padding:0;position:relative`,
      `<span style="position:absolute;left:0;right:0;top:${iy}px;height:${IH}px;display:flex;align-items:center;justify-content:center">${keyIcon(k)}</span>`
      + `<span style="position:absolute;left:0;right:0;top:${ly}px;height:13px;line-height:13px;text-align:center;font-size:12px;font-weight:500;opacity:.85">${lab}</span>`, lab)).join('');
  return `<div class="bb" style="height:${GT.KH + GT.M}px;grid-template-columns:repeat(12,minmax(0,1fr));background:transparent;border-top:0;padding:0 ${GT.M}px ${GT.M}px">${cells}</div>`;
}

// ---------------------------------------------------------------- the rail
const CARET = '<span class="caret" style="border-left-width:4px;border-right-width:4px;border-top-width:5px;margin-left:2px"></span>';
// the lists under the range and rate buttons: rows as tall as the content's buttons, 8 px apart, two keys wide on the key grid;
// the current choice lit; a tap outside closes
function ddList(s) {
  if (!ui.dd) return '';
  // 'theme': the curtain's Theme tile - every palette, over the messages' place from its left edge and its top, its
  // panel ending with the tiles; more rows than fit scroll
  if (ui.dd === 'theme') {
    const x = GT.keyL(6) + GT.GAP, y = GT.M + GT.RH + 16, w = 220, h = 2 * (2 * 84 + GT.GAP) + 2 * 16 + GT.TH;
    return `<div class="a" data-curlist data-act="ui:dd:0" style="left:0;top:0;width:1024px;height:600px;z-index:44"></div>`
      + `<div class="a clist" data-curlist style="box-sizing:border-box;left:${x - GT.GAP}px;top:${y}px;width:${w + 2 * GT.GAP}px;height:${h}px;padding:${GT.GAP}px;z-index:45;background:var(--panel);border:1px solid var(--bl);border-radius:7px">`
      + Object.entries(PAL).map(([k, p]) => B('pal:' + k, app.pal === k ? 'act' : '', `flex:none;height:${GT.TH}px;padding:0;font-size:16px`, p.name)).join('') + '</div>';
  }
  // 'second': the 2nd measurement's functions, under its button in the section (DD2); the demo's meter models AC volts
  const range = ui.dd === 'range', second = ui.dd === 'second';
  const x = second ? DD2.x : GT.railX(range ? 2 : 3), y = second ? DD2.y : GT.M + GT.RH + GT.GAP, w = second ? DD2.w : 2 * GT.RW + GT.RG;
  const rows = second ? [['second:off', 'Off', '', !ui.second], ['second:acv', 'AC volts', '', ui.second === 'acv']] : range
    ? [['setrange:auto', 'AUTO', 'picks the range', s.auto], ...sim.f().ranges.map((r, i) => ['setrange:' + i, `${fmtNum(r[0] * r[2])} ${r[1]}`, `to ${fmtNum(1.2 * r[0] * r[2])} ${r[1]}`, !s.auto && sim.rangeIdx === i])]
    : RATES.map((r, i) => ['setrate:' + i, r.label.toUpperCase(), `${r.extra ? 5 : 4}&#189; digits &#183; ${r.per} /s`, sim.rate === i]);
  return `<div class="a" data-act="ui:dd:0" style="left:0;top:0;width:1024px;height:600px;z-index:34"></div>`
    // a panel behind the rows: the rows keep the button's left edge, the panel reaches 8 px around them
    + `<div class="a" style="box-sizing:border-box;left:${x - GT.GAP - 1}px;top:${y}px;width:${w + 2 * GT.GAP + 2}px;padding:${GT.GAP}px;z-index:35;display:flex;flex-direction:column;gap:${GT.GAP}px;background:var(--panel);border:1px solid var(--bl);border-radius:6px">`
    + rows.map(([a, t, d, on]) => B(a, on ? 'on' : '', `height:${GT.TH}px;justify-content:space-between;padding:0 12px;font-size:14px${second ? '' : ';letter-spacing:.04em'}`,
      `<span>${t}</span><span style="font-size:12px;opacity:.75;letter-spacing:0;font-weight:400">${d}</span>`)).join('') + '</div>';
}
// status glyphs: the files in icons/ (16 px, 1.6 px strokes), drawn through a mask so they take the palette's label colour.
// Two fixed slots each side of the handle, so nothing shifts when one comes or goes: LAN and Wi-Fi at the left (both can be
// connected), the USB stick and remote control at the right. Warming up is shown at the uncertainty, which it affects.
// an icon file as a mask, so it takes a colour (the text's own by default)
const maskIcon = (file, px = 16, color = 'currentColor') => `<i style="display:block;flex:none;width:${px}px;height:${px}px;background:${color};-webkit-mask:url(icons/${file}.svg) center/${px}px ${px}px no-repeat;mask:url(icons/${file}.svg) center/${px}px ${px}px no-repeat"></i>`;
function statusGlyphs(side) {
  const g = (on, file, title) => `<span role="img" aria-label="${title}" style="display:block;width:16px;height:16px;flex:none;visibility:${on ? 'visible' : 'hidden'};background:var(--label);-webkit-mask:url(icons/${file}.svg) center/16px 16px no-repeat;mask:url(icons/${file}.svg) center/16px 16px no-repeat"></span>`;
  if (side === 'left') return g(ui.lan, 'status-lan', 'LAN') + g(ui.wifi != null, `status-wifi-${ui.wifi ?? 0}`, `Wi-Fi, signal ${ui.wifi ?? 0} of 3`);
  return g(ui.usb, 'status-usb-storage', 'USB stick') + g(ui.remote, 'status-remote', 'Remote control');
}
// The rail: RUN/HOLD, SINGLE, the range and the rate with their lists at the left; REL, MATH, TRIGGER and the menu at the
// right, each 34 px tall and taking touches over 44 px (hit44: 4 px up to the screen's edge, 6 px down into the gap).
// Between them the curtain's handle with what is connected either side of it. One line each, in capitals: the range is
// AUTO or the range itself (the reading's unit and the bar's scale tell the range on AUTO), the rate by name (the digits
// show its resolution); a unit keeps its case.
function rail(s) {
  const menu = `<span style="display:flex;flex-direction:column;gap:4px">${burger()}</span>`;
  const dot = `<span class="dot" data-blink style="${s.run === 'run' ? '' : 'background:var(--hold)'}"></span>`;   // RUN's dot: held in the same orange
  const items = [['run', dot + s.runLabel.toUpperCase(), 'act'], ['single', 'SINGLE', ''],
    // range and rate open a list under them (a caret says so); a function with one range keeps the plain button
    s.fixedRange ? ['range', '&#8212;', ''] : ['dd:range', (s.auto ? 'AUTO' : s.range) + CARET, 'on'],
    ['dd:rate', s.rate.toUpperCase() + CARET, ui.dd === 'rate' ? 'act' : ''], ['rel', 'REL', s.rel ? 'on' : ''], ['math', 'MATH', ''], ['trigger', 'TRIGGER', ''], ['menu', menu, '']];
  // RUN's outline in its state's own colour, the same as its dot, and its fill lightly tinted the same (12 %): green
  // while running, orange while held (--hold: the palette's warning colour 40 % of the way to its red, a true orange
  // where the warning colour is amber)
  const runEdge = act => { if (act !== 'run') return ''; const c = s.run === 'hold' ? 'var(--hold)' : 'var(--ok)'; return `;border-color:${c};background:color-mix(in srgb, ${c} 12%, var(--btn))`; };
  const btn = ([act, a, c], i) => B(act, (c ? c + ' ' : '') + 'hit44', `position:absolute;left:${GT.railX(i)}px;top:${GT.M}px;width:${GT.RW}px;height:${GT.RH}px;padding:0;flex-direction:column;gap:0;font-size:14px;letter-spacing:.04em${runEdge(act)}`,
    `<span style="display:flex;align-items:center;gap:6px;line-height:1.05">${a}</span>`, act === 'menu' ? 'Menu' : '');
  const hx = GT.railX(3) + GT.RW + GT.RG, hw = GT.railX(4) - GT.RG - hx;
  return items.map(btn).join('')
    // the handle stays on the screen's centre line; the glyphs hang off its sides. Its pill takes the colour of what
    // waits in the messages; while touch is locked it is a padlock over the lock's shield, and a 2 s hold on it unlocks
    // (a bar under it fills meanwhile)
    + `<div class="a" data-pull title="Pull down" style="left:${hx}px;top:0;width:${hw}px;height:${GT.M + GT.RH}px;cursor:grab;touch-action:none${ui.touchlock ? ';z-index:39' : ''}">`
    + (ui.touchlock ? `<span style="position:absolute;left:50%;top:50%;margin:-10px 0 0 -9px;color:var(--text)">${maskIcon('tile-lock', 18)}</span><span data-lockbar style="position:absolute;left:50%;bottom:4px;margin-left:-16px;width:0;height:2px;border-radius:1px;background:var(--text)"></span>`
      : `<span style="position:absolute;left:50%;top:50%;width:32px;height:5px;margin:-2.5px 0 0 -16px;border-radius:3px;background:${curPill()}"></span>`)
    + `<span style="position:absolute;right:calc(50% + 24px);top:50%;margin-top:-8px;display:flex;gap:4px">${statusGlyphs('left')}</span>`
    + `<span style="position:absolute;left:calc(50% + 24px);top:50%;margin-top:-8px;display:flex;gap:4px">${statusGlyphs('right')}</span></div>`;
}

// ---------------------------------------------------------------- the reading card
// the reading: monospaced and never scaled; the sign has its own narrow slot, kept free when positive, so the digits never jump
function reading(s, right, inkTop, F) {
  // DSEG7's digits fill the em: their ink runs from the box's top to the baseline, F tall
  const k = F / 146, boxTop = inkTop, mid = F / 2, t = Math.round(0.095 * F), len = Math.round(0.34 * F);
  return `<div class="a" data-reading style="right:${1024 - right}px;top:${boxTop}px;display:flex;align-items:flex-start;gap:${Math.round(22 * k)}px">`
    + `<span data-v="sign" data-hide="1" style="flex:none;width:${len}px;height:${t}px;margin-top:${(mid - t / 2).toFixed(1)}px;margin-right:${-Math.round(16 * k)}px;background:var(--value);clip-path:polygon(${t / 2}px 0,calc(100% - ${t / 2}px) 0,100% 50%,calc(100% - ${t / 2}px) 100%,${t / 2}px 100%,0 50%)"></span>`
    + `<span class="seg7" data-v="valueU" data-abs="1" style="font-size:${F}px"></span>`
    + `<span class="unit" style="font-size:${(62 * k).toFixed(1)}px;margin-top:${(42.5 * k).toFixed(1)}px;line-height:1;color:var(--value)">${s.unit}</span></div>`;
}
// The bar graph: continuous, the fill moving by the pixel (about 0.2 % of full scale). Its rows: the limits' values, the
// track with the fill, ticks every 5 % of full scale (tall at every quarter), and the scale's numbers. The fill is one
// colour (blue on PASS, a quieter red on FAIL); the limits are lines across it.
function bar(s, x0, y, x1, h = 64, or = 1.2) {   // or: the scale runs to ±or of full scale, the data sheet's 20 % over-range
  const W = x1 - x0, trkH = h - 14 - 3 - 3 - 14, fillH = Math.round(trkH * 0.6), tickH = trkH - fillH - 3;
  const X = f => (f / or + 1) / 2 * W, n = Math.round(2 * or / 0.05);   // a tick every 5 % of full scale
  const ticks = Array.from({ length: n + 1 }, (_, i) => { const f = -or + i * 0.05, major = Math.abs(f * 4 - Math.round(f * 4)) < 1e-6 || i === 0 || i === n;
    return `<span style="position:absolute;left:${(X(f) - 0.5).toFixed(1)}px;top:0;width:1px;height:${major ? tickH : Math.round(tickH / 2)}px;background:${major ? 'var(--label)' : 'var(--dim)'}"></span>`; }).join('');
  // the scale's numbers centred on their ticks, the unit hung after each (none on 0), so the centring holds for the number
  const lab = (f, t, u) => `<span style="position:absolute;left:${X(f).toFixed(1)}px;transform:translateX(-50%)">${hangNum(u ? `${t} ${u}` : t)}</span>`;
  // the track: the range in the unlit colour, the over-range at each end in a quieter grey
  const zone = (l, r, bg) => `<div style="position:absolute;left:${l.toFixed(1)}px;top:0;width:${(r - l).toFixed(1)}px;height:100%;background:${bg}"></div>`;
  const quiet = 'color-mix(in srgb, var(--unlit) 45%, var(--bg))';
  return `<div class="a" data-bar="cont" data-clamp="1" data-or="${or}" style="left:${x0}px;top:${y}px;width:${W}px;height:${h}px">`
    + `<div data-area style="position:absolute;left:0;top:0;width:${W}px;height:${h}px">`
    + '<span class="lzl" data-zl="lo"></span><span class="lzl" data-zl="hi"></span>'   // the limits' values, over their lines
    + `<div style="position:absolute;left:0;top:17px;width:${W}px;height:${fillH}px">`
    + zone(0, X(-1), quiet) + zone(X(-1), X(1), 'var(--unlit)') + zone(X(1), W, quiet)
    // the fill pieces; the limits as lines across the track; min and max as small arrows over it, pointing down
    + '<div class="cf" data-f="0"></div><div class="cf" data-f="1"></div><div class="cf" data-f="2"></div>'
    + '<div class="clim" data-lim="lo"></div><div class="clim" data-lim="hi"></div></div>'
    + `<div style="position:absolute;left:0;top:${17 + fillH + 3}px;width:${W}px;height:${tickH}px">${ticks}</div>`
    + `<div data-scale style="position:absolute;left:0;top:${17 + trkH + 3}px;width:100%;height:14px;font-size:12px;line-height:14px;color:var(--label);white-space:nowrap">`
    + lab(-1, s.lo, s.unit) + lab(-0.5, '-' + s.half, s.unit) + lab(0, '0') + lab(0.5, s.half, s.unit) + lab(1, s.hi, s.unit) + '</div></div></div>';
}

// ---------------------------------------------------------------- the section under the reading
// A chart on the section's frame (top line y0, bottom line y1): the scale's unit and values in a 50 px gutter from x
// (room for "-118.97"), the plot, and its labels in the 20 px below. view 'trend': the readings over time, with a 76 px
// strip at the right for the marks - an arrow and a value up to "-119.042" at the highest, the average and the lowest
// reading since Clear, and the standard deviation beside its band (peak to peak is the distance between two of them).
// 'hist': the histogram, its side scale in percent of the readings; it keeps 40 px at its right for the last value's
// hung unit (the widest over every function and range, "0.009 MΩ", then ends 3 px inside the card's content).
// 'second': the 2nd measurement's trend, to the right edge, no marks; `empty` while it is off: its grid alone.
function chart(s, y0, y1, { x, right, view, empty = false }) {
  const hist = view === 'hist', second = view === 'second', strip = view === 'trend';
  const plotL = x + 50, plotR = right - (strip ? 76 : hist ? 40 : 0), ph = y1 - y0, pw = plotR - plotL, gw = plotL - 6 - x;
  const out = [`<div class="a" data-panel style="left:0;top:${y0}px;width:1024px;height:${ph + 26}px">`];
  // the second measurement's trace in the text colour, like its value: yellow stays the main reading's
  out.push(canvas(hist ? 'hist' : 'trend', plotL, 0, pw, ph, second ? { second: 1, empty: empty ? 1 : 0 } : {}));
  out.push(`<span class="a dim" ${hist ? '' : 'data-v="tunit" '}style="left:${x}px;top:-7px;width:${gw}px;text-align:right;font-size:12px;line-height:14px">${hist ? '%' : second ? (empty ? '' : 'V') : s.unit}</span>`
    + [0, 1, 2, 3, 4].map(k => `<span class="a dim" data-v="${hist ? 'hy' : 'ytk'}" data-k="${k}" style="left:${x}px;width:${gw}px;text-align:right;font-size:12px;white-space:nowrap"></span>`).join(''));
  // the histogram's values at the quarters, each with its unit hung after it; the trend's times on round ticks (placed
  // by axisLabels), the right edge reading t
  if (hist) for (let k = 0; k <= 4; k++) out.push(`<span class="a dim" data-v="hx" data-k="${k}" data-hang="1" data-unit="${s.unit}" style="left:${(plotL + k * pw / 4).toFixed(1)}px;top:${ph + 6}px;transform:translateX(-50%);white-space:nowrap;font-size:12px"></span>`);
  else for (let k = 0; k <= 6; k++) out.push(`<span class="a dim" data-v="tx" data-k="${k}" data-dyn="1" data-x0="${plotL}" style="left:${(plotL + k * pw / 6 - 24).toFixed(1)}px;top:${ph + 6}px;width:48px;text-align:center;font-size:12px"></span>`);
  if (!strip) return out.join('') + '</div>';
  // the marks, placed each frame from the plot's scale (live.js placeMarks). No words: max is always the highest value,
  // min the lowest (they push apart in that order); the average's value is grey like its line; an arrow pinned to the
  // plot's edge (the value is off the scale) is hollow. The values carry no unit: it stands over them, on the same line
  // as the scale's
  const arrow = k => `<div class="mka${k === 'avg' ? ' mkg' : ''}" data-mk="${k}" style="left:${plotR + 2}px"><svg width="8" height="10" viewBox="0 0 8 10"><path d="M7.25 0.75 L7.25 9.25 L0.75 5 Z"/></svg></div>`;
  out.push(`<span class="a dim" style="left:${plotR + 14}px;top:-7px;font-size:12px;line-height:14px">${s.unit}</span>`);
  out.push(['max', 'avg', 'min'].map(k => arrow(k) + `<span class="mkl${k === 'avg' ? ' mkg' : ''}" data-mkl="${k}" style="left:${plotR + 14}px"><b data-v="${k}"></b></span>`).join(''));
  out.push(`<span class="mkl mks" data-mkl="sd" style="left:${plotR + 10}px"><i>&#963;</i><b data-v="sdev"></b></span>`);
  return out.join('') + '</div>';
}

// The section's tabs, folder tabs.
// A tab row on the bare ground over the panel, on the rail's grid (a tab as wide as a rail button, the same gap): the views as
// words in sentence case; the open one stands on a piece of the panel that rises into the row, joined to it by concave fillets
// (each a card-coloured square under a ground-coloured circle: flat fills, as Slint draws them). At the right what CLEAR
// resets, in words, then CLEAR, a rail button under the menu button. The rail's height to see, 44 px to touch.
// Every view keeps one frame inside the panel: top line y0, bottom line y1, its labels in the 20 px below.
// G: the section's box (x0, x1, y0, y1), the panel's padding, the ground colour.
const TABS = [['trend', 'Trend'], ['hist', 'Histogram'], ['stats', 'Statistics'], ['second', '2nd']];
function section(s, G) {
  const view = ui.ttab || 'trend', ai = Math.max(0, TABS.findIndex(t => t[0] === view)), H = GT.RH, R = 8;
  const tabX = i => GT.keyL(0) + i * (GT.RW + GT.RG), ax = tabX(ai), py = G.y0 + H, out = [];
  // the panel (its top-left corner square under the first tab: the edge runs straight up into it), then the open tab
  out.push(`<div class="a" style="left:${G.x0}px;top:${py}px;width:${G.x1 - G.x0}px;height:${G.y1 - py}px;border-radius:${ai ? R : 0}px ${R}px ${R}px ${R}px;background:var(--bg)"></div>`
    + `<div class="a" style="left:${ax}px;top:${G.y0}px;width:${GT.RW}px;height:${H}px;border-radius:${R}px ${R}px 0 0;background:var(--bg)"></div>`);
  // a fillet: the square reaches 1 px under the tab so no seam shows; the circle's centre is the square's outer top corner
  const fillet = left => { const x = left ? ax - R : ax + GT.RW;
    return `<div class="a" style="left:${left ? x : x - 1}px;top:${py - R}px;width:${R + 1}px;height:${R}px;background:var(--bg)"></div>`
      + `<div class="a" style="left:${left ? x - R : x}px;top:${py - 2 * R}px;width:${2 * R}px;height:${2 * R}px;border-radius:${R}px;background:${G.ground}"></div>`; };
  out.push((ai ? fillet(true) : '') + fillet(false));
  // the 2nd's dot hangs after its word (the word stays centred): RUN's colours, green while measuring, orange on hold
  const dot = `<span style="position:absolute;left:100%;top:50%;width:8px;height:8px;margin:-4px 0 0 6px;border-radius:4px;background:${s.run === 'run' ? 'var(--ok)' : 'var(--hold)'}"></span>`;
  out.push(TABS.map(([k, t], i) => `<button class="tabf${i === ai ? ' on' : ''}" data-act="tab:${k}" style="left:${tabX(i)}px;top:${G.y0}px;width:${GT.RW}px;height:${H}px"><span style="position:relative">${t}${k === 'second' && ui.second ? dot : ''}</span></button>`).join(''));
  const cx = GT.railX(7);
  out.push(`<div class="a" style="right:${1024 - cx + 12}px;top:${G.y0}px;height:${H}px;display:flex;align-items:center"><span class="dim" style="font-size:14px;font-variant-numeric:tabular-nums;white-space:nowrap"><span data-v="n"></span> readings in <span data-v="time"></span></span></div>`
    + B('clear', 'hit44c', `position:absolute;left:${cx}px;top:${G.y0}px;width:${GT.RW}px;height:${H}px;padding:0;font-size:14px;letter-spacing:.04em`, 'CLEAR'));
  const A = { x0: G.x0 + G.pad, x1: G.x1 - G.pad }, y0 = py + G.pad + 7, y1 = G.y1 - G.pad - 20;
  if (view === 'trend' || view === 'hist') out.push(chart(s, y0, y1, { x: A.x0, right: A.x1, view }));
  else if (view === 'stats') out.push(statsGrid(s, A, y0, y1));
  else out.push(secondView(s, A, y0, y1));
  return out.join('');
}
// Roboto's baseline in a line box: half the leading, then the ascent (hhea 1900/2048 up, 500/2048 down); its cap height 1456/2048
const blo = (F, LH) => (LH - 1.1719 * F) / 2 + 0.9277 * F, CAPH = 0.7109;
// the statistics since the last Clear: three columns of three rows on a 320 px pitch. A name at the column's left, its value
// right-aligned on one edge (decimal points line up, nothing moves as it changes), the unit hung after it. Column 1 reads like
// the trend's strip (max, average, min); column 2 is how much it moves; column 3 how it was sampled and judged.
// The first row's digits start on the frame's top line, the last row stands on its bottom line.
function statsGrid(s, A, y0, y1) {
  const cols = [[['Max', 'max', s.unit], ['Average', 'avg', s.unit], ['Min', 'min', s.unit]],
    [['Peak to peak', 'pp', s.unit], ['Std deviation', 'sdev', s.unit], ['Drift', 'drift', '', 'driftU']],
    [['Rate', 'rate', '/s'], ['Outside limits', 'failed', '']]];
  const pitch = 320, valR = 216, F = 26, b0 = y0 + CAPH * F, step = (y1 - b0) / 2;
  return cols.map((rows, c) => rows.map(([name, hook, u, uhook], i) => {
    const x = A.x0 + c * pitch, base = b0 + i * step;
    return `<div class="a dim" style="left:${x}px;top:${(base - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px;white-space:nowrap">${name}</div>`
      + `<span class="a" data-v="${hook}" style="right:${1024 - x - valR}px;top:${(base - blo(F, F)).toFixed(1)}px;font-size:${F}px;line-height:${F}px;color:var(--text);font-variant-numeric:tabular-nums;white-space:nowrap"></span>`
      + `<span class="a dim" ${uhook ? `data-v="${uhook}" ` : ''}style="left:${x + valR + 6}px;top:${(base - blo(14, 14)).toFixed(1)}px;font-size:14px;line-height:14px;white-space:nowrap">${u}</span>`;
  }).join('')).join('');
}
// the second measurement: a second function on the same input, with its own trend. At the left, on the frame's top line, its
// function (a list, with Off) and SWAP (it trades places with the main measurement); its value stands on the frame's bottom
// line in the reading's own 7-segment face, in the text colour: yellow stays the main reading's. At the right its trend, the
// gutter from the 2nd tab's left edge. Off: the button says so in the same place, a line says what it is for, the grid stays empty.
let DD2 = { x: 0, y: 0, w: 0 };   // where the function list opens (ddList)
function secondView(s, A, y0, y1) {
  const on = !!ui.second, bw = 2 * GT.KW + GT.GAP, F = 52, gx = GT.keyL(0) + 3 * (GT.RW + GT.RG);
  DD2 = { x: A.x0, y: y0 + GT.TH + GT.GAP, w: bw };
  const at = (x, w) => `position:absolute;left:${x}px;top:${y0}px;width:${w}px;height:${GT.TH}px;font-size:14px`;
  return B('dd:second', ui.dd === 'second' ? 'act' : '', `${at(A.x0, bw)};justify-content:space-between;padding:0 14px`, `${on ? 'AC volts' : 'Off'}${CARET}`)
    + (on ? B('swap', '', `${at(A.x0 + bw + GT.GAP, GT.KW)};padding:0;letter-spacing:.04em`, 'SWAP')
      // DSEG7's digits fill the em (see readingT): the box's top is the ink's top, the ink's bottom F under it; the unit centred
      // on the digits' middle, as beside the main reading
      + `<div class="a" style="left:${A.x0}px;top:${y1 - F}px;display:flex;align-items:flex-start;gap:8px"><span class="seg7" data-v="sec2" style="font-size:${F}px;color:var(--text)"></span><span style="font-size:26px;line-height:26px;margin-top:${F / 2 - 13}px;color:var(--text)">V</span></div>`
      : `<div class="a" style="left:${A.x0}px;top:${(y1 - 26 - blo(26, 26)).toFixed(1)}px;font-size:26px;line-height:26px;white-space:nowrap">2nd is off</div>`
      + `<div class="a dim" style="left:${A.x0}px;top:${(y1 - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px;white-space:nowrap">A second function on the same input.</div>`)
    + chart(s, y0, y1, { x: gx, right: A.x1, view: 'second', empty: !on });
}

// ---------------------------------------------------------------- the curtain
// One stop: it opens down to the function keys, which stay in sight and in use. On the screen's ground, like the rail:
// at the left the control centre on the keys' grid (time and date; six switches that wear their state; brightness; six
// status tiles that open their details), at the right the message centre (what needs attention, each with at most one
// action), or the details of the status tile that was tapped. No pop-ups: details open in place.
// Messages are of two kinds: conditions hold until they are resolved and cannot be cleared; events happened and can.
const CUR_SINCE = {};   // when each condition first held: a new one is unseen until the curtain has been opened
const hm = t => new Date(t).toTimeString().slice(0, 5);
function curMessages() {
  const cond = [
    ui.remote && { key: 'remote', sev: 'warn', text: '192.0.2.50 controls the meter', sub: 'over the network', act: 'cur:takeback', label: 'TAKE BACK', pane: 'network' },
    !ui.clockSet && { key: 'clock', sev: 'warn', text: 'The clock is not set', sub: 'it lost its time; logs and screenshots are stamped with it', act: 'cur:setclock', label: 'SET' },
    ui.warming && { key: 'warm', sev: 'warn', text: 'Warming up', sub: 'the specification holds once the temperature inside has settled', pane: 'accuracy' },
    ui.update && { key: 'update', sev: 'info', text: 'Version 0.0.7 is on offer', sub: 'this meter runs 0.0.6', act: 'cur:install', label: 'DOWNLOAD', pane: 'software' },
    ui.logging && { key: 'log', sev: 'info', text: 'Logging to the USB stick', hook: 'logState', act: 'cur:log', label: 'STOP', pane: 'usb' },
  ].filter(Boolean), now = Date.now(), rank = { error: 0, warn: 1, info: 2 };
  for (const k of Object.keys(CUR_SINCE)) if (!cond.some(c => c.key === k)) delete CUR_SINCE[k];
  for (const c of cond) { c.cond = true; c.t = CUR_SINCE[c.key] || (CUR_SINCE[c.key] = now); }
  return cond.sort((a, b) => rank[a.sev] - rank[b.sev]).concat([...ui.msgs].reverse());
}
// the rail's pill: a warning or an error that still holds keeps its colour; otherwise bright while something is unseen
function curPill() {
  const m = curMessages(), fresh = m.filter(x => x.t > (ui.seen || 0));
  const worst = l => l.some(x => x.sev === 'error') ? 'var(--danger)' : l.some(x => x.sev === 'warn') ? 'var(--warn)' : '';
  return worst(m.filter(x => x.cond)) || worst(fresh) || (fresh.length ? 'var(--text)' : 'var(--dim)');
}
function curtainHtml(s) {
  const P = PAL[app.pal], W2 = 2 * GT.KW + GT.GAP, TILE = 84, colW = 6 * GT.KW + 5 * GT.GAP, rx = GT.keyL(6);
  // rows: header; two rows of switches; brightness; two rows of status tiles. 8 px inside a group, 16 px between groups;
  // under them the handle's zone, 44 px to the sheet's edge
  const R1 = GT.M + GT.RH + 16, R2 = R1 + TILE + GT.GAP, SY = R2 + TILE + 16, R3 = SY + GT.TH + 16, R4 = R3 + TILE + GT.GAP, bottom = R4 + TILE;
  const tile = (col, y, act, ic, name, state, o = {}) => `<button class="b ctile${o.on ? ' on' : o.open ? ' act' : ''}${act.startsWith('cur:pane:') || act === 'cur:menu' || act === 'dd:theme' ? ' opens' : ''}${o.off ? ' off' : ''}" data-act="${act}" style="left:${GT.keyL(2 * col)}px;top:${y}px;width:${W2}px;height:${TILE}px">`
    + `<span class="ct1">${maskIcon(ic, 18)}<span>${name}</span></span><span class="ct2"${o.hook ? ` data-v="${o.hook}"` : ''}${o.warn ? ' style="color:var(--warn)"' : ''}>${state}</span></button>`;
  // the header's text starts where the tiles' icons do; the date sits on the time's baseline
  const date = new Date().toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' }), inset = 14;
  const head = `<div class="a" style="left:${GT.M + inset}px;top:${GT.M}px;height:${GT.RH}px;display:flex;align-items:baseline;gap:12px">${clock('font-size:26px;line-height:34px;font-variant-numeric:tabular-nums')}<span class="dim" style="font-size:14px;font-weight:400">${date}</span></div>`;
  // the switches: a tap acts, the state is written on the tile; what is on is the rail's blue
  const remote = ui.remote ? '192.0.2.50 in control' : !ui.remoteCtl ? 'Blocked' : `Allowed, ${ui.viewers} viewer${ui.viewers === 1 ? '' : 's'}`;
  const sw = tile(0, R1, 'ui:beeper', 'tile-beeper', 'Beeper', ui.beeper ? 'On' : 'Off', { on: ui.beeper })
    + tile(1, R1, 'cur:lock', 'tile-lock', 'Touch lock', 'Off')
    // (a screenshot and a log go to a USB stick: without one the two tiles say so, and do nothing)
    + tile(2, R1, 'cur:shot', 'tile-screenshot', 'Screenshot', ui.usb ? 'To the USB stick' : 'No USB stick', { off: !ui.usb })
    + tile(0, R2, 'cur:log', 'tile-logging', 'Logging', ui.usb || ui.logging ? 'Off' : 'No USB stick', { on: ui.logging, hook: ui.logging ? 'logState' : '', off: !ui.usb && !ui.logging })
    + tile(1, R2, 'dd:theme', 'tile-theme', 'Theme', PAL[app.pal].name)
    + tile(2, R2, 'cur:remote', 'status-remote', 'Remote control', remote, { on: ui.remoteCtl });
  // brightness: a drawn slider; the screen follows the thumb (live.js)
  const x0 = 52, x1 = colW - 72, pct = (app.bright - 30) / 70;
  const slider = `<div class="a" data-slider data-x0="${x0}" data-x1="${x1}" style="left:${GT.M}px;top:${SY}px;width:${colW}px;height:${GT.TH}px;touch-action:none;cursor:pointer">`
    + `<span style="position:absolute;left:${inset}px;top:13px;color:var(--label)">${maskIcon('tile-sun', 18)}</span>`
    + `<span style="position:absolute;left:${x0}px;width:${x1 - x0}px;top:20px;height:4px;border-radius:2px;background:var(--unlit)"></span>`
    + `<span data-fill style="position:absolute;left:${x0}px;width:${(pct * (x1 - x0)).toFixed(1)}px;top:20px;height:4px;border-radius:2px;background:var(--text)"></span>`
    + `<span data-thumb style="position:absolute;left:${(x0 + pct * (x1 - x0) - 10).toFixed(1)}px;top:12px;width:20px;height:20px;border-radius:10px;background:var(--text)"></span>`
    + `<span data-pct class="dim" style="position:absolute;right:${inset}px;top:0;height:${GT.TH}px;display:flex;align-items:center;font-size:14px;font-weight:400;font-variant-numeric:tabular-nums">${app.bright} %</span></div>`;
  // the status tiles: the state in words, in the warning colour only when something is wrong; a tap opens the details
  const net = ui.lan ? '192.0.2.10' + (ui.wifi != null ? '<br>Wi-Fi lab-net' : '') : ui.wifi != null ? 'Wi-Fi lab-net<br>192.0.2.11' : 'Not connected';
  const st = tile(0, R3, 'cur:pane:accuracy', 'tile-accuracy', 'Accuracy', ui.warming ? 'Warming up' : '1-year spec applies', { open: ui.pane === 'accuracy', warn: ui.warming })
    + tile(1, R3, 'cur:pane:network', ui.lan || ui.wifi == null ? 'status-lan' : `status-wifi-${ui.wifi}`, 'Network', net, { open: ui.pane === 'network' })
    + tile(2, R3, 'cur:pane:usb', 'status-usb-storage', 'USB stick', ui.usb ? '14.2 GB free' : 'None', { open: ui.pane === 'usb' })
    + tile(0, R4, 'cur:pane:software', 'tile-software', 'Software', ui.update ? '0.0.7 is on offer' : '0.0.6, up to date', { open: ui.pane === 'software' })
    + tile(1, R4, 'cur:pane:power', 'tile-power', 'Power', '', { open: ui.pane === 'power', hook: 'uptime' })
    + tile(2, R4, 'cur:menu', 'tile-settings', 'All settings', 'Menu');
  // the right half: its title on the time's baseline, starting where the messages' icons do; one command at its right
  const title = { accuracy: 'Accuracy', network: 'Network', usb: 'USB stick', software: 'Software', power: 'Power' }[ui.pane] || 'Messages';
  const cmd = (act, label) => B(act, 'hit44c', `position:absolute;left:${rx + colW - 10 - GT.RW}px;top:${GT.M}px;width:${GT.RW}px;height:${GT.RH}px;padding:0;font-size:14px;letter-spacing:.04em`, label);
  const rhead = `<div class="a" style="left:${rx + 16}px;top:${(GT.M + blo(26, 34) - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px">${title}</div>`
    + (ui.pane ? cmd('cur:close', 'CLOSE') : ui.msgs.length ? cmd('cur:clear', 'CLEAR ALL') : '');
  return `<div class="a" data-curtain style="left:0;top:0;width:1024px;height:${curtain.h.toFixed(0)}px;overflow:hidden;background:${P.bg};z-index:40">`
    + `<div style="position:absolute;left:0;top:0;width:1024px;height:${CUR.full}px">${head}${sw}${slider}${st}${rhead}${ui.pane ? curPane(rx, R1, colW, bottom - R1) : curList(rx, R1, colW, bottom - R1)}</div>`
    // the handle at the sheet's lower edge, and a line along it
    + `<div data-handle style="position:absolute;left:0;bottom:0;width:1024px;height:${CUR.full - bottom - 2}px;display:flex;align-items:center;justify-content:center;background:${P.bg};border-bottom:1px solid var(--bl);box-sizing:border-box;cursor:grab;touch-action:none"><span style="width:32px;height:5px;border-radius:3px;background:var(--dim)"></span></div></div>`;
}
// the messages: flat cards a key tall; the severity icon alone is coloured; a second line says when, or what follows
function curList(x, y, w, h) {
  const msgs = curMessages(), col = { error: 'var(--danger)', warn: 'var(--warn)', info: 'var(--dim)' }, ic = { error: 'msg-error', warn: 'msg-warn', info: 'msg-info' };
  if (!msgs.length) return `<div class="a dim" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;display:flex;align-items:center;justify-content:center;font-size:14px;font-weight:400">Nothing needs attention.</div>`;
  const row = m => `<div class="cmsg"${m.pane ? ` data-act="cur:pane:${m.pane}"` : ''}>${maskIcon(ic[m.sev], 16, col[m.sev])}`
    + `<span class="cm"><span class="cm1">${m.text}</span><span class="cm2"${m.hook ? ` data-v="${m.hook}"` : ''}>${m.cond ? m.sub || '' : m.n > 1 ? `${m.n} times since ${hm(m.t0)}` : hm(m.t)}</span></span>`
    + (m.act ? B(m.act, '', `flex:none;width:${GT.RW}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, m.label) : '') + '</div>';
  return `<div class="a clist" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px">${msgs.map(row).join('')}</div>`;
}
// a status tile's details: one flat card in the messages' place; facts as name and value, its commands right under them
function curPane(x, y, w, h) {
  const kv = rows => rows.filter(Boolean).map(([k, t, o = {}]) => `<div class="ckv"><span class="dim">${k}</span><span${o.hook ? ` data-v="${o.hook}"` : ''}${o.warn ? ' style="color:var(--warn)"' : ''}>${t}</span></div>`).join('');
  const note = t => `<div class="dim" style="font-size:14px;font-weight:400;line-height:20px">${t}</div>`;
  const cmds = (...b) => `<div style="margin-top:6px;display:flex;gap:${GT.GAP}px">${b.filter(Boolean).map(([act, label, cls = '']) => B(act, cls, `flex:1;max-width:${((w - 32 - GT.GAP) / 2).toFixed(1)}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, label)).join('')}</div>`;
  const ip = ui.lan ? '192.0.2.10' : ui.wifi != null ? '192.0.2.11' : null;
  const body = {
    accuracy: () => kv([['State', ui.warming ? 'Warming up' : 'The 1-year spec applies', { warn: ui.warming }], ['Spec in use', 'DM858 data sheet, 1 year, 23 &#177; 5 &#176;C'],
      ['Inside', ui.warming ? '36.8 &#176;C, rising 0.4 &#176;C a minute' : '41.3 &#176;C, steady'], ['Running', '', { hook: 'uptime2' }],
      // the calibration the meter reads by (it holds no date of it: nothing here says when the next one is due)
      ['Calibration', 'the meter&#8217;s own, id 1A2B3C4D']]),
    network: () => ip ? `<div style="display:flex;gap:16px"><div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:10px">`
      + kv([['LAN', ui.lan ? '192.0.2.10' : 'no cable'], ['Wi-Fi', ui.wifi != null ? 'lab-net' : 'off'], ui.wifi != null && ['', '192.0.2.11'], ui.wifi != null && ['Signal', `${ui.wifi} of 3`],
        ['Remote page', `http://${ip}`], ['Viewers', ui.remote ? `${ui.viewers}, 192.0.2.50 in control` : String(ui.viewers)]])
      + `</div><div style="flex:none;width:148px">${QR.svg(`http://${ip}`, 148)}<div class="dim" style="margin-top:8px;font-size:12px;font-weight:400;line-height:16px;text-align:center">Scan to open the remote page</div></div></div>`
      + cmds(['cur:netset', 'SETTINGS'])
      : note('No network. Plug in a cable, or join a Wi-Fi network.') + cmds(['cur:netset', 'SETTINGS']),
    usb: () => ui.usb ? kv([['Name', 'KINGSTON'], ['Free', '14.2 GB of 16 GB'], ['Saved here', 'screenshots and logs, in OpenDM858']]) + cmds(['cur:eject', 'EJECT'])
      : note('No USB stick. Screenshots and logs are saved to one: put a stick in to take them.'),
    software: () => kv([['Running', 'OpenDM858 0.0.6'], ['Newest', ui.update ? '0.0.7, on offer' : 'up to date'], ['Channel', 'Stable']])
      + (ui.update ? cmds(['cur:whatsnew', 'WHAT&#8217;S NEW'], ['cur:install', 'DOWNLOAD']) : cmds(['cur:check', 'CHECK NOW'])),
    // a second tap within 3 s confirms: the button says so meanwhile
    power: () => kv([['Running', '', { hook: 'uptime2' }]]) + note('Shut down leaves the meter in standby; its power key starts it again.')
      + cmds(['cur:power:restart', ui.confirm === 'restart' ? 'CONFIRM RESTART' : 'RESTART', ui.confirm === 'restart' ? 'armed' : ''], ['cur:power:down', ui.confirm === 'down' ? 'CONFIRM SHUT DOWN' : 'SHUT DOWN', ui.confirm === 'down' ? 'armed' : '']),
  }[ui.pane];
  return `<div class="a" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;box-sizing:border-box;padding:16px;border-radius:8px;background:var(--bg);display:flex;flex-direction:column;gap:10px">${body ? body() : ''}</div>`;
}

// ---------------------------------------------------------------- the whole screen
// On the ground the rail and the function keys; between them two cards 8 px from the rail, each other and the keys, 16 px
// of padding inside: the reading with its bar graph, and the section, whose tab row stands on the ground. Everything
// left-aligned on the cards' inner edge; the bar edge to edge.
function screen(s) {
  const CP = 16, c1Top = GT.M + GT.RH + GT.GAP, c2Bot = GT.keysTop - GT.GAP, L = GT.M + CP, R = GT.R - CP;
  const F = 122, colW = 2 * GT.KW, barH = 64, inkTop = c1Top + CP, inkBottom = inkTop + F, barY = inkBottom + 24, c1Bot = barY + barH + CP, c2Top = c1Bot + GT.GAP;
  // the outlines (buttons, keys, lists) a step quieter than the palette's - its outline colour 62 % toward the ground -
  // and the buttons' fill one step toward the text, so the fill carries the button's shape
  const P = PAL[app.pal], quiet = `--bl:color-mix(in srgb, ${P.bl} 62%, ${P.bg});--btn:color-mix(in srgb, ${P.btn} 88%, ${P.text})`;
  // the cards' surface: the palette's panel colour (a step off the ground), or the ground 8 % toward the text where the
  // two are one. Inside the screen it is the ground for the cutouts too (labels, the limit lines' cut)
  const card = P.panel.toLowerCase() !== P.bg.toLowerCase() ? P.panel : mixHex(P.bg, P.text, 0.08);
  // PASS is filled green as FAIL is filled red: its text black or white, whichever stands out more on the green
  const pon = contrast('#000000', P.pass) >= contrast('#ffffff', P.pass) ? '#000000' : '#ffffff';
  const tune = `;--passon:${pon};--hold:${mixHex(P.warn, P.danger, 0.4)}`;
  // touch locked (the curtain's switch): a shield over everything but the handle takes the touches
  const shield = ui.touchlock ? `<div class="a" data-lockshield style="left:0;top:0;width:1024px;height:600px;z-index:38"></div>` : '';
  return `<div class="a main" style="left:0;top:0;width:1024px;height:600px;${quiet}${tune};--bg:${card}">`
    + `<div class="a" style="left:${GT.M}px;top:${c1Top}px;width:${GT.R - GT.M}px;height:${c1Bot - c1Top}px;border-radius:8px;background:var(--bg)"></div>`
    + shield + rail(s)
    // the left column, as wide as PASS/FAIL under it: the uncertainty, and its spec, which wraps rather than runs into
    // the reading. Its first line's ink (the ± and the digits' tops) on the reading's ink top: the text box sits 4.5 px higher
    + `<div class="a" style="left:${L}px;top:${inkTop - 4.5}px;width:${colW}px;line-height:1.15">`
    + `<div style="font-size:26px;white-space:pre;font-variant-numeric:tabular-nums">&#177; ${v('uncF')}</div><div class="dim" style="font-size:14px;margin-top:2px">${v('uncSpecA')}</div>`
    // the second line: the conditions and the period; while warming up it says so, in the palette's warning colour
    + `<div class="${ui.warming ? '' : 'dim'}" style="font-size:14px;${ui.warming ? 'color:var(--warn)' : ''}">${v('uncSpecB')}</div></div>`
    // PASS/FAIL is a control: it opens the limits
    + `<div class="a press" data-act="limits" role="button" style="left:${L}px;top:${inkBottom - GT.TH}px;width:${colW}px;height:${GT.TH}px;cursor:pointer"><span class="ltag bt" data-v="limit2"></span></div>`
    + reading(s, R, inkTop, F)
    + bar(s, L, barY, R, barH)
    + section(s, { x0: GT.M, x1: GT.R, y0: c2Top, y1: c2Bot, pad: CP, ground: P.bg })
    + keys(s) + ddList(s) + curtainHtml(s) + '</div>';
}
