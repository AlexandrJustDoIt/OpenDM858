#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later

"""Builds OpenDM858 Segments from DSEG7 Classic Bold Italic: every pattern of the seven segments as one character.

The character U+E000 + bits lights the segments whose bits are set: a 1 (top), b 2 (upper right), c 4 (lower right),
d 8 (bottom), e 16 (lower left), f 32 (upper left), g 64 (middle). Each segment is DSEG7's own, cut from its 8, and
every character is an 8 wide with DSEG7's line, so a pattern stands in a read-out's cell where a digit would.

DSEG reserves its name (SIL Open Font License 1.1): this modified version carries another, keeps DSEG's copyright
notice and goes under the same licence.

    pip install fonttools
    cd src/app/meter/ui/fonts
    python3 ../../tools/segments-font.py DSEG7Classic-BoldItalic.ttf OpenDM858Segments-BoldItalic.ttf
"""

import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont, newTable

FAMILY = "OpenDM858 Segments"
STYLE = "Bold Italic"
FIRST = 0xE000
# 2026-12-20 00:00 UTC in the font's seconds since 1904: the same build makes the same file
STAMP = 3849206400


def outlines(font):
    """The 8's contours as point lists."""
    glyf = font["glyf"]
    eight = glyf[font.getBestCmap()[ord("8")]]
    coords, ends, flags = eight.getCoordinates(glyf)
    if not all(f & 1 for f in flags):
        sys.exit("the 8 has curves: segments.py expects straight edges")
    out, start = [], 0
    for end in ends:
        out.append([tuple(coords[i]) for i in range(start, end + 1)])
        start = end + 1
    if len(out) != 7:
        sys.exit(f"the 8 has {len(out)} contours, not 7")
    return out


def named(contours):
    """Segment letter -> contour, by where each lies: the three wider than tall are a, g and d from the top; the four
    others pair up above and below the middle, left and right."""
    def box(c):
        xs, ys = [p[0] for p in c], [p[1] for p in c]
        return min(xs), min(ys), max(xs), max(ys)

    def centre(c):
        x0, y0, x1, y1 = box(c)
        return (x0 + x1) / 2, (y0 + y1) / 2

    wide = sorted((c for c in contours if box(c)[2] - box(c)[0] > box(c)[3] - box(c)[1]), key=lambda c: centre(c)[1])
    tall = [c for c in contours if box(c)[2] - box(c)[0] <= box(c)[3] - box(c)[1]]
    if len(wide) != 3 or len(tall) != 4:
        sys.exit("the 8's segments are not three across and four up")
    d, g, a = wide
    mid = centre(g)[1]
    upper = sorted((c for c in tall if centre(c)[1] > mid), key=lambda c: centre(c)[0])
    lower = sorted((c for c in tall if centre(c)[1] <= mid), key=lambda c: centre(c)[0])
    f, b = upper
    e, c = lower
    return {"a": a, "b": b, "c": c, "d": d, "e": e, "f": f, "g": g}


def main(src_path, out_path):
    src = TTFont(src_path)
    segs = named(outlines(src))
    advance = src["hmtx"][src.getBestCmap()[ord("8")]][0]
    order = [".notdef"] + [f"uni{FIRST + m:04X}" for m in range(128)]
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    for m in range(128):
        pen = TTGlyphPen(None)
        for bit, letter in enumerate("abcdefg"):
            if m >> bit & 1:
                pts = segs[letter]
                pen.moveTo(pts[0])
                for p in pts[1:]:
                    pen.lineTo(p)
                pen.closePath()
        glyphs[f"uni{FIRST + m:04X}"] = pen.glyph()

    fb = FontBuilder(src["head"].unitsPerEm, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap({FIRST + m: f"uni{FIRST + m:04X}" for m in range(128)})
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({
        n: (advance if n != ".notdef" else 0, glyphs[n].xMin if glyphs[n].numberOfContours else 0) for n in order
    })
    hhea = src["hhea"]
    fb.setupHorizontalHeader(ascent=hhea.ascent, descent=hhea.descent, lineGap=hhea.lineGap,
                             caretSlopeRise=hhea.caretSlopeRise, caretSlopeRun=hhea.caretSlopeRun)
    os2 = src["OS/2"]
    fb.setupOS2(version=os2.version, usWeightClass=os2.usWeightClass, fsSelection=os2.fsSelection, achVendID="    ",
                sTypoAscender=os2.sTypoAscender, sTypoDescender=os2.sTypoDescender, sTypoLineGap=os2.sTypoLineGap,
                usWinAscent=os2.usWinAscent, usWinDescent=os2.usWinDescent, fsType=0)
    fb.setupPost(italicAngle=src["post"].italicAngle, keepGlyphNames=False)
    fb.setupNameTable({
        "copyright": 'Copyright (c) 2017, keshikan (http://www.keshikan.net), with Reserved Font Name "DSEG". '
                     "Copyright (C) 2026 OpenDM858.",
        "familyName": FAMILY,
        "styleName": STYLE,
        "uniqueFontIdentifier": f"{FAMILY} {STYLE}",
        "fullName": f"{FAMILY} {STYLE}",
        "psName": FAMILY.replace(" ", "") + "-" + STYLE.replace(" ", ""),
        "version": "Version 1.000",
        "description": "Every pattern of the seven segments: U+E000 plus the lit segments' bits (a 1, b 2, c 4, d 8, "
                       "e 16, f 32, g 64), each cut from DSEG7 Classic Bold Italic's 8.",
        "licenseDescription": "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
        "licenseInfoURL": "https://openfontlicense.org",
    })
    # DSEG7 asks for smoothing and no grid-fitting at every size: the same, so a pattern renders as its digits do
    gasp = newTable("gasp")
    gasp.gaspRange = dict(src["gasp"].gaspRange)
    fb.font["gasp"] = gasp
    # and DSEG7's other switches for the rasterizers: its header flags, control values and interpreter limits
    cvt = newTable("cvt ")
    cvt.values = src["cvt "].values
    fb.font["cvt "] = cvt
    for f in ("maxZones", "maxTwilightPoints", "maxStorage", "maxFunctionDefs", "maxInstructionDefs",
              "maxStackElements", "maxSizeOfInstructions"):
        setattr(fb.font["maxp"], f, getattr(src["maxp"], f))
    head = fb.font["head"]
    head.flags = src["head"].flags
    head.lowestRecPPEM = src["head"].lowestRecPPEM
    head.macStyle = src["head"].macStyle
    head.created = head.modified = STAMP
    fb.font.recalcTimestamp = False
    fb.save(out_path)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
