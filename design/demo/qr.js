// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later
//
// A QR code for a short text: version 3 (29 x 29 modules), error correction M, byte mode. One Reed-Solomon block of
// 44 data and 26 check bytes holds up to 42 bytes of text, enough for the remote page's address.
// QR.matrix(text): rows of booleans (true is dark). QR.svg(text, px): the code on white with its four quiet modules.
const QR = (() => {
  const N = 29, DATA = 44, EC = 26;
  // GF(256) multiplication, the field's polynomial x^8 + x^4 + x^3 + x^2 + 1
  const mul = (x, y) => { let z = 0; for (let i = 7; i >= 0; i--) { z = (z << 1) ^ ((z >>> 7) * 0x11D); z ^= ((y >>> i) & 1) * x; } return z; };
  // the generator polynomial (its leading 1 left out), and a message's remainder by it: the check bytes
  const divisor = (() => {
    const r = new Array(EC).fill(0); r[EC - 1] = 1;
    for (let i = 0, root = 1; i < EC; i++, root = mul(root, 2)) for (let j = 0; j < EC; j++) { r[j] = mul(r[j], root); if (j + 1 < EC) r[j] ^= r[j + 1]; }
    return r;
  })();
  const remainder = data => { const r = new Array(EC).fill(0); for (const b of data) { const f = b ^ r.shift(); r.push(0); divisor.forEach((c, i) => { r[i] ^= mul(c, f); }); } return r; };

  // the 70 bytes: mode (byte), length, the text, a terminator, padding to 44, then the 26 check bytes
  function codewords(text) {
    const bytes = [...new TextEncoder().encode(text)];
    if (bytes.length > DATA - 2) throw new Error('QR: the text is longer than 42 bytes');
    const bits = [], put = (v, n) => { for (let i = n - 1; i >= 0; i--) bits.push((v >>> i) & 1); };
    put(4, 4); put(bytes.length, 8); bytes.forEach(b => put(b, 8));
    put(0, Math.min(4, DATA * 8 - bits.length));
    while (bits.length % 8) bits.push(0);
    const data = [];
    for (let i = 0; i < bits.length; i += 8) data.push(bits.slice(i, i + 8).reduce((a, b) => a << 1 | b, 0));
    for (let pad = 0xEC; data.length < DATA; pad ^= 0xEC ^ 0x11) data.push(pad);
    return data.concat(remainder(data));
  }

  function matrix(text) {
    const m = Array.from({ length: N }, () => new Array(N).fill(false)), fn = Array.from({ length: N }, () => new Array(N).fill(false));
    const set = (x, y, dark) => { m[y][x] = dark; fn[y][x] = true; };   // a function module: not data, never masked
    for (let i = 0; i < N; i++) { set(6, i, i % 2 === 0); set(i, 6, i % 2 === 0); }   // the timing lines
    // the three finders, each with its light separator
    for (const [cx, cy] of [[3, 3], [N - 4, 3], [3, N - 4]]) for (let dy = -4; dy <= 4; dy++) for (let dx = -4; dx <= 4; dx++) {
      const x = cx + dx, y = cy + dy, d = Math.max(Math.abs(dx), Math.abs(dy));
      if (x >= 0 && x < N && y >= 0 && y < N) set(x, y, d !== 2 && d !== 4);
    }
    // version 3 has one alignment mark, centred on 22, 22
    for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) set(22 + dx, 22 + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
    // the format: error correction M (00) and the mask, with a BCH code, twice; and the module that is always dark
    const format = mask => {
      let rem = mask;
      for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
      const bits = (mask << 10 | rem) ^ 0x5412, bit = i => ((bits >>> i) & 1) !== 0;
      for (let i = 0; i <= 5; i++) set(8, i, bit(i));
      set(8, 7, bit(6)); set(8, 8, bit(7)); set(7, 8, bit(8));
      for (let i = 9; i < 15; i++) set(14 - i, 8, bit(i));
      for (let i = 0; i < 8; i++) set(N - 1 - i, 8, bit(i));
      for (let i = 8; i < 15; i++) set(8, N - 15 + i, bit(i));
      set(8, N - 8, true);
    };
    format(0);   // reserves its modules
    // the bytes, most significant bit first, up and down two-module columns from the right; the last 7 modules stay light
    const cw = codewords(text);
    let i = 0;
    for (let right = N - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      for (let vert = 0; vert < N; vert++) for (let j = 0; j < 2; j++) {
        const x = right - j, up = ((right + 1) & 2) === 0, y = up ? N - 1 - vert : vert;
        if (!fn[y][x] && i < cw.length * 8) { m[y][x] = ((cw[i >>> 3] >>> (7 - (i & 7))) & 1) !== 0; i++; }
      }
    }
    const MASK = [(x, y) => (x + y) % 2 === 0, (x, y) => y % 2 === 0, (x, y) => x % 3 === 0, (x, y) => (x + y) % 3 === 0,
      (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0, (x, y) => x * y % 2 + x * y % 3 === 0,
      (x, y) => (x * y % 2 + x * y % 3) % 2 === 0, (x, y) => ((x + y) % 2 + x * y % 3) % 2 === 0];
    const apply = k => { for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) if (!fn[y][x] && MASK[k](x, y)) m[y][x] = !m[y][x]; };
    // the standard's penalty: long runs, 2 x 2 blocks, finder look-alikes, and an uneven share of dark modules
    const penalty = () => {
      let p = 0;
      const add = (run, h) => { if (h[0] === 0) run += N; h.pop(); h.unshift(run); };
      const count = h => { const n = h[1], core = n > 0 && h[2] === n && h[3] === n * 3 && h[4] === n && h[5] === n;
        return (core && h[0] >= n * 4 && h[6] >= n ? 1 : 0) + (core && h[6] >= n * 4 && h[0] >= n ? 1 : 0); };
      const line = get => {
        let colour = false, run = 0; const h = [0, 0, 0, 0, 0, 0, 0];
        for (let k = 0; k < N; k++) {
          if (get(k) === colour) { run++; if (run === 5) p += 3; else if (run > 5) p++; }
          else { add(run, h); if (!colour) p += count(h) * 40; colour = get(k); run = 1; }
        }
        if (colour) { add(run, h); run = 0; }
        run += N; add(run, h); p += count(h) * 40;
      };
      for (let y = 0; y < N; y++) line(x => m[y][x]);
      for (let x = 0; x < N; x++) line(y => m[y][x]);
      for (let y = 0; y < N - 1; y++) for (let x = 0; x < N - 1; x++) if (m[y][x] === m[y][x + 1] && m[y][x] === m[y + 1][x] && m[y][x] === m[y + 1][x + 1]) p += 3;
      let dark = 0; for (const row of m) for (const c of row) if (c) dark++;
      return p + (Math.ceil(Math.abs(dark * 20 - N * N * 10) / (N * N)) - 1) * 10;
    };
    let best = 0, bestP = Infinity;
    for (let k = 0; k < 8; k++) { apply(k); format(k); const p = penalty(); if (p < bestP) { bestP = p; best = k; } apply(k); }
    apply(best); format(best);
    return m;
  }

  // dark modules as one path on a white square, four light modules around the code; px a multiple of 37 keeps them sharp
  function svg(text, px) {
    const m = matrix(text), q = 4, n = N + 2 * q;
    let d = '';
    for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) if (m[y][x]) d += `M${x + q} ${y + q}h1v1h-1z`;
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${px}" height="${px}" viewBox="0 0 ${n} ${n}" shape-rendering="crispEdges" role="img" aria-label="QR code: ${text}"><rect width="${n}" height="${n}" fill="#fff"/><path d="${d}" fill="#000"/></svg>`;
  }
  return { matrix, svg, codewords, N };
})();
