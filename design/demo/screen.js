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
// Resistance is one key: the reading card's 4W button picks the variant, which the key's name says. Frequency and
// period are one key too - one measurement, the counter's: the card shows both, and the key's name says which is the
// reading. DC power and AC power follow the volts and the amps they combine.
const FNS = [['dcv', 'DCV'], ['acv', 'ACV'], ['dci', 'DCI'], ['aci', 'ACI'], ['dcw', 'DCW'], ['acw', 'ACW'], ['res', 'RES'], ['cap', 'CAP'], ['cont', 'CONT'], ['diode', 'DIODE'], ['hz', 'FREQ'], ['temp', 'SENSOR']];
// the function a shared key stands for: the variant measuring, else the one last used (a tap goes back to it)
const keyFn = k => k === 'res' ? (['2w', '4w'].includes(sim.fn) ? sim.fn : ui.fourWire ? '4w' : '2w')
  : k === 'hz' ? (['hz', 'per'].includes(sim.fn) ? sim.fn : ui.period ? 'per' : 'hz')
  : k === 'temp' && usens.cur != null ? 'usr' : k;
// (resistance's key reads RES whichever it measures - the card's 4W says which; the counter's is named for the one
// it stands for)
const keyName = (k, lab) => ({ hz: 'FREQ', per: 'PERIOD' })[keyFn(k)] || lab;
const isPower = fn => fn === 'dcw' || fn === 'acw';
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
    case 'dcw': return pair('W', dc); case 'acw': return pair('W', ac);
    case 'res': return letters('&#937;');
    // the C centred on its own, the degree sign hung to its left: centring "°C" as a block pushes the C off the middle
    // (the unit the settings choose: K has no degree sign)
    case 'temp': return ui.cfg.tunit === 'K' ? letters('K') : letters(`<span style="position:relative;display:inline-block">${ui.cfg.tunit === '\u00b0F' ? 'F' : 'C'}<span style="position:absolute;right:100%;margin-right:-2px">&#176;</span></span>`);
    case 'cap': return svg(28, st('M0 9 H10.6 M17.4 9 H28') + `<rect x="10.6" y="0" width="${IS}" height="${IH}" fill="currentColor"/><rect x="${17.4 - IS}" y="0" width="${IS}" height="${IH}" fill="currentColor"/>`);
    case 'diode': return svg(32, st('M0 9 H8 M22 9 H32') + `<path d="M8 0 L8 18 L21 9 Z" fill="currentColor"/><rect x="20.4" y="0" width="${IS}" height="${IH}" fill="currentColor"/>`);
    case 'cont': {   // a source and three waves, the outer one just touching the top and bottom
      const a = 35 * Math.PI / 180, rmax = (9 - IS / 2) / Math.sin(a), arc = r => { const x = 2.8 + r * Math.cos(a), y = r * Math.sin(a); return `M${x.toFixed(2)} ${(9 - y).toFixed(2)} A${r.toFixed(2)} ${r.toFixed(2)} 0 0 1 ${x.toFixed(2)} ${(9 + y).toFixed(2)}`; };
      return svg(Math.ceil(2.8 + rmax + IS / 2), `<circle cx="2.8" cy="9" r="2.8" fill="currentColor"/>` + st([rmax * 0.38, rmax * 0.69, rmax].map(arc).join(' ')));
    }
    // frequency and period's key: a square wave, one period marked under it
    case 'hz': return svg(30, st('M0 10.6 H3.5 V1.4 H15 V10.6 H26.5 V1.4 H30') + st('M3.5 13 V18 M26.5 13 V18 M3.5 15.5 H26.5', 2));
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
// allowed and taken, viewers, logging, the touch lock, a command waiting for its second tap, the power menu, warming up
const ui = { dd: 0, ttab: 'trend', second: 'acv', pane: null, seen: 0, update: true, clockSet: true, remoteCtl: true, viewers: 1, logging: false, touchlock: false, confirm: null, power: false,
  // a program over SCPI: the one connected (null: none), who has the meter (ctl: 'local' the panel, 'remote' the program,
  // 'lockout' the program with LOCAL locked out too), the display it switched off, the identify it asked for
  prog: null, ctl: 'local', dispOff: false, ident: false,
  msgs: [{ sev: 'info', text: 'Warm-up done: the specification holds', t: Date.now() - 172 * 60000, t0: Date.now() - 172 * 60000, n: 1, pane: 'accuracy' },
    { sev: 'info', text: 'USB stick inserted: KINGSTON, 14.2 GB free', t: Date.now() - 25 * 60000, t0: Date.now() - 25 * 60000, n: 1, pane: 'usb' }],
  lan: true, wifi: 2, usb: true, remote: false, warming: false, beeper: true, limitsoff: false,
  // the settings: the open section and the page under it (null: shut); what they hold beyond the above; the network
  // settings as they were last applied (a change waits for APPLY); the Wi-Fi networks in range
  set: null, kb: null,
  cfg: { filter: 'Auto', chop: true, cont: { v: 10, u: '\u03a9' }, lims: {}, sensor: 'Thermocouple K', font: 'DSEG7 Classic', span: '1 min', scale: 'Auto', dim: '5 min', opens: 'Trend',
    // the limit test's sound: on PASS, on FAIL, how long a verdict holds before it sounds (s), the notes' length
    limPass: 'Chime', limFail: 'Off', limSteady: 1, limLen: 'Medium',
    beepCont: true, beepDiode: true, click: false, mode: 'DHCP', ip: '192.0.2.10', mask: '255.255.255.0', gw: '192.0.2.1', dns: '192.0.2.1', ssh: true, hname: '',
    wifiOn: true, ssid: 'lab-net', psk: 'correct-horse', skew: 0, utc: '+02:00', ntp: 'pool.ntp.org', decimal: 'Point', columns: 'Comma', channel: 'Stable', atStart: true, boot: 'OpenDM858',
    scpi: true, lang: 'Keysight Truevolt', mdns: true, tunit: '\u00b0C', bar: true },
  // the Files page: the folder open (its names from the stick's root down) and the file whose page is open
  files: { path: [], sort: { by: 'name', desc: false }, target: null },
  applied: null,
  nets: [['lab-net', 3, 1], ['lab-guest', 3, 0], ['Workshop', 2, 1], ['printer-setup', 2, 0], ['Building-B', 1, 1], ['field-2G', 1, 1]] };
// what APPLY takes over, and whether something waits for it
const NETKEYS = ['mode', 'ip', 'mask', 'gw', 'dns', 'wifiOn', 'ssid', 'psk'];
const netNow = () => JSON.stringify(NETKEYS.map(k => ui.cfg[k]));
ui.applied = netNow();
// the meter's own time: the demo's clock, moved by what was typed on the Date & time page
const nowD = () => new Date(Date.now() + (ui.cfg.skew || 0));
// a value with an SI unit: its number in the base unit (v) and the unit it was typed in (u). The units a quantity is
// typed in, largest first; a unit's base and its factor
const SI = { p: 1e-12, n: 1e-9, '\u00b5': 1e-6, m: 1e-3, '': 1, k: 1e3, M: 1e6 };
const SI_UNITS = { V: ['V', 'mV', '\u00b5V'], A: ['A', 'mA', '\u00b5A'], '\u03a9': ['M\u03a9', 'k\u03a9', '\u03a9', 'm\u03a9'], F: ['mF', '\u00b5F', 'nF', 'pF'], Hz: ['MHz', 'kHz', 'Hz'], s: ['s', 'ms', '\u00b5s'], '\u00b0C': ['\u00b0C'], '\u00b0F': ['\u00b0F'], K: ['K'] };
const MINUS = String.fromCharCode(0x2212);
const siBase = u => Object.keys(SI_UNITS).find(b => u === b || (u.endsWith(b) && SI[u.slice(0, u.length - b.length)] !== undefined)) || u;
const siScale = u => SI[u.slice(0, u.length - siBase(u).length)] || 1;
const siNum = x => String(+(+x).toPrecision(6));
const siText = q => `${q.v < 0 ? MINUS : ''}${siNum(Math.abs(q.v) / siScale(q.u))} ${q.u}`;
// a number in the largest of the units that keeps it at 1 or more (0 in the plain unit) - as the firmware writes a
// value, whatever unit it was typed in (`keyboard::si_unit`)
const siUnit = (v, units) => v === 0 ? units.find(x => siScale(x) === 1) || units[0] : units.find(x => Math.abs(v) / siScale(x) >= 1) || units[units.length - 1];
const siAuto = (v, units) => { const u = siUnit(v, units); return `${v < 0 ? MINUS : ''}${siNum(Math.abs(v) / siScale(u))} ${u}`; };
// the limits a user typed, per function; the simulated meter's own otherwise
{ const own = sim.limits.bind(sim); sim.limits = () => { const o = ui.cfg.lims[sim.fn] || {}, b = own(); return { lo: o.lo ? o.lo.v : b.lo, hi: o.hi ? o.hi.v : b.hi }; }; }
const clock = (style = '') => v('clock', style);
// the curtain: how far it is open and where it is going (0 shut, CUR.full open down to the function keys)
const curtain = { h: 0, target: 0, drag: null };
const CUR = { full: GT.keysTop - GT.M };

// ---------------------------------------------------------------- remote control by a program
// While a program has the meter (REMOTE) the screen is for looking: what changes the measurement, or what the program
// sets, is drawn dim and answers a touch with a note (act 'locked'); the views, the curtain and reading the settings
// stay. RUN becomes LOCAL, which gives the meter back - unless the program locked it out too.
const progRemote = () => !!ui.prog && ui.ctl !== 'local';
const lockedAct = (act, free = false) => progRemote() && !free ? 'locked' : act;
const lockedCls = (cls, free = false) => progRemote() && !free ? (cls ? cls + ' ' : '') + 'locked' : cls;
// the sections whose settings stay free: how the screen looks, the stick's files, what the meter is
const FREE_SECS = ['display', 'usb', 'about'];

