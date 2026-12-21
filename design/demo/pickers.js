// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// The date's and the time's pickers (Settings > Date & time): popups over the page in one frame - at the left, on a
// strip of the ground, what is set and its value large; at the right the picker, TYPE at its foot's left (the keyboard,
// for a value typed), CANCEL and OK at its right. A touch outside the popup is CANCEL.
// The date: a month's calendar, Monday first - today ringed, the picked day filled. The arrows step a month; the
// month's name opens its year's months (the arrows then step a year), and a month there goes back to its days.
// The time: a clock's dial of 24 hours - 1 to 12 on the outer ring, 13 to 00 on the inner. A touch or a drag picks
// the hour, and lifting the finger turns the dial to the minutes: 00 to 55 marked, every minute between picked by
// where the finger is. The hour and the minute at the left are buttons: either brings its dial back.
'use strict';

const PK = { W: 640, H: 452, SIDE: 200 };
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
// the years the clock takes (the firmware's parse_date: none before the meter was made)
const PK_YEARS = [2024, 2099];
// the dial: its diameter, the outer ring's radius and the inner's (to the labels' centres)
const DIAL = { D: 288, R1: 116, R2: 76 };

function pickerFrame(title, side, body, cancel, ok, type) {
  const bs = `flex:none;width:${GT.KW + 40}px;height:${GT.TH}px;padding:0;font-size:14px;letter-spacing:.04em`;
  return `<div class="a" data-act="${cancel}" style="left:0;top:0;width:1024px;height:600px;z-index:5;background:rgba(0,0,0,.55)"></div>`
    + `<div class="a pkpop" style="left:${(1024 - PK.W) / 2}px;top:${(600 - PK.H) / 2}px;width:${PK.W}px;height:${PK.H}px">`
    + `<div class="pkside" style="width:${PK.SIDE}px"><div class="pkt">${title}</div>${side}</div>`
    + `<div class="pkmain">${body}<div class="pkfoot">${B(type, '', bs.replace(`${GT.KW + 40}px`, `${GT.KW}px`), 'TYPE')}<span style="flex:1"></span>${B(cancel, '', bs, 'CANCEL')}${B(ok, 'on', bs, 'OK')}</div></div></div>`;
}
const pkArrow = (act, back, label, off) => `<button class="b pkarr"${off ? ' disabled' : ` data-act="${act}"`} aria-label="${label}">`
  + `<svg width="10" height="16" viewBox="0 0 10 16" aria-hidden="true"><path d="${back ? 'M7.5 2.5 L2 8 L7.5 13.5' : 'M2.5 2.5 L8 8 L2.5 13.5'}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg></button>`;
const pkCaret = up => `<svg width="12" height="8" viewBox="0 0 12 8" aria-hidden="true"><path d="${up ? 'M1.5 6.5 L6 2 L10.5 6.5' : 'M1.5 1.5 L6 6 L10.5 1.5'}" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`;

