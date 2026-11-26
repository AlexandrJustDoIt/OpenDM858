#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""mkfont.py: render the UI font atlas (assets/font.bin) from the fonts of tools/fonts.

Roboto (Apache License 2.0, see tools/fonts/LICENSE-Roboto.txt) draws the UI; the value faces draw
the big digits: rigol.ttf is the stock meter's font (RIGOL's asset, copied from the device
firmware) and the candidates next to it come from the user's collection. None of them is committed
(see .gitignore). Glyphs: ASCII 32..126 plus a few symbols on the UI faces, the digit characters on
the value faces, each an 8-bit alpha bitmap with metrics relative to the baseline.

Format: "ODMF", u16 font count, then per font: u8 namelen + the name, <HHHHI size ascent descent
nglyphs alphalen>, nglyphs records <IhhhhhhI cp w h x0 y0 adv 0 off>, alpha bytes. The first 11
faces are the UI fonts (the order in Fonts::load), the rest are the value fonts of the picker."""
import os, struct, sys
from PIL import ImageFont, Image, ImageDraw
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fonts")
# (name in the picker, ttf file, pixel size, charset); the 11 UI faces first (their names are the
# fields of Fonts::load), then the value faces of the picker
FONTS = [("s", "Roboto-Regular.ttf", 12, "ui"), ("sb", "Roboto-Medium.ttf", 12, "ui"),
         ("m", "Roboto-Regular.ttf", 14, "ui"), ("mb", "Roboto-Medium.ttf", 14, "ui"),
         ("l", "Roboto-Regular.ttf", 20, "ui"), ("lb", "Roboto-Medium.ttf", 18, "ui"),
         ("xl", "Roboto-Regular.ttf", 26, "ui"), ("big", "Roboto-Regular.ttf", 64, "ui"),
         ("huge", "Roboto-Regular.ttf", 96, "ui"), ("xhuge", "Roboto-Regular.ttf", 128, "ui"),
         ("mega", "Roboto-Regular.ttf", 192, "ui"),
         ("Stock", "rigol.ttf", 256, "val"),
         ("System", "Roboto-Regular.ttf", 256, "val"),
         ("System Bold", "Roboto-Medium.ttf", 256, "val"),
         ("Default", "Roboto-Regular.ttf", 256, "val"),
         ("Stencil", "StencilSans Bold.ttf", 256, "val"),
         ("Baksheesh", "Baksheesh italic.ttf", 256, "val"),
         ("City", "CityDBol.ttf", 256, "val"),
         ("Oversteer", "UnsteadyOversteer Regular.ttf", 256, "val"),
         ("Adelon", "AdelonOutline Bold.ttf", 256, "val"),
         ("Charter", "Charter ITC Bold Italic.ttf", 256, "val"),
         ("Koblenz", "KoblenzSerial Heavy Italic.ttf", 256, "val"),
         ("Pasadena", "PasadenaSerial Heavy Italic.ttf", 256, "val"),
         ("Audimat", "AUdimat Bold Italic.ttf", 256, "val"),
         ("Scriptek", "Scriptek Italic LET Plain.1.0.ttf", 256, "val"),
         ("Pfuk", "Pfuk bolditalic.ttf", 256, "val")]
EXTRA = ["µ", "±", "°", "Ω", "×", "Δ", "²", "·", "σ", "…", "−", "–", "—"]  # µ ± ° Ω × Δ ² · σ … − – —
UI_CHARS = [chr(c) for c in range(32, 127)] + EXTRA
VAL_CHARS = list(" 0123456789.-+?EeOoLl")  # what a reading can show
blob = bytearray(b"ODMF") + struct.pack("<H", len(FONTS))
for name, ttf, size, chars in FONTS:
    f = ImageFont.truetype(os.path.join(HERE, ttf), size)
    asc, desc = f.getmetrics()
    data = bytearray(); glyphs = []
    for ch in UI_CHARS if chars == "ui" else VAL_CHARS:
        adv = round(f.getlength(ch))
        x0, y0, x1, y1 = f.getbbox(ch, anchor="ls")          # relative to (left, baseline)
        w, h = max(0, x1 - x0), max(0, y1 - y0)
        off = len(data)
        if w and h:
            im = Image.new("L", (w, h), 0)
            ImageDraw.Draw(im).text((-x0, -y0), ch, font=f, fill=255, anchor="ls")
            data += im.tobytes()
        glyphs.append((ord(ch), w, h, x0, y0, adv, off))
    blob += struct.pack("<B", len(name)) + name.encode()
    blob += struct.pack("<HHHHI", size, asc, desc, len(glyphs), len(data))
    for g in glyphs:
        blob += struct.pack("<IhhhhhhI", g[0], g[1], g[2], g[3], g[4], g[5], 0, g[6])
    blob += data
open(sys.argv[1], "wb").write(blob)
print("font atlas written", sys.argv[1], len(blob), "bytes,", len(FONTS), "faces")