// ---------------------------------------------------------------- the function keys
// every symbol centred on one line, every name on one line under it, the same in every key
function keys(s) {
  const inner = GT.KH - 4, iy = (inner - (IH + 8 + 13)) / 2, ly = iy + IH + 8;
  const cells = FNS.map(([k, lab]) => B(lockedAct('fn:' + keyFn(k)), lockedCls(s.fn === keyFn(k) ? 'on' : ''), `height:${GT.KH}px;padding:0;position:relative`,
      `<span style="position:absolute;left:0;right:0;top:${iy}px;height:${IH}px;display:flex;align-items:center;justify-content:center">${keyIcon(k)}</span>`
      + `<span style="position:absolute;left:0;right:0;top:${ly}px;height:13px;line-height:13px;text-align:center;font-size:12px;font-weight:500;opacity:.85">${keyName(k, lab)}</span>`, keyName(k, lab))).join('');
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
  // the Sensor tab's thermistor parts
  if (ui.dd === 'thpart') return usTherList();
  const range = ui.dd === 'range', second = ui.dd === 'second';
  const x = second ? DD2.x : GT.railX(range ? 2 : 3), y = second ? DD2.y : GT.M + GT.RH + GT.GAP, w = second ? DD2.w : 2 * GT.RW + GT.RG;
  const rows = second ? [['second:off', 'Off', '', !ui.second], ['second:acv', 'AC volts', '', ui.second === 'acv']] : range
    // power's ranges are the amps', all of them on autorange
    ? [['setrange:auto', 'AUTO', sim.f().power ? '' : 'picks the range', s.auto], ...sim.f().ranges.map((r, i) => ['setrange:' + i,
      r[5] || `${fmtNum(r[0] * r[2])} ${r[1]}`, r[5] ? '' : `to ${fmtNum(1.2 * r[0] * r[2])} ${r[1]}`, !s.auto && sim.rangeIdx === i])]
    : RATES.map((r, i) => ['setrate:' + i, r.label.toUpperCase(), `${r.extra ? 5 : 4}&#189; digits &#183; ${r.per} /s`, sim.rate === i]);
  return `<div class="a" data-act="ui:dd:0" style="left:0;top:0;width:1024px;height:600px;z-index:34"></div>`
    // a panel behind the rows: the rows keep the button's left edge, the panel reaches 8 px around them
    + `<div class="a" style="box-sizing:border-box;left:${x - GT.GAP - 1}px;top:${y}px;width:${w + 2 * GT.GAP + 2}px;padding:${GT.GAP}px;z-index:35;display:flex;flex-direction:column;gap:${GT.GAP}px;background:var(--panel);border:1px solid var(--bl);border-radius:6px">`
    + rows.map(([a, t, d, on]) => B(a, on ? 'on' : '', `height:${GT.TH}px;justify-content:space-between;padding:0 12px;font-size:14px${second ? '' : ';letter-spacing:.04em'}`,
      `<span>${t}</span><span style="font-size:12px;opacity:.75;letter-spacing:0;font-weight:400">${d}</span>`)).join('') + '</div>';
}
// status glyphs: the files in icons/ (16 px, 1.6 px strokes), drawn through a mask so they take the palette's label colour.
// LAN and Wi-Fi at the left of the handle (both can be connected); the USB stick, a browser in control and a program in
// control (REMOTE) at the right - the program's blinks while it asks where the meter is (LXI identify). Those on show
// spread evenly over their side's room, from the buttons to the handle's pill: as far from the buttons as from the pill
// and from each other, on whole pixels. Warming up is shown at the uncertainty, which it affects.
// an icon file as a mask, so it takes a colour (the text's own by default)
const maskIcon = (file, px = 16, color = 'currentColor') => `<i style="display:block;flex:none;width:${px}px;height:${px}px;background:${color};-webkit-mask:url(icons/${file}.svg) center/${px}px ${px}px no-repeat;mask:url(icons/${file}.svg) center/${px}px ${px}px no-repeat"></i>`;
function statusGlyphs(side, room) {
  const g = (x, file, title, cls = '') => `<span role="img" aria-label="${title}"${cls ? ` class="${cls}"` : ''} style="position:absolute;left:${x}px;top:0;width:16px;height:16px;background:var(--label);-webkit-mask:url(icons/${file}.svg) center/16px 16px no-repeat;mask:url(icons/${file}.svg) center/16px 16px no-repeat"></span>`;
  const all = side === 'left'
    ? [[ui.lan, 'status-lan', 'LAN'], [ui.wifi != null, `status-wifi-${ui.wifi ?? 0}`, `Wi-Fi, signal ${ui.wifi ?? 0} of 3`]]
    : [[ui.usb, 'status-usb-storage', 'USB stick'], [ui.remote, 'status-remote', 'A browser in control'],
      [progRemote() || (!!ui.prog && ui.ident), 'status-program', 'A program in control', ui.ident ? 'idblink' : '']];
  const shown = all.filter(([on]) => on), gap = (room - 16 * shown.length) / (shown.length + 1);
  return shown.map(([, file, title, cls], i) => g(Math.round(gap + i * (16 + gap)), file, title, cls)).join('');
}
// The rail: RUN/HOLD, SINGLE, the range and the rate with their lists at the left; REL, MATH and the menu at the right
// end (the slot beside the handle stays empty: the limit test is a tab of the section), each 34 px tall and taking
// touches over 44 px (hit44: 4 px up to the screen's edge, 6 px down into the gap).
// Between them the curtain's handle with what is connected either side of it. One line each, in capitals: the range is
// AUTO or the range itself (the reading's unit and the bar's scale tell the range on AUTO), the rate by name (the digits
// show its resolution); a unit keeps its case.
function rail(s) {
  const menu = `<span style="display:flex;flex-direction:column;gap:4px">${burger()}</span>`;
  const dot = `<span class="dot" data-blink style="${s.run === 'run' ? '' : 'background:var(--hold)'}"></span>`;   // RUN's dot: held in the same orange
  // (while a program has the meter, RUN/HOLD is LOCAL - the program owns the trigger - and the buttons that change the
  // measurement are locked; the menu still opens the settings, to read them)
  const first = progRemote() ? [ui.ctl === 'lockout' ? 'lockedout' : 'local', 'LOCAL', ui.ctl === 'lockout' ? 'locked' : ''] : ['run', dot + s.runLabel.toUpperCase(), 'act'];
  const L = ([a, t, c]) => [lockedAct(a), t, lockedCls(c)];
  // each with its slot of the eight
  const items = [[0, first], [1, L(['single', 'SINGLE', ''])],
    // range and rate open a list under them (a caret says so); a function with one range keeps the plain button
    // (SENSOR's: the sensor it reads by; a tap opens the Sensor tab, where it is changed)
    [2, L(s.fn === 'temp' || s.fn === 'usr' ? ['tab:sensor', usLabel(), ui.ttab === 'sensor' ? 'act' : '']
      : s.fixedRange ? ['range', '&#8212;', ''] : ['dd:range', (s.auto ? 'AUTO' : s.range) + CARET, 'on'])],
    [3, L(['dd:rate', s.rate.toUpperCase() + CARET, ui.dd === 'rate' ? 'act' : ''])], [5, L(['rel', 'REL', s.rel ? 'on' : ''])], [6, L(['math', 'MATH', ''])], [7, ['menu', menu, '']]];
  // RUN's outline in its state's own colour, the same as its dot, and its fill lightly tinted the same (12 %): green
  // while running, orange while held (--hold: the palette's warning colour 40 % of the way to its red, a true orange
  // where the warning colour is amber)
  // LOCAL the same way in the warning colour: the message that a program has the meter is a warning, and the handle's
  // pill wears it
  const runEdge = act => { if (!['run', 'local', 'lockedout'].includes(act)) return ''; const c = act !== 'run' ? 'var(--warn)' : s.run === 'hold' ? 'var(--hold)' : 'var(--ok)'; return `;border-color:${c};background:color-mix(in srgb, ${c} 12%, var(--btn))`; };
  const btn = ([act, a, c], i) => B(act, (c ? c + ' ' : '') + 'hit44', `position:absolute;left:${GT.railX(i)}px;top:${GT.M}px;width:${GT.RW}px;height:${GT.RH}px;padding:0;flex-direction:column;gap:0;font-size:14px;letter-spacing:.04em${runEdge(act)}`,
    `<span style="display:flex;align-items:center;gap:6px;line-height:1.05">${a}</span>`, act === 'menu' ? 'Menu' : '');
  // (on whole pixels, as the firmware's: the glyphs' room each side then is too)
  const hx = Math.round(GT.railX(3) + GT.RW + GT.RG), hw = Math.round(GT.railX(4) - GT.RG) - hx, room = (hw - 32) / 2;
  return items.map(([i, it]) => btn(it, i)).join('')
    // the handle stays on the screen's centre line; the glyphs hang off its sides. Its pill takes the colour of what
    // waits in the messages; while touch is locked it is a padlock over the lock's shield, and a 2 s hold on it unlocks
    // (a bar under it fills meanwhile)
    + `<div class="a" data-pull title="Pull down" style="left:${hx}px;top:0;width:${hw}px;height:${GT.M + GT.RH}px;cursor:grab;touch-action:none${ui.touchlock ? ';z-index:39' : ''}">`
    + (ui.touchlock ? `<span style="position:absolute;left:50%;top:50%;margin:-10px 0 0 -9px;color:var(--text)">${maskIcon('tile-lock', 18)}</span><span data-lockbar style="position:absolute;left:50%;bottom:4px;margin-left:-16px;width:0;height:2px;border-radius:1px;background:var(--text)"></span>`
      : `<span style="position:absolute;left:50%;top:50%;width:32px;height:5px;margin:-2.5px 0 0 -16px;border-radius:3px;background:${curPill()}"></span>`)
    // each side's room: from the buttons to the pill (32 px on the centre line)
    + `<span style="position:absolute;left:0;top:50%;margin-top:-8px;width:${room}px;height:16px">${statusGlyphs('left', room)}</span>`
    + `<span style="position:absolute;right:0;top:50%;margin-top:-8px;width:${room}px;height:16px">${statusGlyphs('right', room)}</span></div>`;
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
const TABS = [['trend', 'Trend'], ['hist', 'Histogram'], ['stats', 'Statistics'], ['limits', 'Limits'], ['energy', 'Energy'], ['sensor', 'Sensor'], ['second', '2nd']];
function section(s, G) {
  // Energy only on the power functions: elsewhere its tab is gone and its view is the trend's
  // (and Sensor only while SENSOR measures: what it reads by, and its settings)
  const tabs = TABS.filter(([k]) => (k !== 'energy' || isPower(s.fn)) && (k !== 'sensor' || s.fn === 'temp' || s.fn === 'usr'));
  const view = tabs.some(t => t[0] === ui.ttab) ? ui.ttab : 'trend', ai = Math.max(0, tabs.findIndex(t => t[0] === view)), H = GT.RH, R = 8;
  const tabX = i => GT.keyL(0) + i * (GT.RW + GT.RG), ax = tabX(ai), py = G.y0 + H, out = [];
  // the panel (its top-left corner square under the first tab: the edge runs straight up into it), then the open tab
  out.push(`<div class="a" style="left:${G.x0}px;top:${py}px;width:${G.x1 - G.x0}px;height:${G.y1 - py}px;border-radius:${ai ? R : 0}px ${R}px ${R}px ${R}px;background:var(--bg)"></div>`
    + `<div class="a" style="left:${ax}px;top:${G.y0}px;width:${GT.RW}px;height:${H}px;border-radius:${R}px ${R}px 0 0;background:var(--bg)"></div>`);
  // a fillet: the square reaches 1 px under the tab so no seam shows; the circle's centre is the square's outer top corner
  const fillet = left => { const x = left ? ax - R : ax + GT.RW;
    return `<div class="a" style="left:${left ? x : x - 1}px;top:${py - R}px;width:${R + 1}px;height:${R}px;background:var(--bg)"></div>`
      + `<div class="a" style="left:${left ? x - R : x}px;top:${py - 2 * R}px;width:${2 * R}px;height:${2 * R}px;border-radius:${R}px;background:${G.ground}"></div>`; };
  out.push((ai ? fillet(true) : '') + fillet(false));
  // the 2nd's dot hangs after its word (the word stays centred): RUN's colours, green while measuring, orange on hold;
  // the limit test's while it judges, in the verdict's colour (live.js: limdot)
  const dotAt = 'position:absolute;left:100%;top:50%;width:8px;height:8px;margin:-4px 0 0 6px;border-radius:4px';
  const dot = k => k === 'second' && ui.second ? `<span style="${dotAt};background:${s.run === 'run' ? 'var(--ok)' : 'var(--hold)'}"></span>`
    : k === 'limits' ? `<span data-v="limdot" style="${dotAt};visibility:hidden"></span>` : '';
  out.push(tabs.map(([k, t], i) => `<button class="tabf${i === ai ? ' on' : ''}" data-act="tab:${k}" style="left:${tabX(i)}px;top:${G.y0}px;width:${GT.RW}px;height:${H}px"><span style="position:relative">${t}${dot(k)}</span></button>`).join(''));
  const cx = GT.railX(7);
  // CLEAR's face 8 px short of the row: as clear of the panel below as of the card above; the count on its middle. What
  // CLEAR resets, in words: the readings, or on the Limits tab the parts it judged
  const FH = H - GT.GAP;
  out.push(`<div class="a" style="right:${1024 - cx + 12}px;top:${G.y0}px;height:${FH}px;display:flex;align-items:center"><span class="dim" data-v="${view === 'limits' ? 'partsText' : 'readText'}" style="font-size:14px;font-variant-numeric:tabular-nums;white-space:nowrap"></span></div>`
    + B(lockedAct('clear'), lockedCls('hit44c'), `position:absolute;left:${cx}px;top:${G.y0}px;width:${GT.RW}px;height:${FH}px;padding:0;font-size:14px;letter-spacing:.04em`, 'CLEAR'));
  const A = { x0: G.x0 + G.pad, x1: G.x1 - G.pad }, y0 = py + G.pad + 7, y1 = G.y1 - G.pad - 20;
  if (view === 'trend' || view === 'hist') out.push(chart(s, y0, y1, { x: A.x0, right: A.x1, view }));
  else if (view === 'stats') out.push(statsGrid(s, A, y0, y1));
  else if (view === 'limits') out.push(limitsView(s, A, y0, y1));
  else if (view === 'energy') out.push(energyView(s, A, y0, y1));
  // (its five categories need the height: 8 px from the panel's top and foot)
  else if (view === 'sensor') out.push(usSensorView(A, py + GT.GAP, G.y1 - GT.GAP));
  else out.push(secondView(s, A, y0, y1));
  return out.join('');
}
// Roboto's baseline in a line box: half the leading, then the ascent (hhea 1900/2048 up, 500/2048 down); its cap height 1456/2048
const blo = (F, LH) => (LH - 1.1719 * F) / 2 + 0.9277 * F, CAPH = 0.7109;
// A cell of the section's grid: its name at the column's left (x), its value right-aligned 216 px in (the points of a
// column's values line up, nothing moves as they change), the unit hung after it; a hook for each that changes. `at`: a
// small line under the name, 16 px under its baseline.
function cell(x, base, { name = '', nameHook, hook, unit = '', unitHook, at }) {
  const F = 26, valR = 216;
  return `<div class="a dim" ${nameHook ? `data-v="${nameHook}" ` : ''}style="left:${x}px;top:${(base - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px;white-space:nowrap">${name}</div>`
    + (at ? `<div class="a dim" data-v="${at}" style="left:${x}px;top:${(base + 16 - blo(12, 14)).toFixed(1)}px;font-size:12px;line-height:14px;white-space:nowrap"></div>` : '')
    + `<span class="a" data-v="${hook}" style="right:${1024 - x - valR}px;top:${(base - blo(F, F)).toFixed(1)}px;font-size:${F}px;line-height:${F}px;color:var(--text);font-variant-numeric:tabular-nums;white-space:nowrap"></span>`
    + `<span class="a dim" ${unitHook ? `data-v="${unitHook}" ` : ''}style="left:${x + valR + 6}px;top:${(base - blo(14, 14)).toFixed(1)}px;font-size:14px;line-height:14px;white-space:nowrap">${unit}</span>`;
}
// The rows of the section's grid: the first row's digits start on the frame's top line, the last row stands on its
// bottom line, the middle one halfway - at every height the section has (the bar graph with or without its row of
// the limits' values, or off)
const gridRows = (y0, y1) => { const b0 = y0 + CAPH * 26; return [b0, (b0 + y1) / 2, y1]; };
// The statistics since the last Clear: three columns of three rows on a 320 px pitch, by what they tell. Column 1 where
// the readings are - max, average, min, top to bottom as on the trend's strip - with when the max and the min came
// under their names (the time since Clear, as the count over the tabs says it); column 2 how far they spread - peak to
// peak beside the max, the standard deviation beside the average it goes with; column 3 how they came - the drift a
// minute, the readings a second, and the readings left out (overloads) while there are any. The average and the
// deviation carry one place more than the readings; the readings' values are padded with a figure space for it, so
// a column's points line up.
function statsGrid(s, A, y0, y1) {
  const U = s.unit, b = gridRows(y0, y1), colX = c => A.x0 + c * 320;
  const cells = [[0, 0, { name: 'Max', hook: 'max', unit: U, at: 'maxAt' }], [0, 1, { name: 'Average', hook: 'avg', unit: U }],
    [0, 2, { name: 'Min', hook: 'min', unit: U, at: 'minAt' }], [1, 0, { name: 'Peak to peak', hook: 'pp', unit: U }],
    [1, 1, { name: 'Std deviation', hook: 'sdev', unit: U }], [2, 0, { name: 'Drift', hook: 'drift', unitHook: 'driftU' }],
    [2, 1, { name: 'Rate', hook: 'rate', unit: '/s' }], [2, 2, { nameHook: 'leftL', hook: 'left', unitHook: 'leftU' }]];
  return cells.map(([c, i, o]) => cell(colX(c), b[i], o)).join('');
}
// The limit test, in the statistics' grid.
// - At the left what it says and where. The verdict as a lamp, from the first row's digits' top to the second row's
//   baseline: PASS filled green and FAIL filled red once the verdict has held for the steady time (a part judged and
//   counted, the chime's moment), outlined in their colour while it settles; Off, or a dash while there is nothing to
//   judge, in a plain outline. On the third row's digits the window ruler: the limits' window in the track's colour
//   with a quarter of its width either side in the over-range's quieter grey, the limits as lines in their colour,
//   the reading's needle in the bar's fill colour (an arrow at the end when it is past the ruler), and the lowest and
//   highest parts judged since Clear as a line under the track. Between the two, why: how far inside the nearer
//   limit the reading is, or past the one it failed.
// - In the middle the parts it judged since Clear: passed with the passed share, failed low, failed high.
// - At the right the test and its limits, the settings' own rows, each centred on its row of digits.
// Its rows stand on the frame's foot while the bar graph is on, so the switch stays under the finger.
function limitsView(s, A, y0, y1) {
  // (its rows stand on the frame's foot, as far apart as on the shorter frame, while the bar graph is on: switching
  // the test on adds the bar's row of the limits' values and moves the section's top, and the view stays put)
  const pitch = ui.cfg.bar ? (135 - CAPH * 26) / 2 : (y1 - y0 - CAPH * 26) / 2;
  const b = [y1 - 2 * pitch, y1 - pitch, y1], mid = i => b[i] - CAPH * 26 / 2, W = 296;
  const lamp = `<div class="a lamp" data-v="lamp" style="left:${A.x0}px;top:${y0}px;width:${W}px;height:${(b[1] - y0).toFixed(1)}px"></div>`;
  const ruler = `<div class="a" data-ruler style="left:${A.x0}px;top:${Math.round(mid(2) - 6)}px;width:${W}px;height:12px">`
    + '<i class="rz"></i><i class="rz"></i><i class="rz"></i><i class="rmm"></i><i class="rlim"></i><i class="rlim"></i><i class="rneedle"></i>'
    + '<svg class="rpin" width="8" height="12" viewBox="0 0 8 12"><path d="M0.75 0.75 L7.25 6 L0.75 11.25 Z"/></svg></div>';
  // (its capitals centred between the lamp's foot and the needle's top)
  const whyBase = (b[1] + Math.round(mid(2) - 6) - 6) / 2 + CAPH * 14 / 2;
  const why = `<div class="a dim" data-v="limWhy" style="left:${A.x0}px;top:${(whyBase - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px;white-space:nowrap"></div>`;
  const x = A.x0 + 320, tally = [{ name: 'Passed', hook: 'pPass', unitHook: 'pShare' }, { name: 'Failed low', hook: 'pLow' }, { name: 'Failed high', hook: 'pHigh' }]
    .map((o, i) => cell(x, b[i], o)).join('');
  const rx = A.x0 + 640, rows = limitRows(false).slice(0, 3).map((r, i) =>
    `<div class="a" style="left:${rx}px;top:${(mid(i) - 28).toFixed(1)}px;width:${A.x1 - rx}px;height:56px;--ground:${PAL[app.pal].bg}">${rowHtml(r)}</div>`).join('');
  return lamp + ruler + why + tally + rows;
}
// The energy a power function has measured since its own reset: the Statistics view's grid - the energy, the charge
// and the time measured in column 1; the average power and current over that time and when it started in column 2;
// RESET in column 3, on the first row's line. The tab row's CLEAR is the readings' and leaves the energy alone.
// The time without a number (OL readings, which the sums leave out) in column 3's last row, while there was any.
function energyView(s, A, y0, y1) {
  const cols = [[['Energy', 'eE', 'eEU'], ['Charge', 'eQ', 'eQU'], ['Time', 'eT', '']],
    [['Average power', 'eP', 'ePU'], ['Average current', 'eI', 'eIU'], ['Since', 'eS', '']],
    [null, null, [null, 'eGap', '', 'eGapL']]];
  const pitch = 320, valR = 216, F = 26, b0 = y0 + CAPH * F, step = (y1 - b0) / 2;
  const grid = cols.map((rows, c) => rows.map((cell, i) => {
    if (!cell) return '';
    const [name, hook, uhook, nhook] = cell, x = A.x0 + c * pitch, base = b0 + i * step;
    return `<div class="a dim" ${nhook ? `data-v="${nhook}" ` : ''}style="left:${x}px;top:${(base - blo(14, 16)).toFixed(1)}px;font-size:14px;line-height:16px;white-space:nowrap">${name || ''}</div>`
      + `<span class="a" data-v="${hook}" style="right:${1024 - x - valR}px;top:${(base - blo(F, F)).toFixed(1)}px;font-size:${F}px;line-height:${F}px;color:var(--text);font-variant-numeric:tabular-nums;white-space:nowrap"></span>`
      + (uhook ? `<span class="a dim" data-v="${uhook}" style="left:${x + valR + 6}px;top:${(base - blo(14, 14)).toFixed(1)}px;font-size:14px;line-height:14px;white-space:nowrap"></span>` : '');
  }).join('')).join('');
  // RESET in column 3's first row, centred on the row's digits
  const rx = A.x0 + 2 * pitch, ry = b0 - CAPH * F / 2 - GT.TH / 2;
  return grid + B(lockedAct('energy:reset'), lockedCls('hit44c'), `position:absolute;left:${rx}px;top:${ry.toFixed(1)}px;width:${GT.RW}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, 'RESET');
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
  return B(lockedAct('dd:second'), lockedCls(ui.dd === 'second' ? 'act' : ''), `${at(A.x0, bw)};justify-content:space-between;padding:0 14px`, `${on ? 'AC volts' : 'Off'}${CARET}`)
    + (on ? B(lockedAct('swap'), lockedCls(''), `${at(A.x0 + bw + GT.GAP, GT.KW)};padding:0;letter-spacing:.04em`, 'SWAP')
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
    progRemote() && { key: 'prog', sev: 'warn', text: `A program at ${ui.prog.at} controls the meter`, sub: ui.ctl === 'lockout' ? `over ${ui.prog.via}; it has locked LOCAL out too` : `over ${ui.prog.via}; the panel is locked`,
      act: ui.ctl === 'lockout' ? '' : 'local', label: 'LOCAL', pane: 'network' },
    ui.remote && { key: 'remote', sev: 'warn', text: '192.0.2.50 controls the meter', sub: 'over the network', act: 'cur:takeback', label: 'TAKE BACK', pane: 'network' },
    !!ui.prog && ui.ident && { key: 'ident', sev: 'info', text: 'A program asks where this meter is', sub: 'LXI identify: the program\u2019s glyph on the rail blinks', act: 'cur:identoff', label: 'STOP' },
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
  const date = nowD().toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' }), inset = 14;
  const head = `<div class="a" style="left:${GT.M + inset}px;top:${GT.M}px;height:${GT.RH}px;display:flex;align-items:baseline;gap:12px">${clock('font-size:26px;line-height:34px;font-variant-numeric:tabular-nums')}<span class="dim" style="font-size:14px;font-weight:400">${date}</span></div>`;
  // the switches: a tap acts, the state is written on the tile; what is on is the rail's blue
  const remote = ui.remote ? '192.0.2.50 in control' : !ui.remoteCtl ? 'Blocked' : `Allowed, ${ui.viewers} viewer${ui.viewers === 1 ? '' : 's'}`;
  const sw = tile(0, R1, lockedAct('ui:beeper'), 'tile-beeper', 'Beeper', ui.beeper ? 'On' : 'Off', { on: ui.beeper, off: progRemote() })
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
    + tile(2, R4, 'cur:menu', 'tile-settings', 'All settings', SET_SECS.find(x => x[0] === (app.setLast || 'measure'))[1]);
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
// the programs connected over SCPI, as the settings and the Network pane say it
const progsText = () => !ui.prog ? 'None' : `1, ${ui.prog.at}${progRemote() ? ', in control' : ''}`;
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
        ['Remote page', `http://${ip}`], ['Viewers', ui.remote ? `${ui.viewers}, 192.0.2.50 in control` : String(ui.viewers)],
        ['VISA address', ui.cfg.scpi ? `TCPIP::${ip}::INSTR` : 'programs are blocked'], ['Programs', progsText()]])
      + `</div><div style="flex:none;width:148px">${QR.svg(`http://${ip}`, 148)}<div class="dim" style="margin-top:8px;font-size:12px;font-weight:400;line-height:16px;text-align:center">Scan to open the remote page</div></div></div>`
      + cmds(['cur:netset', 'SETTINGS'])
      : note('No network. Plug in a cable, or join a Wi-Fi network.') + cmds(['cur:netset', 'SETTINGS']),
    usb: () => ui.usb ? kv([['Name', 'KINGSTON'], ['Free', '14.2 GB of 16 GB'], ['Saved here', 'screenshots and logs, in OpenDM858']]) + cmds(['cur:files', 'FILES'], ['cur:eject', 'EJECT'])
      : note('No USB stick. Screenshots and logs are saved to one: put a stick in to take them.'),
    software: () => kv([['Running', 'OpenDM858 0.0.6'], ['Newest', ui.update ? '0.0.7, on offer' : 'up to date'], ['Channel', 'Stable']])
      + (ui.update ? cmds(['cur:whatsnew', 'WHAT&#8217;S NEW'], ['cur:install', 'DOWNLOAD']) : cmds(['cur:check', 'CHECK NOW'])),
    // a second tap within 3 s confirms: the button says so meanwhile
    power: () => kv([['Running', '', { hook: 'uptime2' }]]) + note('Shut down leaves the meter in standby; its power key starts it again.')
      + cmds(['cur:power:restart', ui.confirm === 'restart' ? 'CONFIRM RESTART' : 'RESTART', ui.confirm === 'restart' ? 'armed' : ''], ['cur:power:down', ui.confirm === 'down' ? 'CONFIRM SHUT DOWN' : 'SHUT DOWN', ui.confirm === 'down' ? 'armed' : '']),
  }[ui.pane];
  return `<div class="a" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;box-sizing:border-box;padding:16px;border-radius:8px;background:var(--bg);display:flex;flex-direction:column;gap:10px">${body ? body() : ''}</div>`;
}

