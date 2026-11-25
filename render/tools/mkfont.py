#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""mkfont.py: render the UI font atlas (assets/font.bin) from Roboto (tools/fonts, Apache License 2.0, see
tools/fonts/LICENSE-Roboto.txt) and the stock meter's digit font rigol.ttf (RIGOL's, copied from the device
firmware into tools/fonts and not committed - it is not redistributable). Glyphs: ASCII 32..126 plus a few
symbols, each an 8-bit alpha bitmap with metrics relative to the baseline.

Format: "ODMF", u16 font count, then per font: <HHHHI size ascent descent nglyphs alphalen>, nglyphs records
<IhhhhhhI cp w h x0 y0 adv 0 off>, alpha bytes."""
import os, struct, sys
from PIL import ImageFont, Image, ImageDraw
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fonts")
# (field name in font.rs, ttf file, pixel size); order = order in Fonts::load
FONTS = [("s", "Roboto-Regular.ttf", 12), ("sb", "Roboto-Medium.ttf", 12), ("m", "Roboto-Regular.ttf", 14),
         ("mb", "Roboto-Medium.ttf", 14), ("l", "Roboto-Regular.ttf", 20), ("lb", "Roboto-Medium.ttf", 18),
         ("xl", "Roboto-Regular.ttf", 26), ("big", "Roboto-Regular.ttf", 64), ("huge", "Roboto-Regular.ttf", 96),
         ("xhuge", "Roboto-Regular.ttf", 128), ("mega", "Roboto-Regular.ttf", 192),
         ("seg", "rigol.ttf", 256)]
EXTRA = ["µ", "±", "°", "Ω", "×", "Δ", "²", "·", "σ", "…"]  # µ ± ° Ω × Δ ² · σ …
CHARS = [chr(c) for c in range(32, 127)] + EXTRA
blob = bytearray(b"ODMF") + struct.pack("<H", len(FONTS))
for name, ttf, size in FONTS:
    f = ImageFont.truetype(os.path.join(HERE, ttf), size)
    asc, desc = f.getmetrics()
    data = bytearray(); glyphs = []
    for ch in CHARS:
        adv = round(f.getlength(ch))
        x0, y0, x1, y1 = f.getbbox(ch, anchor="ls")          # relative to (left, baseline)
        w, h = max(0, x1 - x0), max(0, y1 - y0)
        off = len(data)
        if w and h:
            im = Image.new("L", (w, h), 0)
            ImageDraw.Draw(im).text((-x0, -y0), ch, font=f, fill=255, anchor="ls")
            data += im.tobytes()
        glyphs.append((ord(ch), w, h, x0, y0, adv, off))
    blob += struct.pack("<HHHHI", size, asc, desc, len(glyphs), len(data))
    for g in glyphs:
        blob += struct.pack("<IhhhhhhI", g[0], g[1], g[2], g[3], g[4], g[5], 0, g[6])
    blob += data
open(sys.argv[1], "wb").write(blob)
print("font atlas written", sys.argv[1], len(blob), "bytes")
