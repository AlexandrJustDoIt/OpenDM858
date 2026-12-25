// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// The USB stick's files, as a file manager shows them. A folder is a list: one line per thing in it - its kind's
// icon, its name, its size (a folder: how many things it holds), when it changed - under a row of column heads that
// sort it (folders always first). A touch on a folder opens it, on a file its menu: the meter shows no file's
// contents (it is a meter). What can be done to a thing is in its menu (the dots at its line's end): Install for an
// update, Rename, Delete (a second touch within 3 s does it). The folder that is open has no commands of its own: its
// parent's list has them.
'use strict';

// what a thing on the stick is, by its name: its icon
function fileKind(e) {
  if (e.dir) return 'folder';
  if (isUpdate(e.name)) return 'update';
  if (/\.(png|jpe?g|bmp)$/i.test(e.name)) return 'image';
  if (/\.csv$/i.test(e.name)) return 'table';
  if (/\.(txt|log|md|ini)$/i.test(e.name)) return 'text';
  return 'file';
}
// when a folder changed: when the newest thing in it did (nothing: never)
const dirTime = d => d.kids.reduce((t, k) => Math.max(t, k.dir ? dirTime(k) : k.t), 0);
const entryTime = e => e.dir ? dirTime(e) : e.t;
const entrySize = e => e.dir ? e.kids.length : e.size;

// a folder's things in the order its column heads ask: folders first, then by name (as a person counts: 2 before 10),
// size or time; a name breaks a tie
function sortedKids(d, s) {
  const name = (x, y) => x.name.localeCompare(y.name, 'en', { numeric: true, sensitivity: 'base' });
  const by = { name, size: (x, y) => entrySize(x) - entrySize(y), time: (x, y) => entryTime(x) - entryTime(y) }[s.by];
  return [...d.kids].sort((x, y) => (!!y.dir - !!x.dir) || (s.desc ? -1 : 1) * by(x, y) || name(x, y));
}
// a column head's arrow: up while the column sorts up (A to Z, small to large, old to new), down while it sorts down
const sortArrow = desc => `<svg class="farr" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="${desc ? 'M2 3.5 L5 6.5 L8 3.5' : 'M2 6.5 L5 3.5 L8 6.5'}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
// the dots that open a thing's menu
const moreBtn = key => `<button class="b cmore${ui.set && ui.set.menu === key ? ' act' : ''}" data-act="set:menu:${key}" data-anchor="${key}" aria-label="More"><i></i><i></i><i></i></button>`;
const fileIcon = (e, px = 24) => `<span class="fic${e.dir ? ' dir' : ''}">${maskIcon('ftype-' + fileKind(e), px)}</span>`;

// the list: the column heads (a touch sorts by that column; a second, the other way), then a line for each thing
function filesHtml(d) {
  const s = ui.files.sort || (ui.files.sort = { by: 'name', desc: false }), head = (k, label, cls = '') => `<button class="fh${cls}${s.by === k ? ' on' : ''}" data-act="set:files:sort:${k}">`
    + `${cls ? (s.by === k ? sortArrow(s.desc) : '') + `<span>${label}</span>` : `<span>${label}</span>` + (s.by === k ? sortArrow(s.desc) : '')}</button>`;
  const line = e => { const t = entryTime(e);
    return `<div class="frow" data-act="set:files:go:${e.name}">${fileIcon(e)}<span class="fnm">${e.name}</span>`
      + `<span class="fsz">${e.dir ? countText(e.kids.length) : sizeText(e.size)}</span><span class="ftm">${t ? dayText(t) : ''}</span>${moreBtn('file|' + e.name)}</div>`; };
  const kids = sortedKids(d, s);
  return `<div class="fhead"><span></span>${head('name', 'Name')}${head('size', 'Size', ' r')}${head('time', 'Changed')}<span></span></div>`
    + (kids.length ? kids.map(line).join('') : '<div class="fempty">This folder is empty</div>');
}

// a thing's menu: what can be done to it
function fileMenu(menu) {
  const name = menu.slice('file|'.length), e = stickEntry(name); if (!e) return [];
  const armed = ui.confirm === 'fdel|' + name;
  return [...(fileKind(e) === 'update' ? [{ name: 'Install', note: 'Asks first; the meter restarts with it', act: 'set:files:install|' + name }] : []),
    { name: 'Rename', act: 'set:files:rename|' + name },
    { name: armed ? 'Tap again to delete' : 'Delete', act: 'set:arm:fdel|' + name,
      note: e.dir ? (e.kids.length ? `With the ${countText(deepCount(e))} in it` : 'It is empty') : 'From the stick, for good' }];
}