// ---------------------------------------------------------------- the settings
// The whole screen: the meter keeps measuring (and beeping) under it. On the ground, like the rail: its name in the
// rail's row, with CLOSE where the menu button is (and BACK beside it on a page under a section). Two panes, as a
// tablet's settings have them: at the left the sections on three key columns, an icon and a name each, the open one on
// a card-coloured piece; at the right the open section's groups, each a card of its own under a small title, 8 px
// apart. A row is a button tall: a name (a dim line of explanation under it) at the card's left edge, and what it
// holds at its right edge. What can be touched has a body, what is only read is bare text:
//   a switch - a choice of a few, as buttons - a value picked from a list, a button with a caret (the list opens
//   under it, like the lists under the rail) - a value that is typed, a box in the ground's colour (it opens the
//   keyboard that suits it) - a page of its own (the Wi-Fi networks), a button with an arrow - a command, a button
//   in capitals - a fact, bare text.
// Changes to the network wait for APPLY in a bar at the pane's foot.
const SET_SECS = [['measure', 'Measurement', 'tile-accuracy'], ['cal', 'Calibration', 'set-calibration'], ['display', 'Display', 'set-display'], ['sound', 'Sound', 'tile-beeper'], ['network', 'Network', 'status-lan'],
  ['time', 'Date & time', 'set-clock'], ['usb', 'USB stick', 'status-usb-storage'], ['updates', 'Updates', 'tile-software'], ['system', 'System', 'set-system'], ['help', 'Help', 'set-help'], ['about', 'About', 'msg-info']];
// the pages under the sections, and the lists that open under a row's button (the key each sets in ui.cfg)
const SET_PAGES = { wired: 'Wired', wifi: 'Wi-Fi', remote: 'Remote access', programs: 'Programs', older: 'Older versions', hardware: 'Hardware', usens: 'User sensors' };
// Help: the connections of every function, in the calibration's categories - [page word, name, the posts it uses]
const HELP = [
  ['Volts', [['dcv', 'DC volts', 'HI and LO'], ['acv', 'AC volts', 'HI and LO'], ['freq', 'Frequency and period', 'HI and LO']]],
  ['Current', [['dci', 'DC current', 'A and LO, in the circuit'], ['aci', 'AC current', 'A and LO, in the circuit']]],
  ['Resistance and more', [['2w', 'Resistance, 2-wire', 'HI and LO'], ['4w', 'Resistance, 4-wire', 'HI, LO and both SENSE'],
    ['cont', 'Continuity', 'HI and LO'], ['cap', 'Capacitance', 'HI and LO'], ['diode', 'Diode', 'HI and LO']]],
  ['Temperature', [['tc', 'Thermocouple', 'HI and LO'], ['rtd', 'RTD or thermistor', 'HI and LO']]],
  ['Power', [['dcw', 'DC power', 'HI, LO and A'], ['dcws', 'DC power, volts at the load', 'HI, LO, A and SENSE LO'], ['acw', 'AC power', 'HI, LO and A']]]];