// ui.dp: the picked day (y, m from 0, d), the month on view (vy, vm), and the view: 'days' or 'months'
function datePickerHtml() {
  const p = ui.dp, now = nowD(), wd = (new Date(p.y, p.m, p.d).getDay() + 6) % 7;
  const side = `<div class="pkwd">${WEEKDAYS[wd]}</div><div class="pkday">${p.d}</div><div class="pkwd">${MONTHS[p.m]} ${p.y}</div>`;
  let body;
  if (p.view === 'months') {
    body = `<div class="pkbar"><button class="pkmon" data-act="set:dp:view">${p.vy}${pkCaret(true)}</button><span style="flex:1"></span>`
      + pkArrow('set:dp:prev', true, 'The year before', p.vy <= PK_YEARS[0]) + pkArrow('set:dp:next', false, 'The year after', p.vy >= PK_YEARS[1]) + '</div>'
      + `<div class="pkmonths">${MONTHS.map((n, i) => `<button class="pkm${p.vy === p.y && i === p.m ? ' on' : ''}${p.vy === now.getFullYear() && i === now.getMonth() ? ' now' : ''}" data-act="set:dp:month:${i}">${n.slice(0, 3)}</button>`).join('')}</div>`;
  } else {
    const first = (new Date(p.vy, p.vm, 1).getDay() + 6) % 7, days = new Date(p.vy, p.vm + 1, 0).getDate();
    const cells = Array.from({ length: 42 }, (_, i) => { const n = i - first + 1; if (n < 1 || n > days) return '<span></span>';
      const on = p.vy === p.y && p.vm === p.m && n === p.d, today = p.vy === now.getFullYear() && p.vm === now.getMonth() && n === now.getDate();
      return `<button class="pkd${on ? ' on' : ''}${today ? ' now' : ''}" data-act="set:dp:day:${n}">${n}</button>`; }).join('');
    const k = p.vy * 12 + p.vm;
    body = `<div class="pkbar"><button class="pkmon" data-act="set:dp:view">${MONTHS[p.vm]} ${p.vy}${pkCaret(false)}</button><span style="flex:1"></span>`
      + pkArrow('set:dp:prev', true, 'The month before', k <= PK_YEARS[0] * 12) + pkArrow('set:dp:next', false, 'The month after', k >= PK_YEARS[1] * 12 + 11) + '</div>'
      + `<div class="pkwk">${['M', 'T', 'W', 'T', 'F', 'S', 'S'].map(w => `<span>${w}</span>`).join('')}</div><div class="pkdays">${cells}</div>`;
  }
  return pickerFrame('Date', side, body, 'set:dp:cancel', 'set:dp:ok', 'set:dp:type');
}
function dpAct(a, b) {
  if (a === 'open') { const d = ui.clockSet ? nowD() : new Date();
    ui.dp = { y: d.getFullYear(), m: d.getMonth(), d: d.getDate(), vy: d.getFullYear(), vm: d.getMonth(), view: 'days' }; return; }
  const p = ui.dp; if (!p) return;
  if (a === 'cancel') ui.dp = null;
  // (the keyboard instead, for a date typed)
  else if (a === 'type') { ui.dp = null; setAct('kb:date'); }
  else if (a === 'ok') { const n = nowD(), x = new Date(p.y, p.m, p.d, n.getHours(), n.getMinutes(), n.getSeconds());
    ui.cfg.skew = x.getTime() - Date.now(); ui.clockSet = true; ui.dp = null; }
  else if (a === 'view') p.view = p.view === 'months' ? 'days' : 'months';
  else if (a === 'prev' || a === 'next') { const s = a === 'prev' ? -1 : 1;
    if (p.view === 'months') p.vy = clamp(p.vy + s, PK_YEARS[0], PK_YEARS[1]);
    else { const k = clamp(p.vy * 12 + p.vm + s, PK_YEARS[0] * 12, PK_YEARS[1] * 12 + 11); p.vy = Math.floor(k / 12); p.vm = k % 12; } }
  else if (a === 'day') { p.y = p.vy; p.m = p.vm; p.d = +b; }
  else if (a === 'month') { p.vm = +b; p.view = 'days'; }
}

