#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""The front end's schematic and its check.

frontend.json is the record of the DM858's analog front end as traced on a board; its "schematic" is the drawing as
parts and wires, each with its evidence. This script
  --write   draws frontend.svg from it;
  --check   fails when frontend.svg is not the drawing the file gives, or when what the file says the stock writes
            for a range (its stock_byte, or its byte) is not in the stock's table
            (src/app/hal/src/dm858/stock_config.rs).
"""
import json
import pathlib
import re
import sys
from xml.sax.saxutils import escape

HERE = pathlib.Path(__file__).resolve().parent
DATA = HERE / "frontend.json"
SVG = HERE / "frontend.svg"
STOCK = HERE.parent.parent / "src" / "app" / "hal" / "src" / "dm858" / "stock_config.rs"
INK = "#1b1b1f"
# traced or measured: a solid line; inferred: dashed
LINE = {"traced": 'stroke-width="1.8"', "measured": 'stroke-width="1.8"', "inferred": 'stroke-width="1.2" stroke-dasharray="5 4"'}
# a two-pole changeover relay's body, and where its pins end, from the body's top left corner; common on the left,
# the normally closed and normally open sides on the right, the coil below
DPDT_W, DPDT_H, STUB = 180, 270, 24
DPDT_PINS = {"3": (-STUB, 70), "2": (DPDT_W + STUB, 46), "4": (DPDT_W + STUB, 94),
             "6": (-STUB, 160), "7": (DPDT_W + STUB, 136), "5": (DPDT_W + STUB, 184),
             "1": (-STUB, 232), "8": (DPDT_W + STUB, 232)}


def pins_of(items):
    """The named points of a drawing: every relay pin as "RL1.3"; a wire may name them in place of coordinates."""
    return {f'{it["id"]}.{pin}': (it["at"][0] + dx, it["at"][1] + dy)
            for it in items if it["t"] == "dpdt" for pin, (dx, dy) in DPDT_PINS.items()}


def stroke(ev, fill="none"):
    return f'stroke="{INK}" fill="{fill}" stroke-linecap="round" stroke-linejoin="round" {LINE[ev]}'


def label(x, y, s, size=12, anchor="start", dim=False, bold=False):
    return (f'<text x="{x}" y="{y}" font-size="{size}" text-anchor="{anchor}" fill="{"#5c5c66" if dim else INK}"'
            f'{" font-weight=\"600\"" if bold else ""}>{escape(s)}</text>')


def dpdt(it):
    x, y = it["at"]
    term = lambda px, py: f'<circle cx="{px}" cy="{py}" r="3.4" fill="#fff" stroke="{INK}" stroke-width="1.6"/>'
    line = lambda x1, y1, x2, y2, extra='stroke-width="1.6"': f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{INK}" stroke-linecap="round" {extra}/>'
    out = f'<rect x="{x}" y="{y}" width="{DPDT_W}" height="{DPDT_H}" rx="6" fill="#f6f6f8" stroke="{INK}" stroke-width="1.4"/>'
    out += label(x, y - 26, it["label"], 15, "start", bold=True) + label(x, y - 9, it["note"], 11, "start", dim=True)
    for common, nc, no in (("3", "2", "4"), ("6", "7", "5")):
        (cx, cy), (ux, uy), (dx, dy) = ((x + px, y + py) for px, py in (DPDT_PINS[common], DPDT_PINS[nc], DPDT_PINS[no]))
        inner_c, inner_t = x + 52, x + DPDT_W - 52
        out += line(cx, cy, inner_c, cy) + line(ux, uy, inner_t, uy) + line(dx, dy, inner_t, dy)
        out += line(inner_c, cy, inner_t - 4, uy + 3, 'stroke-width="2.4"')   # the lever, resting on the normally closed side
        out += term(inner_c, cy) + term(inner_t, uy) + term(inner_t, dy) + term(cx, cy) + term(ux, uy) + term(dx, dy)
        out += label(cx + 4, cy - 9, common, 13, "middle", bold=True) + label(ux - 4, uy - 9, nc, 13, "middle", bold=True) + label(dx - 4, dy - 9, no, 13, "middle", bold=True)
        out += label(inner_t + 10, uy - 7, "NC", 10, "start", dim=True) + label(inner_t + 10, dy + 15, "NO", 10, "start", dim=True)
        out += label(inner_c - 6, cy + 17, "common", 10, "end", dim=True)
    (ax, ay), (bx, by) = ((x + px, y + py) for px, py in (DPDT_PINS["1"], DPDT_PINS["8"]))
    mid = x + DPDT_W / 2
    out += line(ax, ay, mid - 34, ay) + line(mid + 34, by, bx, by)
    out += f'<rect x="{mid - 34}" y="{ay - 13}" width="68" height="26" fill="#fff" stroke="{INK}" stroke-width="1.6"/>' + label(mid, ay + 4, "coil", 11, "middle")
    out += line(mid, ay - 13, mid, y + 58, 'stroke-width="1" stroke-dasharray="3 4"')   # the coil moves both levers
    out += term(ax, ay) + term(bx, by) + label(ax + 4, ay - 9, "1", 13, "middle", bold=True) + label(bx - 4, by - 9, "8", 13, "middle", bold=True)
    return out


def draw(it, named=None):
    t = it["t"]
    if t == "dpdt":
        return dpdt(it)
    if t == "text":
        return label(*it["at"], it["text"], it["size"], it["anchor"], it["dim"], it["bold"])
    if t == "wire":
        pts = " ".join(f"{x},{y}" for x, y in (named[q] if isinstance(q, str) else q for q in it["pts"]))
        dots = "".join(f'<circle cx="{x}" cy="{y}" r="3.2" fill="{INK}"/>' for x, y in it["dots"])
        return f'<polyline points="{pts}" {stroke(it["ev"])}/>' + dots
    if t == "jack":
        x, y = it["at"]
        return (f'<circle cx="{x}" cy="{y}" r="12" fill="#fff" stroke="{INK}" stroke-width="2"/>'
                f'<circle cx="{x}" cy="{y}" r="4" fill="{INK}"/>' + label(x, y - 20, it["label"], 13, "middle", bold=True))
    if t == "switch":   # a contact, drawn open: two terminals and a lever from the first
        (ax, ay), (bx, by) = it["a"], it["b"]
        out = (f'<circle cx="{ax}" cy="{ay}" r="3" fill="#fff" stroke="{INK}" stroke-width="1.4"/>'
               f'<circle cx="{bx}" cy="{by}" r="3" fill="#fff" stroke="{INK}" stroke-width="1.4"/>'
               f'<line x1="{ax + 3}" y1="{ay - 1}" x2="{bx - 6}" y2="{by - 14}" {stroke(it["ev"])}/>')
        out += label((ax + bx) / 2, ay + 18, it["label"], 12, "middle", bold=True)
        if it["note"]:
            out += label((ax + bx) / 2, ay + 32, it["note"], 11, "middle", dim=True)
        return out
    if t == "changeover":   # a common terminal and two throws; the lever rests between them
        (cx, cy), (ux, uy), (dx, dy) = it["c"], it["up"], it["down"]
        out = "".join(f'<circle cx="{x}" cy="{y}" r="3" fill="#fff" stroke="{INK}" stroke-width="1.4"/>' for x, y in ((cx, cy), (ux, uy), (dx, dy)))
        out += f'<line x1="{cx + 3}" y1="{cy}" x2="{ux - 12}" y2="{(uy + cy) / 2 - 2}" {stroke(it["ev"])}/>'
        out += label(ux - 6, uy - 8, it["up_label"], 11, "end", dim=True) + label(dx - 6, dy + 16, it["down_label"], 11, "end", dim=True)
        out += label(cx + 4, dy + 34, it["label"], 12, "start", bold=True)
        if "pins" in it:   # the relay's pin numbers at its terminals: common, the normally closed side (up), the normally open side
            pc, pu, pd = it["pins"]
            out += label(cx, cy + 16, pc, 10, "middle") + label(ux + 8, uy + 4, pu, 10, "start") + label(dx + 8, dy + 4, pd, 10, "start")
        return out
    if t == "resistor":
        (ax, ay), (bx, by) = it["a"], it["b"]
        mid = (ax + bx) / 2
        return (f'<polyline points="{ax},{ay} {mid - 20},{ay}" {stroke(it["ev"])}/><polyline points="{mid + 20},{by} {bx},{by}" {stroke(it["ev"])}/>'
                f'<rect x="{mid - 20}" y="{ay - 6}" width="40" height="12" {stroke(it["ev"], "#fff")}/>' + label(mid, ay - 11, it["label"], 11, "middle"))
    if t == "capacitor":
        (ax, ay), (bx, by) = it["a"], it["b"]
        mid = (ax + bx) / 2
        return (f'<polyline points="{ax},{ay} {mid - 4},{ay}" {stroke(it["ev"])}/><polyline points="{mid + 4},{by} {bx},{by}" {stroke(it["ev"])}/>'
                f'<line x1="{mid - 4}" y1="{ay - 10}" x2="{mid - 4}" y2="{ay + 10}" stroke="{INK}" stroke-width="2"/>'
                f'<line x1="{mid + 4}" y1="{ay - 10}" x2="{mid + 4}" y2="{ay + 10}" stroke="{INK}" stroke-width="2"/>' + label(mid, ay - 16, it["label"], 11, "middle", dim=True))
    if t == "box":
        x, y, w, h = it["at"]
        out = f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="4" fill-opacity="0.75" {stroke(it["ev"], "#f4f4f8")}/>'
        out += label(x + 10, y + 17, it["title"], 12, bold=True)
        return out + "".join(label(x + 10, y + 34 + 16 * i, line, 11) for i, line in enumerate(it["lines"]))
    if t == "opamp":
        x, y = it["at"]
        return (f'<polygon points="{x - 30},{y - 24} {x - 30},{y + 24} {x + 40},{y}" fill="#fff" stroke="{INK}" stroke-width="1.6"/>'
                + label(x - 24, y - 6, "+", 13) + label(x - 24, y + 14, "-", 13) + label(x - 4, y + 4, it["label"], 11, "middle", bold=True))
    if t == "pin":
        x, y = it["at"]
        left = it["side"] == "left"
        return f'<rect x="{x - 4}" y="{y - 4}" width="8" height="8" fill="{INK}"/>' + label(x + (10 if left else -10), y + 4, it["label"], 11, "start" if left else "end", bold=True)
    raise ValueError(t)


def svg(data, sheet="schematic"):
    w, h = data[sheet]["size"]
    named = pins_of(data[sheet]["items"])
    body = "\n".join(draw(it, named) for it in data[sheet]["items"])
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="Roboto, Arial, sans-serif">\n'
            "<!-- Copyright (C) 2026 OpenDM858\n     SPDX-License-Identifier: GPL-2.0-or-later\n"
            "     Drawn by frontend.py from frontend.json: change that file, not this one. -->\n"
            f'<rect width="{w}" height="{h}" fill="#ffffff"/>\n{body}\n</svg>\n')


def problems(data):
    found = []
    src = STOCK.read_text()
    tables = {name: [int(x, 16) for x in re.findall(r"0x([0-9a-fA-F]{2})", body)]
              for name, body in re.findall(r"pub const (SEL_\w+): \[u8; \d+\]\s*=\s*\[([^\]]*)\]", src)}
    for b in data["bytes"]:
        m = re.fullmatch(r"(SEL_\w+)\[(\d+)\]", b["stock"])
        if not m or m.group(1) not in tables:
            found.append(f'{b["function"]} {b["range"]}: no stock table {b["stock"]}')
            continue
        stock, said = tables[m.group(1)][int(m.group(2))], b.get("stock_byte", b["byte"])
        if stock != int(said, 16):
            found.append(f'{b["function"]} {b["range"]}: {said} here, {stock:02x} in {b["stock"]}')
    return found


def main():
    data = json.loads(DATA.read_text())
    fresh = svg(data)
    if "--write" in sys.argv:
        SVG.write_text(fresh)
        return 0
    found = problems(data)
    if not SVG.exists() or SVG.read_text() != fresh:
        found.append("frontend.svg is not the drawing frontend.json gives: run frontend.py --write")
    for f in found:
        print("frontend:", f)
    if not found:
        print(f'frontend: {len(data["schematic"]["items"])} schematic items, {len(data["traced"])} traces, {len(data["bytes"])} bytes agree')
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