const helpTopic = w => HELP.flatMap(g => g[1]).find(t => t[0] === w);
// a topic's wiring: the drawing where the widget has its parts (power's supply and load it has not: steps alone)
function helpWiring(w) {
  const src = (name, plus, signed, steps) => ({ ...wSource(name, plus, W_LO, signed), steps });
  return {
    dcv: () => src('Source', W_HI, true, ['Red lead from the source’s + to HI', 'Black lead from its − to LO']),
    acv: () => src('Source', W_HI, false, ['One lead to HI, the other to LO', 'The reading is the RMS']),
    freq: () => src('Source', W_HI, false, ['One lead to HI, the other to LO', 'The period and the duty come with it']),
    '2w': () => ({ ...wAcross('resistor', 'Resistor'), steps: ['Nothing powered: the meter drives its own current', 'Its ends to HI and LO'] }),
    '4w': () => ({ ...wFourWire('Resistor'), steps: ['Its current ends to HI and LO', 'Its sense ends to SENSE HI and SENSE LO'] }),
    cont: () => ({ ...wAcross('resistor', 'Path'), steps: ['Nothing powered', 'Its ends to HI and LO: it beeps below the set resistance'] }),
    cap: () => ({ ...wAcross('capacitor', 'Capacitor'), steps: ['Discharged first', 'Its ends to HI and LO'] }),
    diode: () => ({ ...wAcross('diode', 'Diode'), steps: ['Anode to HI, cathode to LO', 'The reading is its forward voltage'] }),
    tc: () => src('Thermocouple', W_HI, true, ['Its + leg to HI, its − leg to LO', 'The cold junction is the meter’s own']),
    rtd: () => ({ ...wAcross('resistor', 'RTD or thermistor'), steps: ['Its ends to HI and LO', 'Read as ohms, then as a temperature'] }),
  }[w]();
}
// Help on current and on power, for someone who has never used the meter for them: the circuit with the meter in it
// (helpdraw.js: +V and GND, the meter's posts in its filled case, the leads' corners rounded), why,
// the short circuit the meter is across a source, the steps from switching off to the lead out of A, the limits and
// the fuse, the meter's own drop - the figures the DM858 data sheet's and docs/components/DCPower.md's.
// Current: the meter in either place - under the load or over it, the same current all along; `o` names the load
// (a sensor's point names its sensor) and adds a 4-20 mA sensor's loop.
function ampsHelp(fn, o = {}) {
  const ac = fn === 'aci', it = o.it || 'the load', rail = ac ? 'V~' : '+V';
  const lead = ['Move the red lead from HI to A. The black lead stays in LO.', 'Open the circuit anywhere along the path whose current you want: unplug a wire, or free one end of a part.'];
  const end = ['Switch off, take the leads away and close the circuit again.', 'Put the red lead back in HI. Left in A, the next volts measurement would short what it touches.'];
  return {
    figs: HD.helpFigs(fn, { load: o.load }),
    caps: [[`Between ${it} and GND`, ac ? 'All the current flows through the meter' : 'In at A, out at LO: the meter closes the gap'],
      [`Or between ${rail} and ${it}`, 'The same current flows all along: either place reads the same']],
    idea: 'A current has to flow through the meter to be read, so the meter goes into the circuit, not across it: open the circuit at one point and let the meter close the gap. '
      + `Along one path the same current flows everywhere, so either side of ${it} reads the same. This is called connecting it in series.`,
    warn: `In amps the meter is nearly a plain wire. Never put its leads across ${ac ? 'a socket, a transformer or a supply' : 'a battery, a supply or a socket'}: `
      + `that is a short circuit through the meter. The fuse blows, and ${ac ? 'mains' : 'a strong source'} can spark at the tips.`,
    steps: ac ? ['Switch the circuit off; on mains, at its breaker.', ...lead, 'Red lead to one end, black lead to the other: with AC the way round makes no difference.',
      'Switch on and read: the current’s RMS.', ...end]
      : ['Switch the circuit off.', ...lead, 'Red lead to the end on the +V side, black lead to the end on the GND side. The meter now closes the circuit.',
        'Switch on and read. A minus sign only means the leads are the other way round: nothing is harmed.', ...end],
    limits: [['Highest current', ac ? '10 A RMS' : '10 A'], [ac ? 'Above 7 A RMS' : 'Above 7 A', '30 s at a time', 'Then 30 s with no current, to cool'],
      ['Fuse', '10 A, 250 V, fast-blow', 'On the front panel; replace it with the same type only'], ['Reads 0 while current flows', 'Check the fuse']],
    drop: 'The meter itself drops a little voltage, most at the top of a range, so in a circuit of a few volts the current runs a little lower '
      + 'while it measures. A higher range drops less, for fewer digits: pick one on the range button. At the top of each range, by the data sheet:',
    drops: HELP_DROPS,
    without: `If a resistor of known value carries the current, read the volts across it in ${ac ? 'AC' : 'DC'} volts and divide by its resistance: `
      + (ac ? '2.3 V across 10 Ω is 230 mA.' : '0.47 V across 100 Ω is 4.7 mA.') + ' There is nothing to open, and no short circuit is possible.',
    loop: o.loop && !ac ? ['It sits in a loop with its supply, often 24 V, and sets the loop’s current: 4 mA at the bottom of its scale, 20 mA at the top. '
      + 'Open the loop at one of its wires and put the meter in the gap, as above.',
      'Some sensors have TEST terminals for this: the meter across them reads the loop’s current with the loop closed.',
      'Or keep the meter out of the loop: a 250 Ω resistor in it turns 4–20 mA into 1–5 V. Set Reads to DC volts and give the points in volts; the supply needs 5 V to spare.'] : null,
  };
}
// the meter's own drop at the top of each current range, by the data sheet
const HELP_DROPS = [['100 µA and 10 mA ranges', 'Under 0.05 V'], ['1 mA and 100 mA ranges', 'Under 0.5 V'], ['1 A range', 'Under 0.01 V'], ['10 A range', 'Under 0.1 V']];
// Power: one place only - LO is shared by the volts and the amps, so the meter goes between the load and GND, HI on
// the +V side (DC power at the load: HI and SENSE LO on the load's own ends). Power reads 40 V at most and is not
// for mains (docs/components/DCPower.md).
function powerHelp(fn) {
  const ac = fn === 'acw', sense = fn === 'dcws', rail = ac ? 'V~' : '+V', src = ac ? 'source' : 'supply';
  const end = ['Switch off, take the leads away and close the circuit again.', 'Take the lead out of A, so it is not taken for HI’s next time.'];
  return {
    figs: HD.helpFigs(fn),
    caps: [sense ? ['The volts at the load', 'HI and SENSE LO on the load’s own two ends: the meter’s own drop between A and LO stays out of the watts']
      : [`Between the load and GND, HI on ${rail}`, 'The amps through A and LO, the volts from HI to LO: LO is shared, so this is the one place']],
    idea: sense ? 'As DC power, with the volts read at the load itself. Between A and LO the meter drops a little voltage, and HI to LO would count it with the load’s: '
      + 'HI and SENSE LO on the load’s own ends read the volts across the load alone, so the watts are the load’s own.'
      : `Power is volts times amps, and the meter reads both at once: the current through A and LO, in the circuit as for ${ac ? 'AC' : 'DC'} current, and the volts from HI to LO. `
        + 'LO is shared by the two, so the meter goes between the load and GND, never on the other side' + (ac ? '. The watts are the mean of volts times amps from instant to instant: the power the load really takes.' : '.'),
    warn: `Between A and LO the meter is nearly a plain wire. Never put those two across ${ac ? 'the source' : 'a supply or a battery'}: that is a short circuit through the meter, `
      + 'and the fuse blows. The volts go on HI, never on A.',
    steps: [ac ? 'Check the source: 40 V at most and isolated from mains, such as a low-voltage transformer’s output. Power reads no more, and is not for mains.'
      : 'Check the supply: 40 V at most, a bench supply or a battery. Power reads no more, and is not for mains.',
      'Switch the circuit off.',
      sense ? 'Volts at the load take four leads: one in HI and one in A (red), one in LO and one in SENSE LO (black).' : 'Power takes three leads: one in HI and one in A (red), one in LO (black).',
      'Open the circuit between the load and GND: unplug a wire, or free the load’s GND end.',
      'A to the load’s free end, LO to the GND side. The meter now closes the circuit.',
      sense ? 'HI to the load’s +V end, SENSE LO to its GND end: on the load’s own terminals.' : `HI to the ${rail} side, where the load’s other end is.`,
      sense ? 'Switch on, and tap SENSE in the reading card: lit, it reads the volts at the load.'
        : ac ? 'Switch on and read: the watts, with the volts, the amps, the apparent power and the power factor.' : 'Switch on and read: the watts, with the volts and the amps beside them.',
      ...end],
    limits: [['Volts on HI', 'Up to 40 V', 'Past it the reading is OL'], ['Highest current', ac ? '10 A RMS' : '10 A'],
      [ac ? 'Above 7 A RMS' : 'Above 7 A', '30 s at a time', 'Then 30 s with no current, to cool'],
      ['Fuse', '10 A, 250 V, fast-blow', 'On the front panel; replace it with the same type only'], ['Amps read 0 while current flows', 'Check the fuse']],
    drop: sense ? 'This is what SENSE leaves out: the meter’s own drop between A and LO, at the top of each range by the data sheet:'
      : 'Between A and LO the meter drops a little voltage itself, most at the top of a range, and HI to LO reads it with the load’s volts: the watts then hold the meter’s own share, '
        + 'a few percent at low volts. ' + (ac ? 'AC power cannot read the volts at the load: the converter SENSE uses cannot follow AC. '
        : 'SENSE in the reading card leaves it out: see DC power, volts at the load. ') + 'At the top of each range, by the data sheet:',
    drops: HELP_DROPS,
  };
}
// the drawings - two side by side over their captions, or one with its caption beside it - and the idea under them
function helpPairHtml(h) {
  const fig = (svg, [t, n]) => `<figure class="hfig">${svg}<figcaption class="hcap"><b>${t}</b>${n}</figcaption></figure>`;
  return `<div class="hpair${h.figs.length === 1 ? ' hone' : ''}">${h.figs.map((svg, i) => fig(svg, h.caps[i])).join('')}</div><p class="hidea">${h.idea}</p>`;
}
// Help's page on it: the drawings' card, the warning, then a card each - the steps, the limits, the drop, the way round
function helpRows(h) {
  const fact = ([name, value, note]) => ({ t: 'fact', name, value, ...(note ? { note } : {}) });
  return [{ t: 'wpair', h }, { t: 'note', sev: 'warn', text: h.warn, tall: true },
    { g: 'Step by step' }, { t: 'steps', items: h.steps },
    { g: 'Limits and the fuse' }, ...h.limits.map(fact),
    { g: 'The meter’s own drop' }, { t: 'prose', text: h.drop }, ...h.drops.map(fact),
    ...(h.without ? [{ g: 'Without opening the circuit' }, { t: 'prose', text: h.without }] : [])];
}
const HELP_PAGES = { dci: ampsHelp, aci: ampsHelp, dcw: powerHelp, dcws: powerHelp, acw: powerHelp };
// the same in a popup's Help: the drawings over the text, all of it scrolling; a 4-20 mA sensor's loop after the steps
function ampsPopHtml(fn, o) {
  const h = ampsHelp(fn, o), facts = l => `<div class="hfacts">${l.map(([n, v, note]) => `<span>${n}</span><span>${v}${note ? `<i>${note}</i>` : ''}</span>`).join('')}</div>`;
  return helpPairHtml(h) + `<div class="hwarn">${maskIcon('msg-warn', 16, 'var(--warn)')}<span>${h.warn}</span></div>`
    + `<div class="cph">Step by step</div><ol class="hsteps">${h.steps.map((t, i) => `<li><span class="hn">${i + 1}</span><span>${t}</span></li>`).join('')}</ol>`
    + (h.loop ? `<div class="cph">A 4–20 mA sensor</div>${h.loop.map(t => `<p>${t}</p>`).join('')}` : '')
    + `<div class="cph">Limits and the fuse</div>${facts(h.limits)}`
    + `<div class="cph">The meter’s own drop</div><p>${h.drop}</p>${facts(h.drops)}`
    + `<div class="cph">Without opening the circuit</div><p>${h.without}</p>`;
}
// the breadcrumb: the section, then every page on the way down to the open one, each [its name, the act that opens it]
// - a calibration range under its function (resistance's with 2-wire or 4-wire), the guided step under its range, a
// folder of the stick under the folders it is in
function crumbs(secName, page) {
  const top = [secName, 'set:crumb:'], cat = fn => CAL_CATS.find(c => c[2].includes(fn));
  const range = (fn, r) => `${fn === '2w' ? '2-wire ' : fn === '4w' ? '4-wire ' : ''}${cal.label(fn, r)}`;
  const m = /^(cal|calstep)-([^-]+)-(\d+)$/.exec(page), fc = /^calf-(.+)$/.exec(page);
  if (fc) return [top, [CAL_CATS.find(c => c[0] === fc[1])[1], '']];
  if (m) { const [, kind, fn, r] = m, c = cat(fn), list = [top, [c[1], `set:crumb:calf-${c[0]}`], [range(fn, +r), `set:crumb:cal-${fn}-${r}`]];
    return kind === 'calstep' ? [...list, ['A point', '']] : list; }
  if (page === 'files') {
    const path = ui.files.path, list = [top, ['Files', 'set:crumb:files|0'], ...path.map((f, i) => [f, `set:crumb:files|${i + 1}`])];
    // (a long way down: the folders between Files and the last two fold into one "…", which opens the one above them)
    return list.reduce((n, c) => n + c[0].length + 3, 0) > 62 && list.length > 4 ? [top, list[1], ['\u2026', list[list.length - 3][1]], ...list.slice(-2)] : list;
  }
  if (usPageId(page) != null) return [top, ['User sensors', 'set:crumb:usens'], [pageName(page), '']];
  return [top, [pageName(page), '']];
}
// a page's name: the fixed ones, a range's calibration (cal-<function>-<range>), the guided step on it (calstep-...)
function pageName(page) {
  if (page === 'files') return ui.files.path.length ? ui.files.path[ui.files.path.length - 1] : 'Files';
  const fc = /^calf-(.+)$/.exec(page || '');
  if (fc) return CAL_CATS.find(c => c[0] === fc[1])[1];
  if (page === 'calfreq') return 'Frequency';
  const ht = /^help-(.+)$/.exec(page || '');
  if (ht) return helpTopic(ht[1])[1];
  if (page === 'calpower') return 'Power';
  if (usPageId(page) != null) return (usens.get(usPageId(page)) || { name: 'A sensor' }).name;
  const m = /^(cal|calstep)-([^-]+)-(\d+)$/.exec(page);
  if (!m) return SET_PAGES[page];
  const t = `${FUNCS[m[2]].long}, ${cal.label(m[2], +m[3])}`;
  return m[1] === 'calstep' ? `${t}: a point` : t;
}
const SET_MENUS = {
  filter: [['Auto', 'by the reading rate'], ['None', 'every reading as measured'], ['Moving 10', 'the mean of the last 10'], ['Moving 50', 'the mean of the last 50'], ['Repeating 10', 'one reading from every 10']],
  sensor: ['B', 'E', 'J', 'K', 'N', 'R', 'S', 'T'].map(t => ['Thermocouple ' + t, '']),
  font: [['DSEG7 Classic', 'seven segments'], ['Roboto', 'plain digits']],
  span: ['10 s', '30 s', '1 min', '5 min', '10 min', '30 min', '1 h', '4 h'].map(t => [t, '']),
  lang: [['Keysight Truevolt', 'the 34460A, 34461A, 34465A and 34470A'], ['HP 34401A', 'the classic meter']],
};
// what a typed value is typed with (kbSpec): 'si' a number with its unit's prefix, 'num' digits and a point (an
// address), 'mask' digits into a pattern (a date, a time), 'text' the letters
function kbSpec(key) {
  const c = ui.cfg, r = sim.r(), base = siBase(r[1]);
  const calSpec = calKb(key); if (calSpec) return calSpec;
  const usSpec = usKb(key); if (usSpec) return usSpec;
  switch (key) {
    case 'cont': { const units = ['k\u03a9', '\u03a9', 'm\u03a9'];
      return { kind: 'si', name: 'Beeps below', units, min: 0, max: 1000, hint: `${siAuto(0, units)} to ${siAuto(1000, units)}`, cur: c.cont, set: q => { c.cont = q; } }; }
    case 'limlo': case 'limhi': { const w = key === 'limlo' ? 'lo' : 'hi', neg = ['dcv', 'dci', 'dcw', 'temp'].includes(sim.fn) || sim.rel, top = 1.2 * Math.max(...sim.f().ranges.map(x => x[0]));
      const units = SI_UNITS[base] || [r[1]];
      const cur = (c.lims[sim.fn] || {})[w] || { v: sim.limits()[w], u: siUnit(sim.limits()[w], units) };
      return { kind: 'si', name: `${w === 'lo' ? 'Low' : 'High'} limit, ${sim.f().long}`, units, min: neg ? -top : 0, max: top, neg, hint: `${siAuto(neg ? -top : 0, units)} to ${siAuto(top, units)}`, cur,
        set: q => { (c.lims[sim.fn] = c.lims[sim.fn] || {})[w] = q; } }; }
    // how long a verdict holds before the limit test sounds: a preset, or this
    case 'limsteady': { const units = ['s', 'ms'];
      return { kind: 'si', name: 'Steady for', units, min: 0.1, max: 10, hint: `${siAuto(0.1, units)} to ${siAuto(10, units)}`, cur: { v: c.limSteady, u: siUnit(c.limSteady, units) },
        set: q => { c.limSteady = +q.v.toPrecision(3); } }; }
    case 'ip': case 'mask': case 'gw': case 'dns': return { kind: 'num', name: { ip: 'Address', mask: 'Subnet mask', gw: 'Gateway', dns: 'DNS server' }[key], hint: 'four numbers from 0 to 255', cur: c[key],
      ok: t => /^\d{1,3}(\.\d{1,3}){3}$/.test(t) && t.split('.').every(n => +n <= 255), set: t => { c[key] = t; } };
    case 'date': { const d = nowD(), p2 = n => String(n).padStart(2, '0');
      return { kind: 'mask', name: 'Date', mask: '____-__-__', hint: 'year, month, day', cur: ui.clockSet ? `${d.getFullYear()}${p2(d.getMonth() + 1)}${p2(d.getDate())}` : '',
        ok: t => { const y = +t.slice(0, 4), m = +t.slice(4, 6), dd = +t.slice(6, 8), x = new Date(y, m - 1, dd); return y >= 2024 && x.getMonth() === m - 1 && x.getDate() === dd; },
        set: t => { const n = nowD(), x = new Date(+t.slice(0, 4), +t.slice(4, 6) - 1, +t.slice(6, 8), n.getHours(), n.getMinutes(), n.getSeconds()); c.skew = x.getTime() - Date.now(); ui.clockSet = true; } }; }
    case 'time': { const d = nowD(), p2 = n => String(n).padStart(2, '0');
      return { kind: 'mask', name: 'Time', mask: '__:__', hint: 'hours and minutes, 24-hour clock', cur: ui.clockSet ? p2(d.getHours()) + p2(d.getMinutes()) : '',
        ok: t => +t.slice(0, 2) < 24 && +t.slice(2, 4) < 60,
        set: t => { const n = nowD(), x = new Date(n.getFullYear(), n.getMonth(), n.getDate(), +t.slice(0, 2), +t.slice(2, 4), 0); c.skew = x.getTime() - Date.now(); ui.clockSet = true; } }; }
    case 'utc': return { kind: 'mask', name: 'Offset from UTC', mask: '__:__', sign: true, hint: 'hours and minutes ahead of UTC (+) or behind it (\u2212)', cur: c.utc.replace(/[^0-9]/g, ''), neg: c.utc[0] !== '+',
      ok: t => +t.slice(0, 2) <= 14 && +t.slice(2, 4) < 60, set: (t, neg) => { c.utc = `${neg ? '\u2212' : '+'}${t.slice(0, 2)}:${t.slice(2, 4)}`; } };
    case 'ssid': return { kind: 'text', name: 'Network name', cur: '', ok: t => t.length > 0 && t.length <= 32, hint: 'up to 32 characters', set: t => { c.ssid = t; c.wifiOn = true; } };
    case 'psk': return { kind: 'text', name: 'Wi-Fi password', cur: c.psk, ok: t => t.length === 0 || (t.length >= 8 && t.length <= 63), hint: '8 to 63 characters; none for an open network', set: t => { c.psk = t; } };
    case 'ntp': return { kind: 'text', name: 'Time server', cur: c.ntp, ok: t => t.length > 0, hint: 'a name or an address', set: t => { c.ntp = t; } };
    // a file's or a folder's new name: not empty, no slash, not one its folder has already
    case 'fname': { const parent = stickDir(), was = ui.files.target, e = parent && parent.kids.find(k => k.name === was);
      return { kind: 'text', name: e && e.dir ? 'Folder name' : 'File name', cur: was || '', hint: 'not one its folder has already; no slash',
        ok: t => t.trim().length > 0 && !t.includes('/') && (t === was || !parent.kids.some(k => k.name === t)),
        set: t => { e.name = t; toast(`Renamed: ${t}`); } }; }
    // the meter's name on the network: a host name's letters, digits and hyphens; none gives it its own back
    case 'hname': return { kind: 'text', name: 'Name on the network', cur: c.hname, hint: 'letters, digits and -, up to 63; none for its own',
      ok: t => t === '' || (/^[A-Za-z0-9-]{1,63}$/.test(t) && !/^-|-$/.test(t)), set: t => { c.hname = t; } };
  }
  return null;
}
// ---------------------------------------------------------------- the stick's files
// The USB stick the demo has in: folders and files with their sizes and times. The Files page walks the whole stick: a
// folder's own folders first by name, then its files newest first; a file opens a page of its own with what it is and
// what can be done to it - RENAME, DELETE (a second tap within 3 s does it), and INSTALL for an update file.
const DAY = 86400000;
// (a file named by its time, as screenshots and logs are, changed then)
const stickFile = (name, size, ago) => { const m = /^(\d{4})-(\d{2})-(\d{2})_(\d{2})(\d{2})(\d{2})/.exec(name);
  return { name, size, t: m ? new Date(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6]).getTime() : Date.now() - ago }; };