// ui.tp: the hour and the minute picked, and the dial on view: 'h' or 'm'
// the dial's labels: [value, the ring's radius, the place (0 at the top, 12 a turn), the text]
function dialLabels(mode) {
  if (mode === 'm') return Array.from({ length: 12 }, (_, i) => [i * 5, DIAL.R1, i, String(i * 5).padStart(2, '0')]);
  return [...Array.from({ length: 12 }, (_, i) => [i || 12, DIAL.R1, i, String(i || 12)]),
    ...Array.from({ length: 12 }, (_, i) => [i ? i + 12 : 0, DIAL.R2, i, i ? String(i + 12) : '00'])];
}
// where a value of the dial sits: its ring and its angle
function dialPlace(mode, v) {
  if (mode === 'm') return { r: DIAL.R1, deg: v * 6 };
  return { r: v === 0 || v > 12 ? DIAL.R2 : DIAL.R1, deg: (v % 12) * 30 };
}
function timePickerHtml() {
  const p = ui.tp, p2 = n => String(n).padStart(2, '0'), c = DIAL.D / 2, v = p.mode === 'h' ? p.h : p.m, at = dialPlace(p.mode, v);
  const hx = c + at.r * Math.sin(at.deg * Math.PI / 180), hy = c - at.r * Math.cos(at.deg * Math.PI / 180);
  const side = `<div class="pktime"><button class="pkf${p.mode === 'h' ? ' on' : ''}" data-act="set:tp:mode:h">${p2(p.h)}</button>`
    + `<span class="pkcol">:</span><button class="pkf${p.mode === 'm' ? ' on' : ''}" data-act="set:tp:mode:m">${p2(p.m)}</button></div>`
    + `<div class="pkwd">${p.mode === 'h' ? 'Pick the hour' : 'Pick the minute'}</div>`;
  const labels = dialLabels(p.mode).map(([x, r, i, t]) => { const a = i * Math.PI / 6;
    return `<span class="pkn${r === DIAL.R2 ? ' in' : ''}${x === v ? ' on' : ''}" style="left:${(c + r * Math.sin(a) - 20).toFixed(1)}px;top:${(c - r * Math.cos(a) - 20).toFixed(1)}px">${t}</span>`; }).join('');
  // (a minute between the marks: a dot in the picked circle, where no label is)
  const dot = p.mode === 'm' && v % 5 ? `<circle class="pkdot" cx="${hx.toFixed(1)}" cy="${hy.toFixed(1)}" r="3"/>` : '';
  const dial = `<div class="pkdial" data-dial="${p.mode}" style="width:${DIAL.D}px;height:${DIAL.D}px">`
    + `<svg class="pkhand" width="${DIAL.D}" height="${DIAL.D}" aria-hidden="true"><line x1="${c}" y1="${c}" x2="${hx.toFixed(1)}" y2="${hy.toFixed(1)}"/>`
    + `<circle cx="${c}" cy="${c}" r="4"/><circle cx="${hx.toFixed(1)}" cy="${hy.toFixed(1)}" r="20"/>${dot}</svg>${labels}</div>`;
  return pickerFrame('Time', side, `<div class="pkdialw">${dial}</div>`, 'set:tp:cancel', 'set:tp:ok', 'set:tp:type');
}
function tpAct(a, b) {
  if (a === 'open') { const d = nowD(); ui.tp = ui.clockSet ? { h: d.getHours(), m: d.getMinutes(), mode: 'h' } : { h: 12, m: 0, mode: 'h' }; return; }
  const p = ui.tp; if (!p) return;
  if (a === 'cancel') ui.tp = null;
  else if (a === 'type') { ui.tp = null; setAct('kb:time'); }
  else if (a === 'ok') { const n = nowD(), x = new Date(n.getFullYear(), n.getMonth(), n.getDate(), p.h, p.m, 0);
    ui.cfg.skew = x.getTime() - Date.now(); ui.clockSet = true; ui.tp = null; }
  else if (a === 'mode') p.mode = b;
}
// the dial under a finger: the value where it is (the hours' inner ring nearer the middle than halfway between the
// rings); lifting it from the hours turns the dial to the minutes
function dialAt(e) {
  const d = app.root && app.root.querySelector('[data-dial]'); if (!d || !ui.tp) return;
  const r = d.getBoundingClientRect(), z = r.width / d.offsetWidth, x = (e.clientX - r.left) / z - DIAL.D / 2, y = (e.clientY - r.top) / z - DIAL.D / 2;
  const deg = (Math.atan2(x, -y) * 180 / Math.PI + 360) % 360;
  if (ui.tp.mode === 'h') { const i = Math.round(deg / 30) % 12; ui.tp.h = Math.hypot(x, y) < (DIAL.R1 + DIAL.R2) / 2 ? (i ? i + 12 : 0) : (i || 12); }
  else ui.tp.m = Math.round(deg / 6) % 60;
}
function bindDial() {
  const d = app.root && app.root.querySelector('[data-dial]'); if (!d) return;
  d.addEventListener('pointerdown', e => { e.preventDefault(); app.dialDrag = true; dialAt(e); render(); });
}
window.addEventListener('pointermove', e => { if (!app.dialDrag || app.dialRaf) return;
  app.dialRaf = requestAnimationFrame(() => { app.dialRaf = 0; dialAt(e); render(); }); });
window.addEventListener('pointerup', e => { if (!app.dialDrag) return; app.dialDrag = false; cancelAnimationFrame(app.dialRaf); app.dialRaf = 0;
  dialAt(e); if (ui.tp && ui.tp.mode === 'h') ui.tp.mode = 'm'; app.curtainGuard = performance.now(); render(); });
