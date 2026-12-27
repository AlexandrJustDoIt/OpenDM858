#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""The DM858 panel's gamma tables for the display controller (TCON-LCD0), from the measurements in measurements.json.

Every grey goes on a white point and on a power law from the panel's black to the brightest white the panel makes
at that white point. The channels add (checked: the greys predicted from the red, green and blue ramps match the
measured greys within 1.5 % in Y); each channel's amount at a level is the projection of its XYZ on its full-drive
XYZ, interpolated between the measured levels along the fine grey curve. docs/components/LCD.md has the method and
the measured results of each table.

    gamma.py [WHITE]          print the table for WHITE (default: the one in use) and what it predicts
    gamma.py --write DTS      write the tables into the DTS: the one in use as allwinner,gamma-table, the others
                              in comments beside it
"""
import json, os, re, sys

# The white points: None keeps the panel's own white (every channel at full drive) and gives the greys its colour; the
# others aim at a chromaticity. D65 is x 0.3127, y 0.3290 and D75 (7500 K) x 0.2990, y 0.3149: a table aimed at D65
# measured 0.0013 and 0.0010 low in x and y, so both aims are that much higher.
WHITES = {
    "native": (None, "the panel's own white"),
    "7500k": ((0.3003, 0.3159), "7500 K (D75: x 0.2990, y 0.3149)"),
    "d65": ((0.3140, 0.3300), "D65 (6500 K: x 0.3127, y 0.3290)"),
}
IN_USE = "native"
GAMMA = 2.2
LEVELS = [0, 16, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240, 255]

here = os.path.dirname(os.path.abspath(__file__))
data = json.load(open(os.path.join(here, "measurements.json")))
xyz, grey = data["xyz"], {int(k): v for k, v in data["grey_y"].items()}
black = [(a + b) / 2 for a, b in zip(xyz["black"], xyz["black2"])]


def sub(v):
    return [a - b for a, b in zip(v, black)]


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def xy(v):
    return v[0] / sum(v), v[1] / sum(v)


full = {c: sub(xyz[f"{c}255"]) for c in "rgb"}
amount = {c: {0: 0.0, **{v: dot(sub(xyz[f"{c}{v}"]), full[c]) / dot(full[c], full[c]) for v in LEVELS[1:]}}
          for c in "rgb"}
fine = sorted((L, y - grey[0]) for L, y in grey.items())


def shape(u):
    for (a, ya), (b, yb) in zip(fine, fine[1:]):
        if a <= u <= b:
            return ya + (yb - ya) * (u - a) / (b - a)
    return fine[-1][1]


def channel(c, u):
    for a, b in zip(LEVELS, LEVELS[1:]):
        if a <= u <= b:
            sa, sb = shape(a), shape(b)
            t = (shape(u) - sa) / (sb - sa) if sb > sa else (u - a) / (b - a)
            return amount[c][a] + t * (amount[c][b] - amount[c][a])
    return 1.0


curve = {c: [channel(c, u) for u in range(256)] for c in "rgb"}


def solve(m, v):
    a, b = [row[:] for row in m], v[:]
    for i in range(3):
        p = max(range(i, 3), key=lambda r: abs(a[r][i]))
        a[i], a[p], b[i], b[p] = a[p], a[i], b[p], b[i]
        for r in range(3):
            if r != i:
                f = a[r][i] / a[i][i]
                a[r] = [x - f * y for x, y in zip(a[r], a[i])]
                b[r] -= f * b[i]
    return [b[i] / a[i][i] for i in range(3)]


M = [[full[c][i] for c in "rgb"] for i in range(3)]


def make(white):
    """the table (256 x [r, g, b] panel levels) for a white point, and the channel scales"""
    aim = WHITES[white][0]
    if aim is None:
        scale = [1.0, 1.0, 1.0]
    else:
        scale = solve(M, [aim[0] / aim[1], 1.0, (1 - aim[0] - aim[1]) / aim[1]])
        scale = [x / max(scale) for x in scale]
    table, last = [], [0, 0, 0]
    for i in range(256):
        want = (i / 255) ** GAMMA
        lv = [max(min(range(256), key=lambda u: abs(curve[c][u] - scale[j] * want)), last[j])
              for j, c in enumerate("rgb")]
        table.append(last := lv)
    return table, scale


def predict(table, i):
    return [black[n] + sum(curve[c][table[i][j]] * full[c][n] for j, c in enumerate("rgb")) for n in range(3)]


def cells(table, indent):
    words = [r << 16 | g << 8 | b for r, g, b in table]
    return "\n".join(indent + " ".join(f"0x{w:06x}" for w in words[k:k + 8]) for k in range(0, 256, 8))


def block(indent="\t\t"):
    """the DTS text: the table in use, then the others commented out"""
    out = [f"{indent}/* the gamma tables: src/kernel/sunxi/panel/gamma.py --write, docs/components/LCD.md */"]
    for name in [IN_USE] + [w for w in WHITES if w != IN_USE]:
        table, _ = make(name)
        head = WHITES[name][1]
        body = f"{indent}allwinner,gamma-table = <\n{cells(table, indent + chr(9))}>;"
        if name == IN_USE:
            out += [f"{indent}/* in use: {head} */", body]
        else:
            out += [f"{indent}/* {head}:", body, f"{indent}*/"]
    out.append(f"{indent}/* end of the gamma tables */")
    return "\n".join(out)


if len(sys.argv) == 3 and sys.argv[1] == "--write":
    dts = open(sys.argv[2]).read()
    pat = re.compile(r"[ \t]*/\* the gamma tables: .*?/\* end of the gamma tables \*/", re.S)
    if len(pat.findall(dts)) != 1:
        sys.exit(f"{sys.argv[2]}: no single block of gamma tables")
    open(sys.argv[2], "w").write(pat.sub(lambda m: block(), dts))
    print(f"{sys.argv[2]}: the gamma tables written, {WHITES[IN_USE][1]} in use")
else:
    name = sys.argv[1] if len(sys.argv) > 1 else IN_USE
    table, scale = make(name)
    w = predict(table, 255)
    print(f"{WHITES[name][1]}: channel scales r {scale[0]:.4f} g {scale[1]:.4f} b {scale[2]:.4f}; white Y {w[1]:.1f} "
          f"x {xy(w)[0]:.4f} y {xy(w)[1]:.4f}; levels used r {len(set(t[0] for t in table))} "
          f"g {len(set(t[1] for t in table))} b {len(set(t[2] for t in table))}")
    for i in (16, 32, 64, 128, 192, 255):
        p = predict(table, i)
        print(f"  grey {i:3d}: Y {p[1]:7.2f} (gamma {black[1] + (w[1] - black[1]) * (i / 255) ** GAMMA:7.2f}) "
              f"x {xy(p)[0]:.4f} y {xy(p)[1]:.4f}  levels {table[i]}")
    print(cells(table, "\t\t\t"))