const STICK = { name: 'KINGSTON', dir: true, kids: [
  { name: 'OpenDM858', dir: true, kids: [
    { name: 'screenshots', dir: true, kids: [stickFile('2026-12-15_140502.png', 41210, 25 * 60000), stickFile('2026-12-15_093511.png', 39874, 5 * 3600000), stickFile('2026-12-12_171203.png', 40566, 3 * DAY)] },
    { name: 'logs', dir: true, kids: [stickFile('2026-12-15_101500.csv', 2412233, 4 * 3600000), stickFile('2026-12-14_160000.csv', 845120, DAY + 3600000)] },
    { name: 'calibration', dir: true, kids: [stickFile('calibration-1A2B3C4D.csv', 6143, 2 * DAY)] }] },
  stickFile('OpenDM858Update-0.0.8.GEL', 9876543, 2 * 3600000),
  { name: 'photos', dir: true, kids: [stickFile('bench.jpg', 2310442, 9 * DAY), stickFile('probe.jpg', 1844102, 9 * DAY)] },
  stickFile('notes.txt', 1204, 30 * DAY)] };
// the folder at `path` (names from the root), and the entry `name` in it
const stickDir = (path = ui.files.path) => path.reduce((d, n) => (d && d.kids.find(k => k.dir && k.name === n)) || null, STICK);
const stickEntry = name => (stickDir() || STICK).kids.find(k => k.name === name);
const sizeText = b => b < 1e3 ? `${b} bytes` : b < 1e6 ? `${(b / 1e3).toFixed(1)} kB` : b < 1e9 ? `${(b / 1e6).toFixed(1)} MB` : `${(b / 1e9).toFixed(2)} GB`;
// a time as a person says it: today at 14:05, yesterday at 09:30, 12 December at 17:12
// a date as every screen says it: 21 Dec, 15:29 - the year only when it is not this one, the time only where it matters,
// the weekday in front where the date itself is the subject (Date & time)
const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
function dayText(t, { time = true, weekday = false } = {}) {
  const d = new Date(t), p2 = n => String(n).padStart(2, '0'), year = d.getFullYear() !== nowD().getFullYear() ? ' ' + d.getFullYear() : '';
  return `${weekday ? d.toLocaleDateString('en-GB', { weekday: 'long' }) + ', ' : ''}${d.getDate()} ${MON[d.getMonth()]}${year}${time ? `, ${p2(d.getHours())}:${p2(d.getMinutes())}` : ''}`;
}
const whenText = t => dayText(t);
const countText = n => `${n} item${n === 1 ? '' : 's'}`;
// an update file: the meter installs it (its name tells, as the firmware's update_file_kind does)
const isUpdate = n => /\.(gel|tar\.gz)$/i.test(n) && !/backup|stock-loader|^dm858-/i.test(n);
// what a folder holds, all the way down (its DELETE says so)
const deepCount = d => d.kids.reduce((n, k) => n + 1 + (k.dir ? deepCount(k) : 0), 0);

// the rows of a page. g: a group's title (a card of its own follows). Kinds: sw (a switch), seg (a choice), val (a
// value: picked from a list under its button, typed on a keyboard, or on a page of its own), door (opens a page),
// fact, cmd (a command), slider (brightness), note (a report), pick (a list's choice). later: the firmware does not
// have it yet (the page's panel can mark these)
// While a program has the meter the settings are read, not changed (but how the screen looks, the stick, and what the
// meter is): every row that does something is dim and answers a touch with the note, under a report that says why.
function setRows(sec, page) {
  const rows = setRowsAll(sec, page);
  if (!progRemote() || FREE_SECS.includes(sec)) return rows;
  // (a row that only leads to a page of its own stays: the page's rows are locked in their turn)
  const lock = r => !r || r.g !== undefined || ['fact', 'note', 'slider'].includes(r.t) || /^set:(goto|page):/.test(r.act || '') ? r : { ...r, off: true, locked: true, act: 'locked' };
  return [{ t: 'note', sev: 'info', text: 'A program controls the meter: these settings can be read, not changed. LOCAL gives it back.' }, ...rows.map(lock)];
}
function setRowsAll(sec, page) {
  const c = ui.cfg;
  const sw = (name, key, o = {}) => ({ t: 'sw', name, on: o.on ?? !!c[key], act: o.act || 'set:tog:' + key, ...o });
  const seg = (name, key, opts, o = {}) => ({ t: 'seg', name, key, opts, at: c[key], ...o });
  const menu = (name, key, value, o = {}) => ({ t: 'val', kind: 'menu', name, key, value, act: 'set:menu:' + key, ...o });
  const typed = (name, key, value, o = {}) => ({ t: 'val', kind: 'kb', name, key, value, act: 'set:kb:' + key, ...o });
  const fact = (name, value, o = {}) => ({ t: 'fact', name, value, ...o });
  const cmd = (name, label, act, o = {}) => ({ t: 'cmd', name, label, act, ...o });
  // a door: it opens a page that has no value of its own to show here
  const door = (name, label, act, o = {}) => ({ t: 'door', name, label, act, ...o });
  // a link: a tile that opens a page - its name, a dim word on what is there, its state at the right, a chevron
  const link = (name, note, value, act, o = {}) => ({ t: 'link', name, note, value, act, ...o });
  if (sec === 'cal') return calRows(page, { sw, typed, fact, cmd });
  if (page === 'usens' || usPageId(page) != null) return usRows(page, { typed, menu, fact, cmd, link });
  // (the address in use is the one last applied, not the one being typed)
  const ip = ui.lan ? JSON.parse(ui.applied)[1] : ui.wifi != null ? '192.0.2.11' : null, dhcp = c.mode === 'DHCP';
  if (page === 'wired') return [seg('Addressing', 'mode', ['DHCP', 'Static']),
    ...(dhcp && !ui.lan ? [{ t: 'note', sev: 'info', text: 'No cable: the meter asks for an address once one is plugged in' }]
      : ['Address', 'ip', 'Subnet mask', 'mask', 'Gateway', 'gw', 'DNS server', 'dns'].reduce((o, x, i, all) => i % 2 ? o : [...o,
        dhcp ? fact(x, c[all[i + 1]]) : typed(x, all[i + 1], c[all[i + 1]])], [])),
    { g: '' }, fact('Cable', ui.lan ? 'In the meter’s socket' : 'Not plugged in'), fact('MAC address', '00:00:5E:00:53:10')];
  if (page === 'wifi') { const joined = c.wifiOn && c.ssid && ui.wifi != null && ui.applied === netNow();
    return [sw('Wi-Fi', 'wifiOn', { note: c.wifiOn ? 'Through a USB Wi-Fi stick' : 'Off: the stick is not used' }),
      ...(c.wifiOn ? [{ g: `${ui.nets.length} networks in range` },
        ...ui.nets.map(([name, sig, lock]) => ({ t: 'pick', name, on: c.ssid === name, act: 'set:pick:ssid:' + name, sig, lock, value: c.ssid === name ? (joined ? 'Joined' : 'Chosen') : '' })),
        { g: '' }, cmd('Look again', 'SCAN', 'set:cmd:rescan'), typed('Another network', 'ssid', '', { hint: 'type its name', wide: 1 }),
        ...(c.ssid ? [{ g: c.ssid }, typed('Password', 'psk', c.psk ? '\u2022'.repeat(Math.min(c.psk.length, 12)) : '', { hint: 'none' }),
          ...(joined ? [fact('Address', '192.0.2.11'), fact('Signal', `${ui.wifi} of 3`)] : [fact('State', 'Not joined')]),
          cmd('Forget this network', ui.confirm === 'forget' ? 'TAP AGAIN' : 'FORGET', 'set:arm:forget', { armed: ui.confirm === 'forget' })] : [])] : [])]; }
  if (page === 'remote') return [sw('Remote control', '', { on: ui.remoteCtl, act: 'set:tog:remote', note: 'A browser may work the meter; watching is always allowed' }),
    sw('SSH', 'ssh'), fact('Viewers', ui.remote ? `${ui.viewers}, 192.0.2.50 in control` : ui.viewers ? String(ui.viewers) : 'None'),
    typed('Name on the network', 'hname', c.hname, { hint: 'DM858-DEMO0001', note: 'What routers and browsers call it; blank: its model and serial number' })];
  if (page === 'programs') return [sw('Remote programs', 'scpi', { note: 'VISA tools may control the meter: SCPI over VXI-11 and port 5025' }),
    ...(c.scpi ? [menu('Commands', 'lang', c.lang),
      fact('VISA address', ip ? `TCPIP::${ip}::INSTR` : 'No network'), fact('Socket', ip ? `TCPIP::${ip}::5025::SOCKET` : 'No network'),
      fact('Connected', progsText())] : []),
    sw('Announce by name', 'mdns', { note: `VISA tools and browsers find it as \u201c${c.hname || 'OpenDM858 DM858 DEMO0001'}\u201d (mDNS)` })];
  const ht = /^help-(.+)$/.exec(page || '');
  if (ht) return HELP_PAGES[ht[1]] ? helpRows(HELP_PAGES[ht[1]](ht[1])) : [{ t: 'wiring', w: helpWiring(ht[1]) }];
  if (page === 'files') {
    const d = stickDir(); if (!d) return [{ t: 'note', sev: 'info', text: 'No USB stick. Put one in to see its files.' }];
    return [{ g: `${countText(d.kids.length)}, 14.2 GB free` }, { t: 'files', d }];
  }
  if (page === 'older') return OLDER.map((u, i) => link(`Version ${u.v}`, `released ${dayText(u.at, { time: false })}`, u.size, `set:older:${i}`));
  if (page === 'hardware') return [fact('Processor', '12 % of 4 cores'), fact('Processor temperature', '48 \u00b0C'), fact('Memory', '61 MB of 245 MB in use'), fact('Storage', '212 MB of 3.4 GB in use'),
    fact('Running', '', { hook: 'uptime2' }), fact('Inside', ui.warming ? '36.8 \u00b0C, rising 0.4 \u00b0C a minute' : '41.3 \u00b0C, steady'), fact('Counter clock', '24 MHz, +1.2 ppm')];
  const lim = w => siText(kbSpec(w).cur), d = nowD(), p2 = n => String(n).padStart(2, '0');
  switch (sec) {
    case 'measure': return [{ g: 'Reading' },
      menu('Filter', 'filter', c.filter, { note: 'Smooths the reading' }),
      { g: 'Continuity' },
      typed('Beeps below', 'cont', siText(c.cont)),
      { g: 'Limit test' },
      ...limitRows(true),
      { g: 'Temperature' },
      // (the Sensor tab's settings, kept in step: what SENSOR reads by, then the rows it takes)
      menu('Sensor type', 'senstype', usLabel()),
      seg('Unit', 'tunit', ['\u00b0C', '\u00b0F', 'K']),
      ...usTypeRows({ menu, typed, seg, link }),
      { g: '' },
      link('User sensors', 'curves of your own, to any unit', usCount(usens.list.length), 'set:page:usens'),
      link('2nd measurement', 'a second function on its own tab', ui.second ? 'AC volts' : 'Off', 'set:goto:second'),
      // what only an expert changes, last
      { g: 'Advanced' },
      sw('AD1 chop', 'chop', { note: 'The converter cancels its own offset' })];
    case 'display': return [{ g: 'Screen' },
      { t: 'slider', name: 'Brightness' },
      seg('Dim when idle', 'dim', ['Off', '1 min', '5 min', '15 min'], { note: 'The first touch or key brings it back' }),
      menu('Theme', 'theme', PAL[app.pal].name),
      menu('Value font', 'font', c.font),
      sw('Bar graph', 'bar', { note: c.bar ? 'Under the reading, with the limits on it' : 'Off: the trend takes its room' }),
      { g: 'Trend' },
      menu('Span', 'span', c.span),
      seg('Scale', 'scale', ['Auto', 'Range', 'Hold', 'Manual']),
      { g: 'Start' },
      seg('Opens on', 'opens', ['Trend', 'Histogram', 'Statistics'], { later: 1 })];
    case 'sound': return [
      sw('Beeper', '', { on: ui.beeper, act: 'set:tog:beeper', note: ui.beeper ? 'Continuity, the diode and the limit test' : 'Off: nothing below sounds' }),
      seg('Tone', 'tone', ['1 kHz', '2 kHz', '3 kHz', '4 kHz'], { at: c.tone || '2 kHz', off: !ui.beeper, note: '2 kHz is the stock’s' }),
      { g: 'Limit test' },
      ...limitSoundRows(true),
      { g: 'Beeps on' },
      sw('Continuity', 'beepCont', { later: 1, off: !ui.beeper }), sw('Diode', 'beepDiode', { later: 1, off: !ui.beeper }),
      { g: 'Touch' },
      sw('Touch click', 'click', { later: 1, off: !ui.beeper })];
    // the section: a tile for each way in, its state on it; the rows behind each on a page of its own
    case 'network': return [!ip && { t: 'note', sev: 'warn', text: 'Not connected: plug in a cable, or join a Wi-Fi network' },
      { g: '' },
      link('Wired', 'the meter’s socket', ui.lan ? `${ip}, ${c.mode}` : 'No cable', 'set:page:wired'),
      link('Wi-Fi', 'a USB Wi-Fi stick', !c.wifiOn ? 'Off' : ui.wifi != null && c.ssid ? `${c.ssid}, signal ${ui.wifi} of 3` : c.ssid ? `${c.ssid}, not joined` : 'On, no network chosen', 'set:page:wifi'),
      link('Remote access', 'a browser, SSH', `${ui.remoteCtl ? 'Control allowed' : 'Watching only'}${ui.viewers ? `, ${ui.viewers} watching` : ''}`, 'set:page:remote'),
      link('Programs', 'SCPI for VISA tools', c.scpi ? `On, ${c.lang}` : 'Off', 'set:page:programs')].filter(Boolean);
    case 'time': return [!ui.clockSet && { t: 'note', sev: 'warn', text: 'The clock is not set: it lost its time' },
      { g: 'Clock' },
      // (each opens its picker: a month's calendar, a clock's dial)
      typed('Date', 'date', ui.clockSet ? `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}` : '', { hint: 'not set', note: ui.clockSet ? dayText(d, { time: false, weekday: true }) : '', act: 'set:dp:open' }),
      typed('Time', 'time', '', { hook: ui.clockSet ? 'clock' : '', hint: 'not set', act: 'set:tp:open' }),
      typed('Offset from UTC', 'utc', c.utc),
      { g: 'Network time' },
      fact('State', ui.lan || ui.wifi != null ? 'In step, 3 ms off' : 'Not in step: no network'),
      typed('Server', 'ntp', c.ntp, { later: 1, wide: 1 })].filter(Boolean);
    case 'usb': return [...(ui.usb ? [{ g: 'Stick' }, fact('Name', 'KINGSTON'), fact('Free', '14.2 GB of 16 GB'), fact('Saved here', 'Screenshots and logs, in OpenDM858'),
        link('Files', 'rename, delete, install an update', countText(stickDir().kids.length), 'set:files:open'),
        cmd('Eject', 'EJECT', 'set:cmd:eject', { note: ui.logging ? 'Stops the log that is running' : 'Then it is safe to remove' })]
        : [{ t: 'note', sev: 'info', text: 'No USB stick. Screenshots and logs are saved to one.' }]),
      { g: 'Logs' },
      seg('Decimal mark', 'decimal', ['Point', 'Comma'], { later: 1 }), seg('Columns split by', 'columns', ['Comma', 'Semicolon', 'Tab'], { later: 1 })];
    // (the release on offer said once: its row; the section's dot says it is there)
    case 'updates': return [{ g: 'This meter' },
      fact('Installed', 'OpenDM858 0.0.6'),
      ui.update && cmd(`Version ${UPD.v}`, 'DOWNLOAD', 'set:upd:download', { note: `${UPD.size}, released ${dayText(UPD.at, { time: false })}; asks before it installs` }),
      ui.update && link('What’s new', `in ${UPD.v}`, '', 'set:upop:notes'),
      { g: 'Looking for updates' },
      seg('Channel', 'channel', ['Stable', 'Early']),
      sw('Check at start', 'atStart'),
      cmd('Check now', 'CHECK', 'set:cmd:check', { note: `Last checked ${dayText(nowD().getTime() - 47 * 60e3)}` }),
      { g: 'Going back' },
      link('Older versions', 'a stable version from before this one', '', 'set:page:older'),
      { g: 'From a file' },
      link('From the USB stick', 'an update file on it', ui.usb ? '' : 'No stick', 'set:files:open')].filter(Boolean);
    case 'system': return [{ g: 'Start' },
      seg('Starts with', 'boot', ['OpenDM858', 'Stock'], { note: 'The system the meter starts when it is switched on' }),
      { g: 'Power' },
      cmd('Restart', ui.confirm === 'restart' ? 'TAP AGAIN' : 'RESTART', 'set:arm:restart', { armed: ui.confirm === 'restart' }),
      cmd('Shut down', ui.confirm === 'down' ? 'TAP AGAIN' : 'SHUT DOWN', 'set:arm:down', { armed: ui.confirm === 'down', note: 'To standby; the power key starts it again' }),
      { g: 'Settings' },
      cmd('Reset all settings', ui.confirm === 'reset' ? 'TAP AGAIN' : 'RESET', 'set:arm:reset', { armed: ui.confirm === 'reset', note: 'Back to how a new install has them' }),
      cmd('Save settings to the USB stick', 'SAVE', 'set:cmd:save', { later: 1, off: !ui.usb }), cmd('Load settings from the USB stick', 'LOAD', 'set:cmd:load', { later: 1, off: !ui.usb }),
      { g: 'Check' },
      cmd('Self-test', 'RUN', 'set:cmd:selftest', { later: 1, note: 'The front end, the memory and the clock' })];
    case 'about': return [{ g: 'This meter' },
      fact('Model', 'DM858'), fact('Serial number', 'DEMO0001'), fact('Firmware', 'OpenDM858 0.0.6, build 51161ab'), fact('Front end', 'Simulated'),
      fact('Accuracy', ui.warming ? 'Warming up' : 'The 1-year spec applies', { warn: ui.warming }),
      // (what the meter reads by: the calibration section's own words)
      link('Calibration', 'what the meter reads by', cal.status().values ? `Yours on ${cal.status().values} value${cal.status().values === 1 ? '' : 's'}` : 'Factory', 'set:sec:cal'),
      { g: '' },
      link('Hardware', 'processor, memory, storage, temperatures', '', 'set:page:hardware'),
      link('Licences', 'of the firmware and what it is built from', '', 'set:cmd:licences', { later: 1 })];
    case 'help': return HELP.flatMap(([title, topics]) => [{ g: title }, ...topics.map(([w, name, posts]) => link(name, posts, '', 'set:page:help-' + w))]);
  }
  return [];
}
// a list's choice, as a button: a theme's sample (a chip of its ground with its reading, its accent and its text on
// it), a font's digits in the font itself, a network's lock and signal; the current one lit
function setPick(r) {
  const sig = r.sig == null ? '' : `<span style="flex:none;display:block">${maskIcon('status-wifi-' + r.sig, 16)}</span>`;
  return `<button class="b spickb${r.on ? ' on' : ''}${r.locked ? ' locked' : ''}" data-act="${r.act}">` + (r.icon ? maskIcon(r.icon, 18) : '')
    + (r.swatch ? `<span style="flex:none;box-sizing:border-box;width:52px;height:24px;border-radius:3px;border:1px solid ${mixHex(r.swatch[0], r.swatch[3], 0.35)};background:${r.swatch[0]};display:flex;align-items:center;gap:4px;padding:0 6px">`
      + `<i style="display:block;width:18px;height:10px;background:${r.swatch[1]}"></i><i style="display:block;width:8px;height:10px;background:${r.swatch[2]}"></i><i style="display:block;width:4px;height:10px;background:${r.swatch[3]}"></i></span>` : '')
    + `<span class="sn"><span class="sn1"${r.face ? ` style="font-family:${r.face === 'Roboto' ? 'Roboto' : 'DSEG7'},sans-serif;${r.face === 'Roboto' ? '' : 'font-style:italic;font-weight:700'}"` : ''}>${r.face ? '1.234 567' : r.name}</span>${r.face || r.note ? `<span class="sn2">${r.face ? r.name + ', ' + r.note : r.note}</span>` : ''}</span>`
    + (r.value ? `<span style="flex:none;font-weight:400;opacity:.85">${r.value}</span>` : '') + (r.lock ? `<span style="flex:none;opacity:.75">${maskIcon('tile-lock', 16)}</span>` : '') + sig
    + (r.go ? '<i class="chev go" style="margin-right:6px"></i>' : '') + '</button>';
}
// ---------------------------------------------------------------- the limit test
// Its rows, on the Limits tab (the test and its limits) and in Settings > Measurement (there with a line of explanation
// each, and its sound under them). A sound plays once, when a verdict has held for the steady time - the chime when
// PASS has held (armed by any reading that was not PASS: a FAIL, an overload, the leads off), a low note when FAIL has
// held (Once: armed by any reading that was not FAIL; Repeat: again every 2 s while it holds). That moment is also a
// part judged: the Limits tab counts it. The steady time: three presets, or one typed (the fourth button shows it).
// Nothing to choose while the beeper is off, or the test is.
const LIM_STEADY = [0.5, 1, 2];
function limitRows(notes) {
  const c = ui.cfg, off = ui.limitsoff, lim = w => siText(kbSpec(w).cur), n = t => notes ? t : '';
  const mute = off || !ui.beeper, silent = mute || (c.limPass === 'Off' && c.limFail === 'Off'), custom = !LIM_STEADY.includes(c.limSteady);
  // (in Settings the switch is under the group 'Limit test', so it says what it does; the sound is under Sound there)
  return [{ t: 'sw', name: notes ? 'Test the reading' : 'Limit test', on: !off, act: 'set:tog:limits', note: n('PASS when the reading as shown lies within the limits, both included') },
    { t: 'val', kind: 'kb', name: 'Low limit', key: 'limlo', value: lim('limlo'), act: 'set:kb:limlo', off },
    { t: 'val', kind: 'kb', name: 'High limit', key: 'limhi', value: lim('limhi'), act: 'set:kb:limhi', off },
    ...(notes ? [] : [{ g: 'Sound' }, ...limitSoundRows(false)])];
}
function limitSoundRows(notes) {
  const c = ui.cfg, off = ui.limitsoff, n = t => notes ? t : '';
  const mute = off || !ui.beeper, silent = mute || (c.limPass === 'Off' && c.limFail === 'Off'), custom = !LIM_STEADY.includes(c.limSteady);
  return [
    { t: 'seg', name: 'On PASS', key: 'limPass', opts: ['Off', 'Chime'], at: c.limPass, off: mute, note: n(off ? 'The limit test is off (Measurement)' : ui.beeper ? 'Two rising notes once PASS has held' : 'The beeper is off') },
    { t: 'seg', name: 'On FAIL', key: 'limFail', opts: ['Off', 'Once', 'Repeat'], at: c.limFail, off: mute, note: n('A low note once FAIL has held; Repeat: every 2 s') },
    { t: 'seg', name: 'Steady for', off: silent, note: n('How long a verdict holds before it sounds'),
      opts: [...LIM_STEADY.map(x => ({ label: `${x} s`, act: `set:pick:limSteady:${x}`, on: c.limSteady === x })), { label: custom ? `${siNum(c.limSteady)} s` : 'Custom', act: 'set:kb:limsteady', on: custom }] },
    { t: 'seg', name: 'Length', key: 'limLen', opts: ['Short', 'Medium', 'Long'], at: c.limLen, off: silent }];
}
// the settings' sizes: controls two, three or four keys wide and 40 px tall (Android's), a command's button
const W2 = 2 * GT.KW + GT.GAP, W3 = 3 * GT.KW + 2 * GT.GAP, W4 = 4 * GT.KW + 3 * GT.GAP, CTL_H = 40;
const BTN_STYLE = `flex:none;width:${GT.RW}px;height:${CTL_H}px;padding:0;font-size:14px;letter-spacing:.04em`;
// a row: its name at the left (a dim line of explanation under it), what it holds at the right edge. A choice's
// options are names (picked into ui.cfg[key]) or { label, act, on } of their own
function rowHtml(r) {
  const menu = ui.set && ui.set.menu;
  const later = r.later && app.markLater ? '<span class="slater">later</span>' : '';
  const name = `<span class="sn"><span class="sn1">${r.name}</span>${r.note ? `<span class="sn2">${r.note}</span>` : ''}</span>${later}`;
  const hook = r.hook ? ` data-v="${r.hook}"` : '';
  const command = () => r.off ? `<span class="b" style="${BTN_STYLE}">${r.label}</span>` : B(r.act, (r.armed ? 'armed ' : '') + 'hit44c', BTN_STYLE + ';position:relative', r.label);
  const segs = () => { const st = `flex:none;min-width:${GT.KW}px;height:${CTL_H}px;padding:0 12px;font-size:14px;position:relative`;
    const opts = r.opts.map(o => typeof o === 'string' ? { label: o, act: `set:pick:${r.key}:${o}`, on: o === r.at } : o);
    return `<span class="sseg">${opts.map(o => r.off ? `<span class="b${o.on ? ' on' : ''}" style="${st}">${o.label}</span>` : B(o.act, (o.on ? 'on ' : '') + 'hit44c', st, o.label)).join('')}</span>`; };
  const held = a => r.kind === 'menu' ? `<button class="b sdrop${menu === r.key ? ' act' : ''}"${a} data-anchor="${r.key}" style="width:${W2}px"><span class="sdt">${r.value}</span>${CARET}</button>`
    : r.kind === 'kb' ? `<button class="sinput"${a}${hook} style="width:${r.wide ? W3 : W2}px">${r.value || (r.hook ? '' : `<span class="dim">${r.hint || ''}</span>`)}</button>`
    : `<button class="b sfield"${a} style="width:${W3}px"><span class="sft">${r.sig == null ? '' : `<span style="flex:none;display:block">${maskIcon('status-wifi-' + r.sig, 16)}</span>`}<span>${r.value}</span></span><i class="chev go"></i></button>`;
  // brightness: the curtain's slider, four keys wide; the track from x0 to x1, the figure at the right
  const slide = (x0, x1) => { const pct = (app.bright - 30) / 70;
    return `<span data-slider data-x0="${x0}" data-x1="${x1}" style="flex:none;position:relative;width:${W4}px;height:44px;touch-action:none;cursor:pointer">`
      + `<span style="position:absolute;left:${x0}px;width:${x1 - x0}px;top:20px;height:4px;border-radius:2px;background:var(--unlit)"></span>`
      + `<span data-fill style="position:absolute;left:${x0}px;width:${(pct * (x1 - x0)).toFixed(1)}px;top:20px;height:4px;border-radius:2px;background:var(--text)"></span>`
      + `<span data-thumb style="position:absolute;left:${(x0 + pct * (x1 - x0) - 10).toFixed(1)}px;top:12px;width:20px;height:20px;border-radius:10px;background:var(--text)"></span>`
      + `<span data-pct style="position:absolute;right:0;top:0;height:44px;display:flex;align-items:center;font-size:16px;font-weight:400;color:var(--label);font-variant-numeric:tabular-nums">${app.bright} %</span></span>`; };
  const off = r.off ? ' off' : '', a = r.act && !r.off ? ` data-act="${r.act}"` : '', lk = r.locked ? ' data-act="locked"' : '';
  switch (r.t) {
    case 'sw': return `<div class="srow${off}"${lk}>${name}<span class="sw${r.on ? ' on' : ''}" role="switch" aria-checked="${!!r.on}"${a}></span></div>`;
    case 'seg': return `<div class="srow${off}"${lk}>${name}${segs()}</div>`;
    case 'val': return `<div class="srow${off}"${lk}>${name}${held(a)}</div>`;
    case 'link': return `<div class="slink" data-act="${r.act}"><span class="sn"><span class="sn1">${r.name}</span>${r.note ? `<span class="sn2">${r.note}</span>` : ''}</span><span class="slv">${r.value || ''}</span>`
      + '<svg class="chev" width="10" height="16" viewBox="0 0 10 16" aria-hidden="true"><path d="M2.5 2.5L8 8L2.5 13.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg></div>';
    case 'fact': return `<div class="srow">${name}<span class="sfact"${hook}${r.warn ? ' style="color:var(--warn)"' : ''}>${r.value}</span></div>`;
    case 'cmd': case 'door': return `<div class="srow${off}"${lk}>${name}${command()}</div>`;
    case 'slider': return `<div class="srow">${name}${slide(10, W4 - 62)}</div>`;
    case 'pick': return setPick(r);
    case 'files': return filesHtml(r.d);
    case 'wiring': return `<div class="cphelp">${r.w.wires ? wiringSvg(r.w) : ''}<div class="cphtext"><div class="cph">Wiring</div><ol class="cpol">${r.w.steps.map(x => `<li>${x}</li>`).join('')}</ol></div></div>`;
    case 'wpair': return helpPairHtml(r.h);
    case 'steps': return `<ol class="hsteps">${r.items.map((x, i) => `<li><span class="hn">${i + 1}</span><span>${x}</span></li>`).join('')}</ol>`;
    case 'prose': return `<p class="hprose">${r.text}</p>`;
    case 'calscale': return calScaleHtml(r);
    case 'uscurve': return usCurveRow(r);
    case 'calhead': return calHeadHtml(r);
    case 'calmeas': case 'calitem': return calItemHtml(r);
  } return '';
}
function settingsHtml(s) {
  if (!ui.set) return '';
  const P = PAL[app.pal], { sec, page, menu } = ui.set, top = GT.M + GT.RH + GT.GAP, navW = 3 * GT.KW + 2 * GT.GAP, cx = GT.keyL(3), cw = GT.R - cx, ch = 600 - GT.M - top, R = 8;
  // Android's list sizes: a section in the column 56 px (60 apart), the pending bar 56 px
  const NAV_H = 56, NAV_P = 60, BAR_H = 56;
  const si = Math.max(0, SET_SECS.findIndex(e => e[0] === sec)), secName = SET_SECS[si][1], out = [];
  // the rail's row: the name (the section and the page, on a page under one), BACK and CLOSE in the rail's last two places
  const railBtn = (i, act, label) => B(act, 'hit44', `position:absolute;left:${GT.railX(i)}px;top:${GT.M}px;width:${GT.RW}px;height:${GT.RH}px;padding:0;font-size:14px;letter-spacing:.04em`, label);
  const sep = '<span style="display:inline-block;width:6px;height:6px;margin:0 12px 2px 8px;border-top:1.6px solid var(--dim);border-right:1.6px solid var(--dim);transform:rotate(45deg)"></span>';
  out.push(`<div class="a" style="left:${GT.M + 14}px;top:${GT.M}px;height:${GT.RH}px;display:flex;align-items:center;font-size:20px;white-space:nowrap">`
    + (page ? crumbs(secName, page).map(([label, act], i, all) => i < all.length - 1 ? `<button class="crumb" data-act="${act}">${label}</button>${sep}` : `<span>${label}</span>`).join('') : 'Settings') + '</div>'
    + (page ? railBtn(6, 'set:back', 'BACK') : '') + railBtn(7, 'set:close', 'CLOSE'));
  // the sections, the open one on a card-coloured piece; one may carry a dot: something there wants attention
  // (the column scrolls when its sections are more than it holds: the last one cut at its foot says there are more)
  const ny = i => i * NAV_P;
  const dots = { time: !ui.clockSet && 'var(--warn)', updates: ui.update && 'var(--text)', network: !ui.lan && ui.wifi == null && 'var(--warn)' };
  out.push(`<div class="a snavs" data-snav style="left:0;top:${top}px;width:${GT.M + navW}px;height:${ch}px">`
    + `<div class="a" style="left:${GT.M}px;top:${ny(si)}px;width:${navW}px;height:${NAV_H}px;border-radius:${R}px;background:var(--bg)"></div>`
    + SET_SECS.map(([k, name, ic], i) => `<button class="snav${i === si ? ' on' : ''}" data-act="set:sec:${k}" style="left:${GT.M}px;top:${ny(i)}px;width:${navW}px;height:${NAV_H}px">`
      + `${maskIcon(ic, 18)}<span>${name}</span>${dots[k] ? `<span class="sdot" style="background:${dots[k]}"></span>` : ''}</button>`).join('')
    + `<div style="position:absolute;left:0;top:${ny(SET_SECS.length - 1) + NAV_H}px;width:1px;height:1px"></div></div>`);
  // the groups: a title, then a card with the group's rows; a report is a card of its own
  const groups = [];
  for (const r of setRows(sec, page)) {
    const last = groups[groups.length - 1];
    if (r.g !== undefined) groups.push({ title: r.g, cmd: r.cmd, rows: [] });
    else if (r.t === 'note') groups.push({ note: r });
    else { if (!last || last.note) groups.push({ rows: [] }); groups[groups.length - 1].rows.push(r); }
  }
  const group = g => g.note ? `<div class="scard snote${g.note.tall ? ' tall' : ''}">${maskIcon('msg-' + g.note.sev, 16, g.note.sev === 'warn' ? 'var(--warn)' : 'var(--dim)')}<span>${g.note.text}</span></div>`
    // (a group's own command - one on the whole list, as ADD on a sensor's points - stands at its title's right end,
    // on the card controls' edge, as CLEAR stands at the tab row's)
    : (g.cmd ? `<div class="sgt sgtc"><span>${g.title}</span>${B(g.cmd.act, 'hit44c', BTN_STYLE + ';position:relative', g.cmd.label)}</div>`
      : g.title ? `<div class="sgt">${g.title}</div>` : '') + `<div class="scard${g.rows.some(r => r.t === 'pick') ? ' spicks' : ''}${g.rows.some(r => r.t === 'calhead') ? ' scal' : ''}${g.rows.every(r => r.t === 'link') ? ' stiles' : ''}${g.rows.some(r => r.t === 'wiring') ? ' swire' : ''}${g.rows.some(r => r.t === 'wpair') ? ' shelp' : ''}${g.rows.some(r => r.t === 'files') ? ' sfiles' : ''}">${g.rows.map(rowHtml).join('')}</div>`;
  const pend = ui.applied !== netNow() && sec === 'network', listH = ch - (pend ? BAR_H + GT.GAP : 0);
  out.push(`<div class="a slist" data-slist="${sec}/${page || ''}" style="left:${cx}px;top:${top}px;width:${cw}px;height:${listH}px">${groups.map(group).join('')}</div>`
    // where the list is, when it is longer than the pane: a mark at the screen's edge (placed by live.js)
    + `<i class="a" data-smark style="left:${GT.R + 0.5}px;top:${top}px;width:3px;height:0;border-radius:2px;background:var(--dim);opacity:.7"></i>`);
  // changes to the network wait here: nothing is cut off by a slip of the finger
  if (pend) out.push(`<div class="a" style="left:${cx}px;top:${top + ch - BAR_H}px;width:${cw}px;height:${BAR_H}px;box-sizing:border-box;padding:0 16px;border-radius:${R}px;background:var(--bg);display:flex;align-items:center;gap:10px;font-size:16px">`
    + `${maskIcon('msg-warn', 16, 'var(--warn)')}<span style="flex:1">Changes not applied</span>${B('set:cmd:discard', 'hit44c', BTN_STYLE + ';position:relative', 'DISCARD')}${B('set:cmd:apply', 'on hit44c', BTN_STYLE + ';position:relative', 'APPLY')}</div>`);
  // the list under a row's button: rows like the lists under the rail, the panel 8 px around them; live.js puts it
  // under its button (over it, where there is no room), and a touch anywhere else shuts it
  if (menu) { const items = menu === 'theme' ? Object.entries(PAL).map(([k, p]) => ({ name: p.name, on: app.pal === k, act: 'set:theme:' + k, swatch: [p.bg, p.value, p.on, p.text] }))
      : menu.startsWith('calpt|') ? calMenu(menu)
      : menu.startsWith('calm|') ? calItemMenu(menu)
      : menu.startsWith('file|') ? fileMenu(menu)
      : menu.startsWith('usfn|') ? usFnMenu(menu)
      : menu === 'senstype' ? usTypeMenu() : menu === 'rtdcurve' ? usRtdMenu() : menu === 'thpart' ? usTherMenu()
      : SET_MENUS[menu].map(([n, note]) => ({ name: n, note, on: ui.cfg[menu] === n, act: `set:pick:${menu}:${n}`, face: menu === 'font' ? n : '' }));
    const mw = (menu.startsWith('calpt|') || menu.startsWith('calm|') || menu.startsWith('file|') ? W3 : { theme: W3, font: W3, filter: W3 }[menu] || W2) + 18;
    out.push(`<div class="a" data-act="set:menu:" style="left:0;top:0;width:1024px;height:600px;z-index:2"></div>`
      + `<div class="a clist smenu" data-smenu="${menu}" style="visibility:hidden;left:0;top:0;width:${mw}px;z-index:3">${items.map(setPick).join('')}</div>`); }
  if (ui.cpop) out.push(calPopHtml());
  if (ui.uspop) out.push(usPopHtml());
  if (ui.dp) out.push(datePickerHtml());
  if (ui.tp) out.push(timePickerHtml());
  if (ui.kb) out.push(keyboardHtml(P));
  return `<div class="a" data-settings style="left:0;top:0;width:1024px;height:600px;z-index:60;background:${P.bg};--ground:${P.bg}">${out.join('')}</div>`;
}
// The keyboards, one for each kind of value; all say what is being typed, show it, and end with CANCEL and OK. The
// first key typed replaces what was there (it stands dim until then).
// 'si': a number with a unit - the digits, a point, a sign where the value can be negative, and the units the
//   quantity is typed in, largest first; a unit's key picks the unit, OK takes the number in it.
// 'num': digits and a point (an address). 'mask': digits that fill a pattern (a date, a time). These three are a pad
//   on the screen's centre, wherever it opens from, its keys 100 x 72 px. 'text': the letters, a sheet across the
//   screen's foot.
function keyboardHtml(P) {
  const k = ui.kb, sp = kbSpec(k.key), KW = 100, KH = 72, G = GT.GAP;
  const scrim = `<div class="a" data-act="set:key:cancel" style="left:0;top:0;width:1024px;height:600px;z-index:5;background:rgba(0,0,0,.55)"></div>`;
  const key = (act, label, cls = '', style = '') => B('set:key:' + act, cls, `flex:none;width:${KW}px;height:${KH}px;padding:0;font-size:28px;${style}`, label);
  const del = `<button class="b" data-act="set:key:del" aria-label="Delete" style="flex:none;width:44px;height:40px;padding:0;border-color:transparent;background:transparent">`
    + `<svg width="24" height="16" viewBox="0 0 24 16" aria-hidden="true"><path d="M8 1 H22 A1 1 0 0 1 23 2 V14 A1 1 0 0 1 22 15 H8 L1.5 8 Z M11.5 5 L17.5 11 M17.5 5 L11.5 11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/></svg></button>`;
  const caret = '<i style="flex:none;width:2px;height:28px;background:var(--text)"></i>', bigCaret = '<i style="flex:none;width:2px;height:36px;background:var(--text)"></i>';
  const actions = w => `<div style="display:flex;gap:${G}px;margin-top:12px">${B('set:key:cancel', '', `flex:1;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, 'CANCEL')}${B('set:key:ok', 'on', `flex:1;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, 'OK')}</div>`;
  const hint = `<span style="flex:none;font-size:12px;font-weight:400;color:${k.err ? 'var(--warn)' : 'var(--dim)'}">${k.err || sp.hint || ''}</span>`;
  if (sp.kind === 'text') {
    // the letters: the digits and three rows of ten, then SHIFT, the space, and the ends; the sheet across the foot
    const rows = ['1234567890', 'qwertyuiop', 'asdfghjkl.', 'zxcvbnm@-_'], kw = (GT.R - GT.M - 32 - 9 * G) / 10, h = 16 + 44 + 8 + 5 * GT.TH + 4 * G + 16, y = 600 - GT.M - h;
    const ch = c => { const t = k.shift ? c.toUpperCase() : c; return B('set:key:ch:' + t.charCodeAt(0), '', `flex:none;width:${kw}px;height:${GT.TH}px;padding:0;font-size:18px`, t); };
    const wide = (act, label, cls = '') => B('set:key:' + act, cls, `flex:1;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, label);
    return scrim + `<div class="a kpanel" style="left:${GT.M}px;top:${y}px;width:${GT.R - GT.M}px;height:${h}px;z-index:6">`
      + `<div class="kdisp" style="height:44px;font-size:18px;justify-content:flex-start;gap:12px"><span class="dim" style="flex:none;font-size:14px">${sp.name}</span>`
      + `<span style="flex:1;min-width:0;display:flex;align-items:center;gap:2px;overflow:hidden"><span style="${k.fresh ? 'opacity:.5' : ''};white-space:pre">${k.fresh ? sp.cur : k.text}</span>${caret}</span>${hint}${del}</div>`
      + rows.map(r => `<div style="display:flex;gap:${G}px;margin-top:${G}px">${[...r].map(ch).join('')}</div>`).join('')
      + `<div style="display:flex;gap:${G}px;margin-top:${G}px">${wide('shift', 'SHIFT', k.shift ? 'on' : '')}${B('set:key:ch:32', '', `flex:4;height:${GT.TH}px;padding:0;font-size:14px`, 'space')}${wide('cancel', 'CANCEL')}${wide('ok', 'OK', 'on')}</div></div>`;
  }
  // the pad: three columns of digits, and beside them the units a number is typed in; on the screen's centre. Its head
  // 24 px, the box with what is typed 64 px, CANCEL and OK 52 px
  const units = sp.units || [], w = 3 * KW + 2 * G + (units.length ? G + 8 + KW : 0), pw = w + 32, DH = 64, AH = 52;
  const h = 16 + 24 + 8 + DH + 12 + 4 * KH + 3 * G + 12 + AH + 16, x = Math.round((1024 - pw) / 2), y = Math.round((600 - h) / 2);
  const padHint = `<span style="flex:none;font-size:14px;font-weight:400;color:${k.err ? 'var(--warn)' : 'var(--dim)'}">${k.err || sp.hint || ''}</span>`;
  const padDel = `<button class="b" data-act="set:key:del" aria-label="Delete" style="flex:none;width:56px;height:52px;padding:0;border-color:transparent;background:transparent">`
    + `<svg width="30" height="20" viewBox="0 0 24 16" aria-hidden="true"><path d="M8 1 H22 A1 1 0 0 1 23 2 V14 A1 1 0 0 1 22 15 H8 L1.5 8 Z M11.5 5 L17.5 11 M17.5 5 L11.5 11" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" stroke-linecap="round"/></svg></button>`;
  const padActions = `<div style="display:flex;gap:${G}px;margin-top:12px">${B('set:key:cancel', '', `flex:1;height:${AH}px;padding:0;font-size:16px;letter-spacing:.04em`, 'CANCEL')}${B('set:key:ok', 'on', `flex:1;height:${AH}px;padding:0;font-size:16px;letter-spacing:.04em`, 'OK')}</div>`;
  // what is shown: the number (a minus before it), or the pattern with what was typed in it
  const typedText = k.fresh ? (sp.kind === 'si' ? siNum(Math.abs(sp.cur.v) / siScale(sp.cur.u)) : sp.cur) : k.text;
  const filled = () => { let i = 0; return [...sp.mask].map(c => c === '_' ? (i < typedText.length ? `<span${k.fresh ? ' style="opacity:.5"' : ''}>${typedText[i++]}</span>` : '<span style="opacity:.35">_</span>') : `<span style="opacity:${i < typedText.length || (i === typedText.length && i > 0) ? (k.fresh ? .5 : 1) : .35}">${c}</span>`).join(''); };
  const sign = k.neg ? '\u2212' : sp.sign ? '+' : '';
  const shown = sp.kind === 'mask' ? `<span style="display:flex">${sign ? `<span>${sign}</span>` : ''}${filled()}</span>`
    : `<span style="display:flex;align-items:center;gap:2px"><span style="${k.fresh ? 'opacity:.5' : ''}">${sign}${typedText || (sp.kind === 'si' ? '0' : '')}</span>${k.fresh ? '' : bigCaret}</span>` + (sp.kind === 'si' ? `<span style="flex:none;color:var(--label)">${k.unit}</span>` : '');
  const left = sp.neg || sp.sign ? key('sign', '\u00b1') : `<span style="flex:none;width:${KW}px"></span>`;
  const right = sp.kind === 'mask' ? `<span style="flex:none;width:${KW}px"></span>` : key('dot', '.');
  const digits = [[1, 2, 3], [4, 5, 6], [7, 8, 9]].map(r => `<div style="display:flex;gap:${G}px">${r.map(d => key(d, d)).join('')}</div>`).join('') + `<div style="display:flex;gap:${G}px">${left}${key(0, 0)}${right}</div>`;
  return scrim + `<div class="a kpanel" style="left:${x}px;top:${y}px;width:${pw}px;height:${h}px;z-index:6">`
    + `<div style="height:24px;display:flex;align-items:center;justify-content:space-between;gap:12px;white-space:nowrap"><span style="font-size:18px;overflow:hidden;text-overflow:ellipsis">${sp.name}</span>${padHint}</div>`
    + `<div class="kdisp" style="margin-top:8px;height:${DH}px;font-size:36px${k.err ? ';border-color:var(--warn)' : ''}">${shown}${padDel}</div>`
    + `<div style="display:flex;gap:${G + 8}px;margin-top:12px"><div style="display:flex;flex-direction:column;gap:${G}px">${digits}</div>`
    + (units.length ? `<div style="display:flex;flex-direction:column;gap:${G}px">${units.map(u => key('unit:' + u, u, u === k.unit ? 'on' : '', 'font-size:20px')).join('')}</div>` : '') + '</div>'
    + padActions + '</div>';
}

// ---------------------------------------------------------------- the power menu
// One press of the panel's power key: over the dimmed screen, SHUT DOWN and RESTART as two tiles and CANCEL under them,
// on the function keys' columns 3-8 (the screen's middle), the card 16 px around them. A tile acts at once - the menu is
// the question; a tap outside is CANCEL, and the key pressed again shuts down. Over everything, the curtain and the
// settings included, and it takes touches through the touch lock.
// ---------------------------------------------------------------- the update on offer, and an older version
// As the meter shows it at the start, and from Settings > Updates: one popup like the measurement's - its tabs inside
// the outline, the release on the first (facts, one line each), its notes on the second (a heading per part, its
// points as a list), LATER and DOWNLOAD at its foot. A version tapped in Updates > Older versions opens the same popup
// (`ui.upop.old`), with CLOSE for LATER. The power menu, when it opens, is the only popup on the screen.
const UPD = { v: '0.0.7', size: '9.4 MB', at: new Date(2026, 11, 12, 10, 0).getTime(), notes: [
  ['Calibration', ['Every value keeps its measurements: the factory’s and each of yours, with its date and its uncertainty',
    'A measurement in a popup: the reference’s exact value, then MEASURE, then OK', 'Help in the popup: how to wire the reference, a zero included']],
  ['Settings', ['Pages open from tiles that say what is behind them', 'The breadcrumb goes back one level at a time', 'Help: the connections of every function']],
  ['Fixes', ['A release carries the app of its own version']]] };
const OLDER = [
  { v: '0.0.5', size: '9.1 MB', at: new Date(2026, 11, 10, 10, 0).getTime(), notes: [['Trend', ['Hours of readings on one chart', 'Two fingers zoom and move it']]] },
  { v: '0.0.4', size: '8.7 MB', at: new Date(2026, 11, 9, 10, 0).getTime(), notes: [['Display', ['The screen drawn at the panel’s own rate']]] }];
const updOf = () => (ui.upop && ui.upop.old != null ? OLDER[ui.upop.old] : UPD);
function updPopHtml() {
  const p = ui.upop; if (!p || ui.power) return '';
  const u = updOf(), old = u !== UPD;
  const W = GT.KW * 2 + GT.GAP, bs = `flex:none;width:${W}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`;
  const tab = (k, w) => `<button class="cptab${p.tab === k ? ' on' : ''}" data-act="upd:tab:${k}">${w}</button>`;
  const fact = (n, v) => `<div class="srow"><span class="sn"><span class="sn1">${n}</span></span><span class="sfact">${v}</span></div>`;
  const body = p.tab === 'notes'
    ? `<div class="unotes">${u.notes.map(([h, items]) => `<h3>${h}</h3><ul>${items.map(x => `<li>${x}</li>`).join('')}</ul>`).join('')}</div>`
    : `<div class="cprows ufacts">${fact('Released', dayText(u.at, { time: false }))}${fact('Size', u.size)}${fact('This meter has', 'OpenDM858 0.0.6')}`
      + `${old ? '' : fact('Channel', ui.cfg.channel || 'Stable')}</div><p class="dim" style="margin:12px 0 0;font-size:14px">DOWNLOAD fetches it and checks it; the meter asks before it installs.${old ? ' Settings it does not know are lost.' : ''}</p>`;
  return `<div class="a cpscrim" data-act="upd:none" style="z-index:65"></div><div class="a cpop" style="z-index:66;--ground:${PAL[app.pal].bg}"><div class="cptabs">${tab('update', 'Update')}${tab('notes', 'What’s new')}</div>`
    + `<div class="cpanel"><div class="cptitle"><span class="cv">OpenDM858 ${u.v}</span><span class="cs">${old ? 'An older version' : 'A new release for this meter'}</span></div>${body}`
    + `<div class="cpfoot">${B('upd:later', '', bs, old ? 'CLOSE' : 'LATER')}<span style="flex:1"></span>${B('upd:download', 'on', bs, 'DOWNLOAD')}</div></div></div>`;
}

const PWR_ICON = {
  down: '<path d="M15.4 13.7 A15 15 0 1 0 32.6 13.7 M24 6 V24"/>',
  restart: '<path d="M38 25 A14 14 0 1 1 24 11 M19.5 6.5 L24 11 L19.5 15.5"/>',
};
function powerMenuHtml() {
  if (!ui.power) return '';
  const x0 = GT.keyL(3), x1 = GT.keyL(8) + GT.KW, tw = GT.keyL(5) + GT.KW - x0, th = 152, cap = 20, P = 16;
  const h = P + cap + 12 + th + GT.GAP + GT.TH + P, body0 = GT.M + GT.RH + GT.GAP, body1 = GT.keysTop - GT.GAP;
  const top = Math.round(body0 + (body1 - body0 - h) / 2);
  const icon = k => `<svg width="48" height="48" viewBox="0 0 48 48" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round">${PWR_ICON[k]}</svg>`;
  const tile = (k, label) => B('pwr:' + k, '', `width:${tw}px;height:${th}px;flex-direction:column;gap:14px;padding:0`, icon(k) + `<span>${label}</span>`, label);
  // (the card's 1 px border outside its padding: the tiles' edges on the keys' columns)
  return `<div class="a" data-act="pwr:cancel" data-power style="left:0;top:0;width:1024px;height:600px;z-index:70;background:rgba(0,0,0,.55)"></div>`
    + `<div class="a kpanel" data-power style="left:${x0 - P - 1}px;top:${top - 1}px;width:${x1 - x0 + 2 * P + 2}px;height:${h + 2}px;z-index:71">`
    + `<div class="dim" style="height:${cap}px;line-height:${cap}px;font-size:14px;text-align:center">Press the power key again to shut down</div>`
    + `<div style="display:flex;gap:${GT.GAP}px;margin-top:12px">${tile('down', 'SHUT DOWN')}${tile('restart', 'RESTART')}</div>`
    + `<div style="margin-top:${GT.GAP}px">${B('pwr:cancel', '', `width:${x1 - x0}px;height:${GT.TH}px`, 'CANCEL')}</div></div>`;
}

// ---------------------------------------------------------------- the display a program switched off
// DISPlay OFF: the ground and nothing on it but one line and LOCAL, in the screen's middle; the meter goes on measuring
// and the backlight stays, so whoever looks sees why it is dark. LOCAL, or DISPlay ON, brings the screen back; under a
// lockout LOCAL is dim and only the program can. The power menu still comes over it.
function dispOffHtml() {
  if (!(ui.prog && ui.dispOff)) return '';
  // (the line, 16 px, and LOCAL as a rail button: one block on the screen's middle)
  const y = Math.round(300 - (20 + 16 + GT.RH) / 2), x = Math.round(512 - GT.RW / 2), lo = ui.ctl === 'lockout';
  return `<div class="a" data-dispoff style="left:0;top:0;width:1024px;height:600px;z-index:65;background:${PAL[app.pal].bg}">`
    + `<div class="a dim" style="left:0;top:${y}px;width:1024px;height:20px;line-height:20px;text-align:center;font-size:16px;font-weight:400">Display off by a program</div>`
    + B(lo ? 'lockedout' : 'local', lo ? 'locked' : '', `position:absolute;left:${x}px;top:${y + 20 + 16}px;width:${GT.RW}px;height:${GT.RH}px;padding:0;font-size:14px;letter-spacing:.04em;border-color:var(--warn);background:color-mix(in srgb, var(--warn) 12%, var(--btn))`, 'LOCAL')
    + '</div>';
}

// ---------------------------------------------------------------- power's parts and the functions' variants
// Power's left column: what the watts came from, in the place of the uncertainty (the data sheet has none for power):
// the volts and the amps at the uncertainty's size - DC their means, AC their true RMS - and under them AC power's
// power factor and apparent power, on one line; a reading the meter cannot stand behind says why there instead.
function powerColumn(s, L, inkTop, colW) {
  const ac = s.fn === 'acw';
  return `<div class="a" style="left:${L}px;top:${inkTop - 4.5}px;width:${colW}px;line-height:1.15">`
    + `<div style="font-size:26px;white-space:pre;font-variant-numeric:tabular-nums">${v('pV')}</div>`
    + `<div style="font-size:26px;white-space:pre;font-variant-numeric:tabular-nums">${v('pA')}</div>`
    + `<div style="font-size:14px;line-height:16px;height:${ac ? 16 : 0}px;margin-top:2px;display:flex;justify-content:space-between;white-space:pre;font-variant-numeric:tabular-nums" class="dim">`
    + (ac ? `${v('pPF')}${v('pVA')}` : '') + '</div>'
    // the reason, in AC's line's place (it is empty then): its word in the warning colour, what it means under it
    + `<div style="font-size:14px;line-height:16px;color:var(--warn);margin-top:${ac ? -16 : 0}px">${v('pWhy')}</div><div class="dim" style="font-size:14px;line-height:16px;white-space:pre-line">${v('pMeans')}</div></div>`;
}
// Resistance's key has two variants; the card has the switch to the other: 4W, lit while it reads 4-wire.
// Frequency and period are one measurement: the one that is not the reading stands in the same place as a value, in
// the text's colour at the uncertainty's size; a tap on it makes it the reading. DC power's SENSE, lit while the volts
// are read at the load through Sense LO; AC power reads them at the jacks and has none.
function variantButton(s, x, y) {
  if (s.fn === 'dcw') {
    return B(lockedAct('sense'), lockedCls((sim.sense ? 'on ' : '') + 'hit44c'), `position:absolute;left:${x + 2 * GT.KW + GT.GAP}px;top:${y}px;width:${GT.RW}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, 'SENSE');
  }
  if (s.fn === 'hz' || s.fn === 'per') {
    return `<div class="a press${progRemote() ? ' locked' : ''}" data-act="${lockedAct('swapfp')}" role="button" style="left:${x}px;top:${y}px;width:${2 * GT.RW + GT.RG}px;height:${GT.TH}px;display:flex;align-items:center;font-size:26px;white-space:pre;font-variant-numeric:tabular-nums;cursor:pointer">${v('fpOther')}</div>`;
  }
  if (s.fn !== '2w' && s.fn !== '4w') return '';
  return B(lockedAct('variant'), lockedCls((s.fn === '4w' ? 'on ' : '') + 'hit44c'), `position:absolute;left:${x}px;top:${y}px;width:${GT.RW}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`, '4W');
}

// ---------------------------------------------------------------- the whole screen
// On the ground the rail and the function keys; between them two cards 8 px from the rail, each other and the keys, 16 px
// of padding inside: the reading with its bar graph, and the section, whose tab row stands on the ground. Everything
// left-aligned on the cards' inner edge; the bar edge to edge.
function screen(s) {
  const CP = 16, c1Top = GT.M + GT.RH + GT.GAP, c2Bot = GT.keysTop - GT.GAP, L = GT.M + CP, R = GT.R - CP;
  // (the bar graph off - Display > Bar graph: the card ends under the digits and the section below takes the room)
  // (the bar's row of the limits' values only while the limit test is on: without it the track is 16 px under the
  // digits, as far as they are under the card's top, and the card is 25 px shorter)
  const F = 122, colW = 2 * GT.KW, barH = 64, inkTop = c1Top + CP, inkBottom = inkTop + F, barY = inkBottom + (ui.limitsoff ? -1 : 24), bars = ui.cfg.bar;
  const c1Bot = bars ? barY + barH + CP : inkBottom + CP, c2Top = c1Bot + GT.GAP;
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
    + (isPower(s.fn) ? powerColumn(s, L, inkTop, colW) : s.fn === 'usr' ? usColumn(L, inkTop, colW) : `<div class="a" style="left:${L}px;top:${inkTop - 4.5}px;width:${colW}px;line-height:1.15">`
    + `<div style="font-size:26px;white-space:pre;font-variant-numeric:tabular-nums">&#177; ${v('uncF')}</div><div class="dim" style="font-size:14px;margin-top:2px">${v('uncSpecA')}</div>`
    // the second line: the conditions and the period; while warming up it says so, in the palette's warning colour
    // (on the user's calibration the line is theirs, in the text's colour: the range reads by a point of the user's)
    + `<div class="${ui.warming || cal.inUse(sim.fn, sim.rangeIdx) ? '' : 'dim'}" style="font-size:14px;${ui.warming ? 'color:var(--warn)' : ''}">${v('uncSpecB')}</div></div>`)
    // resistance's 4W, frequency's period (period's frequency): the card's foot, at its left edge on the digits'
    // bottom line; DC power's SENSE right of its column
    + variantButton(s, L, inkBottom - GT.TH)
    + reading(s, R, inkTop, F)
    + (bars ? bar(s, L, barY, R, barH) : '')
    + section(s, { x0: GT.M, x1: GT.R, y0: c2Top, y1: c2Bot, pad: CP, ground: P.bg })
    + keys(s) + ddList(s)
    + (ui.kb && !ui.set ? `<div class="a" style="left:0;top:0;width:1024px;height:600px;z-index:50;--ground:${P.bg}">${keyboardHtml(P)}</div>` : '')
    + curtainHtml(s) + settingsHtml(s) + dispOffHtml() + updPopHtml() + powerMenuHtml() + '</div>';
}
