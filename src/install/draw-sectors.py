#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""draw-sectors.py: draws the maps of the eMMC in docs/images: what lies in which sector and whose it is, what OpenDM858
changes, how the meter starts, and what an update, an install and the boot choice write in which order.

    src/install/draw-sectors.py           write the pictures
    src/install/draw-sectors.py --check   fail if the committed pictures are not the ones this draws (check-layout.sh
                                          runs this, so CI does)

No number is written twice: the partitions come from the table in docs/dm858-storage.md, the loader's two places from
emmc-install.sh, the RAM addresses from layout.env. What Rigol has before the first partition is as read on a DM858.
The parts of OpenDM858's image change their sizes with every build, so those are not drawn. What the meter starts after
a power cut is worked out here from the state each write leaves (`starts`); fuzz-installs.py tries it on the real code.
"""
import html
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..", "..")
IMAGES = os.path.join(ROOT, "docs", "images")
W = 1000
INK, GREY, RULE = "#1f2328", "#57606a", "#d0d7de"
# whose it is: the strong colour, the tint, the name, and its room in a legend
OWNERS = {"ours": ("#0969da", "#d7ebff", "OpenDM858's", 124), "rigol": ("#c65d09", "#ffe6cf", "Rigol's", 92),
          "meter": (GREY, "#e7eaee", "this meter's own data", 172), "free": (RULE, "#ffffff", "empty", 86)}


# --- the numbers ------------------------------------------------------------------------------------------------

def read(rel):
    with open(os.path.join(ROOT, rel)) as f:
        return f.read()


def partitions():
    """{"p10": (name, first sector, last sector)} in the order they lie in; they follow each other without gaps."""
    notes = read("docs/dm858-storage.md")
    number = lambda s: int(s.replace(" ", ""))
    end = number(re.search(r"([\d ]+) sectors of 512 bytes", notes)[1])
    rows = sorted((number(at), p, name) for p, name, at in
                  re.findall(r"^\| (p\d+) \| (\w+) \| ([\d ]+) \|", notes, re.M))
    return {p: (name, at, after - 1) for (at, p, name), after in zip(rows, [r[0] for r in rows[1:]] + [end])}


PARTS = partitions()
FIRST, SPARE, PLACE = (int(re.search(rf"^{k}=(\d+)$", read("src/install/emmc-install.sh"), re.M)[1]) // 512
                       for k in ("FIRST", "SPARE", "PLACE"))
RAM = {k: re.search(rf"^{k}=(0x\w+)", read("src/install/layout.env"), re.M)[1]
       for k in ("KERNEL_ADDR", "INITRD_ADDR", "DTB_ADDR")}
MISC, BOOT, SLOT = (PARTS[p][1] for p in ("p9", "p6", "p10"))


def n(x):
    return f"{x:,}".replace(",", " ")


def span(a, b):
    return f"{n(a)} – {n(b)}" if a != b else n(a)


def size(sectors):
    for unit, name in ((1 << 21, "GiB"), (1 << 11, "MiB"), (2, "KiB")):
        if sectors >= unit:
            return f"{sectors / unit:.3g} {name}"


# --- drawing ----------------------------------------------------------------------------------------------------

class Picture:
    def __init__(self, title, under, owners, writing=False):
        """The card's head: the title, a line under it, and the legend of the owners in the picture."""
        self.out = []
        self.text(24, 34, title, 17, weight=700)
        self.text(24, 55, under, fill=GREY)
        x = 24
        for o in owners:
            self.box(x, 74, 22, 14, o)
            self.text(x + 29, 85, OWNERS[o][2])
            x += OWNERS[o][3]
        if writing:
            self.out.append(f'<rect x="{x}" y="74" width="22" height="14" rx="3" fill="url(#w-meter)"'
                            f' stroke="{GREY}"/>')
            self.text(x + 29, 85, "being written")

    def text(self, x, y, s, px=12, anchor="start", weight=400, fill=INK, mono=False):
        fam = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace" if mono else \
            "-apple-system,Segoe UI,Helvetica,Arial,sans-serif"
        self.out.append(f'<text x="{x:.1f}" y="{y:.1f}" font-family="{fam}" font-size="{px}" font-weight="{weight}"'
                        f' fill="{fill}" text-anchor="{anchor}">{html.escape(s, False)}</text>')

    def path(self, d, stroke=GREY, width=1.4, fill="none", arrow=False, dash=False, opacity=1):
        self.out.append(f'<path d="{d}" fill="{fill}" stroke="{stroke}" stroke-width="{width}"'
                        + (' stroke-dasharray="5 4"' if dash else "") + (' marker-end="url(#a)"' if arrow else "")
                        + (f' opacity="{opacity}"' if opacity != 1 else "") + "/>")

    def box(self, x, y, w, h, owner, *lines, writing=False, px=12, mono=False):
        """A box in its owner's colours, the owner's edge on its left; the first line is the name."""
        strong, tint = OWNERS[owner][:2]
        dash = ' stroke-dasharray="4 3"' if owner == "free" else ""
        self.out.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="3" '
                        f'fill="{f"url(#w-{owner})" if writing else tint}" stroke="{strong}"{dash}/>')
        if owner != "free" and not writing:
            self.out.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="5" height="{h:.1f}" rx="2" fill="{strong}"/>')
        for i, line in enumerate(lines):
            self.text(x + 14, y + h / 2 + 4.2 + 15 * (i - (len(lines) - 1) / 2), line, px if i == 0 else px - 1,
                      weight=600 if i == 0 and len(lines) > 1 else 400, fill=INK if i == 0 else GREY, mono=mono)

    def svg(self, height):
        hatch = "".join(
            f'<pattern id="w-{o}" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">'
            f'<rect width="8" height="8" fill="#ffffff"/><rect width="3" height="8" fill="{strong}" opacity="0.35"/>'
            "</pattern>" for o, (strong, *_) in OWNERS.items() if o != "free")
        return "\n".join([
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{height}" viewBox="0 0 {W} {height}">',
            '<defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">'
            f'<path d="M0 0 L10 5 L0 10 z" fill="{GREY}"/></marker>{hatch}</defs>',
            f'<rect x="0.5" y="0.5" width="{W - 1}" height="{height - 1}" rx="10" fill="#ffffff" stroke="{RULE}"/>',
            *self.out, "</svg>"]) + "\n"


# --- the whole eMMC ---------------------------------------------------------------------------------------------

# partition: whose, what is in it, a second line, what OpenDM858 writes there
CONTENTS = {
    "": ("rigol", "The partition table and the loaders", "the next picture shows each sector", "its loader, 32 KiB"),
    "p2": ("rigol", "Rigol's start picture and fonts", "", ""),
    "p5": ("rigol", "The settings of Rigol's U-Boot", "", ""),
    "p6": ("rigol", "Rigol's kernel", "the first 8 bytes are one of the flags", "8 bytes: a flag"),
    "p7": ("rigol", "Rigol's Android system", "", ""),
    "p8": ("meter", "Settings, of Rigol's software and of ours", "ours are in /data/opendm858", "settings, copies"),
    "p9": ("rigol", "Messages to Rigol's loader", "the first 14 bytes are the other flag", "14 bytes: a flag"),
    "p10": ("ours", "OpenDM858: kernel, system, device tree", "as delivered: Rigol's recovery system", "its image"),
    "p11": ("rigol", "Android's cache", "", ""),
    "p12": ("free", "empty", "", ""),
    "p13": ("free", "empty", "", ""),
    "p14": ("free", "empty", "", ""),
    "p15": ("meter", "Calibration, licence, serial number", "and Rigol's measuring program", ""),
    "p16": ("free", "empty", "", ""),
    "p17": ("rigol", "Rigol's logs", "", ""),
    "p1": ("meter", "Your files", "", "backups, if asked"),
}


def emmc_map():
    rows = [("", "before the first partition", 0, PARTS["p2"][1] - 1)] + [(p, *v) for p, v in PARTS.items()]
    end = rows[-1][3] + 1
    p = Picture("The whole eMMC: what lies in which sector, and whose it is",
                f"A DM858 with OpenDM858 installed: {n(end)} sectors of 512 bytes. The bar on the left is to scale.",
                OWNERS)
    top, pitch, rh, bx, bw, x = 126, 38, 33, 66, 40, 170
    bar = pitch * len(rows) - (pitch - rh)
    y_of = lambda sector: top + bar * sector / end
    for label, at, anchor in (("sectors", x + 226, "middle"), ("size", x + 366, "end"),
                              ("what is in it", x + 386, "start"), ("OpenDM858 writes", x + 676, "start")):
        p.text(at, top - 10, label, 11, anchor, fill=GREY)
    for i, (part, name, a, b) in enumerate(rows):
        owner, what, more, writes = CONTENTS[part]
        strong, tint = OWNERS[owner][:2]
        y, y0, y1 = top + i * pitch, y_of(a), y_of(b + 1)
        p.path(f"M{bx + bw} {y0:.1f} C{bx + bw + 34} {y0:.1f} {x - 34} {y} {x} {y} V{y + rh} C{x - 34} {y + rh}"
               f" {bx + bw + 34} {y1:.1f} {bx + bw} {y1:.1f} Z", RULE, 0.6, "#f6f8fa" if owner == "free" else tint,
               opacity=0.55)
        p.out.append(f'<rect x="{bx}" y="{y0:.2f}" width="{bw}" height="{max(y1 - y0, 0.4):.2f}" fill="{strong}"/>')
        p.box(x, y, W - 24 - x, rh, owner)
        mid = y + rh / 2 + 4
        if part:
            p.text(x + 14, mid, part, 12.5, weight=700)
            p.text(x + 44, mid, name)
        else:
            p.text(x + 14, mid, name)
        p.text(x + 220, mid, n(a), 11, "end", mono=True)
        p.text(x + 227, mid, "–", 11, "middle", mono=True)
        p.text(x + 306, mid, n(b), 11, "end", mono=True)
        p.text(x + 366, mid, size(b + 1 - a), 12, "end")
        p.text(x + 386, mid - (6.5 if more else 0), what, 12, fill=GREY if owner == "free" else INK)
        if more:
            p.text(x + 386, mid + 7, more, 10.5, fill=GREY)
        p.text(x + 676, mid, writes or "nothing", 12, weight=600 if writes else 400, fill=INK if writes else GREY)
        if writes:
            p.out.append(f'<rect x="{x + 660}" y="{mid - 9}" width="9" height="9" rx="1.5"'
                         f' fill="{OWNERS["ours"][0]}"/>')
    for gib in range(0, 30, 5):
        p.text(bx - 8, y_of(gib << 21) + 4, f"{gib} GiB" if gib else "0", 11, "end", fill=GREY)
    y = top + bar + 28
    for i, line in enumerate((
            "p3 is only the frame around p5 to p17: an entry in the partition table. There is no p4.",
            "The eMMC has two more areas of 4 MiB beside these sectors, its own boot areas. Both are empty and switched"
            " off.")):
        p.text(24, y + 16 * i, line, fill=GREY)
    return p.svg(y + 34)


# --- what OpenDM858 changes -------------------------------------------------------------------------------------

def changes():
    p = Picture("What OpenDM858 changes on the eMMC, sector by sector",
                "Two boxes: as Rigol delivers a DM858, and with OpenDM858. One box: the same on both, byte for byte.",
                OWNERS)
    xb, wb, gap = 252, 342, 40
    y = 116

    def head(s):
        nonlocal y
        p.text(24, y + 8, s, 13, weight=700)
        p.text(xb, y + 8, "as Rigol delivers it", 11, fill=GREY)
        p.text(xb + wb + gap, y + 8, "with OpenDM858", 11, fill=GREY)
        y += 19

    def row(a, b, note, before, after=None, h=34):
        """Sectors a to b; `before` and `after` are (owner, line, ...), one box when nothing changes."""
        nonlocal y
        p.text(24, y + h / 2 + (-3 if note else 4), span(a, b), 11.5, mono=True)
        if note:
            p.text(24, y + h / 2 + 11, note, 10.5, fill=GREY)
        if after:
            p.box(xb, y, wb, h, *before)
            p.path(f"M{xb + wb + 6} {y + h / 2} H{xb + wb + gap - 6}", arrow=True)
            p.box(xb + wb + gap, y, wb, h, *after)
        else:
            p.box(xb, y, 2 * wb + gap, h, *before)
        y += h + 5

    def free(a, b, what="empty"):
        nonlocal y
        p.text(24, y + 11, span(a, b), 10.5, fill=GREY, mono=True)
        p.box(xb, y, 2 * wb + gap, 14, "free")
        p.text(xb + 14, y + 10.8, what, 10.5, fill=GREY)
        y += 19

    head("Before the first partition")
    row(0, 13, "", ("rigol", "The partition table: the MBR, and a record for each of p5 to p17"), h=26)
    free(14, FIRST - 1)
    row(FIRST, FIRST + PLACE - 1, "8 KiB: the boot ROM starts this", ("rigol", "Rigol's loader (boot0)"),
        ("ours", "OpenDM858's loader"))
    free(FIRST + PLACE, SPARE - 1)
    row(SPARE, SPARE + PLACE - 1, "128 KiB: or this, if the first is broken",
        ("rigol", "Rigol's loader once more, the same bytes",
         "never replaced: it starts the meter when the place above is only half written"))
    free(SPARE + PLACE, 24511)
    row(24512, 24521, "", ("rigol", "A test pattern, for the timing of the eMMC"), h=26)
    free(24522, 24575)
    row(24576, 26783, "12 MiB", ("rigol", "Rigol's U-Boot, the spare copy"))
    free(26784, 32799)
    row(32800, 35007, "16 MiB", ("rigol", "Rigol's U-Boot: Rigol's loader starts this one"))
    free(35008, 40959)
    row(40960, 41087, "20 MiB", ("rigol", "The names and places of the partitions, four copies",
                                 "Rigol's U-Boot finds p6 and p10 by them"))
    free(41088, PARTS["p2"][1] - 1, "empty up to p2")
    y += 14
    head("In the partitions")
    row(BOOT, BOOT, "p6, its first 8 bytes: a flag", ("rigol", "“ANDROID!”", "the mark of a kernel that can start"),
        ("ours", "“OPEN858!”", "Rigol's U-Boot cannot start this one"))
    row(*PARTS["p8"][1:], "p8, one folder in it", ("free", "nothing"),
        ("ours", "/data/opendm858", "settings, a copy of the calibration, both loaders"))
    row(MISC, MISC, "p9, its first 14 bytes: a flag", ("rigol", "no message", "Rigol's U-Boot starts p6"),
        ("ours", "“boot-recovery”", "Rigol's U-Boot starts p10"))
    row(*PARTS["p10"][1:], "p10, the recovery slot", ("rigol", "Rigol's recovery system"),
        ("ours", "OpenDM858's image", "below, part by part"))
    row(*PARTS["p15"][1:], "p15", ("meter", "This meter's calibration, licence and serial number",
                                   "OpenDM858 reads them and never writes here"))
    p.text(24, y + 14, "p1, p2, p5, p7, p11 to p14, p16 and p17: OpenDM858 changes nothing in them."
           " A backup of p10 that you ask for goes to p1.", fill=GREY)
    y += 46
    p.text(24, y, "Inside p10, and where the loader puts each part in the RAM", 13, weight=700)
    y += 12
    x = 24
    for w, owner, lines, note in (
            (150, "ours", ("Header", "4 sectors"), f"from {n(SLOT)}"),
            (236, "ours", ("Kernel", "with its device tree behind it"), f"to {RAM['KERNEL_ADDR']}"),
            (236, "ours", ("Initramfs", "the whole OpenDM858 system"), f"to {RAM['INITRD_ADDR']}"),
            (160, "ours", ("Device tree", "passed on by our loader"), f"to {RAM['DTB_ADDR']}"),
            (154, "free", ("room to grow",), f"up to {n(PARTS['p10'][2])}")):
        p.box(x, y, w, 42, owner, *lines)
        p.text(x + 6, y + 58, note, 10.5, fill=GREY, mono=True)
        x += w + 4
    return p.svg(y + 78)


# --- how the meter starts ---------------------------------------------------------------------------------------

def start():
    p = Picture("How the meter starts, and from which sectors",
                "The boot ROM is part of the processor and cannot be changed. Everything after it comes from the eMMC.",
                ("ours", "rigol"))
    y_us, y_st, y_usb, h = 122, 268, 392, 62

    def label(x, y, *lines):
        for i, line in enumerate(lines):
            p.text(x, y + 13 * i, line, 11, fill=GREY)

    p.text(107, 142, "Power on", 12.5, "middle", 700)
    p.path("M107 150 V180", arrow=True)
    p.box(24, 184, 166, 78, "meter", "Boot ROM", "starts a loader only when", "its checksum is right,",
          "else the next one")
    # the loaders, and where nothing is left to start
    p.box(376, y_us, 172, h, "ours", "OpenDM858's loader", f"sectors {span(FIRST, FIRST + PLACE - 1)}",
          "sets up the RAM")
    p.box(376, y_st, 172, h, "rigol", "Rigol's loader (boot0)", f"sectors {span(SPARE, SPARE + PLACE - 1)}",
          "sets up the RAM")
    p.box(376, y_usb, 172, 44, "meter", "USB", "waits for a computer")
    p.path(f"M190 212 H214 V{y_us + h / 2} H372", arrow=True)
    label(222, y_us + h / 2 - 7, "1. the first place")
    p.path(f"M190 236 H214 V{y_st + h / 2} H372", arrow=True)
    label(222, y_st + h / 2 - 7, "2. the spare place")
    p.path(f"M107 262 V{y_usb + 22} H372", arrow=True, dash=True)
    label(116, y_usb + 2, "3. neither has a whole loader:", "no install and no update leads here")
    # OpenDM858
    p.box(586, y_us, 172, h, "ours", "p10", f"from sector {n(SLOT)}", "kernel, system, device tree")
    p.path(f"M548 {y_us + h / 2} H582", arrow=True)
    p.box(830, y_us, 146, h, "ours", "OpenDM858", "runs from the RAM")
    p.path(f"M758 {y_us + h / 2} H826", arrow=True)
    # Rigol's
    p.box(586, y_st, 172, h, "rigol", "Rigol's U-Boot", "sector 32 800,", "or its spare at 24 576")
    p.path(f"M548 {y_st + h / 2} H582", arrow=True)
    p.path(f"M672 {y_st} V{y_us + h + 4}", arrow=True)
    label(681, y_st - 48, "p9 says “boot-recovery”", f"in sector {n(MISC)}")
    p.box(830, y_st, 146, h, "rigol", "Rigol's software", "p6: its kernel", "p7, p8, p15: the rest")
    p.path(f"M758 {y_st + h / 2} H826", arrow=True)
    label(764, y_st + h / 2 - 7, "otherwise")
    y = y_usb + 74
    for i, line in enumerate((
            "A DM858 as Rigol delivers it, and one set to start with the stock, has Rigol's loader in both places.",
            "OpenDM858's loader can start nothing but p10. Rigol's U-Boot starts what p9 names, and nothing at all when"
            " that one is broken.",
            "So the image in p10 is only replaced while Rigol's loader is in the first place and p9 does not name p10."
            )):
        p.text(24, y + 16 * i, line, fill=GREY)
    return p.svg(y + 50)


# --- what is written in which order -----------------------------------------------------------------------------

BROKEN = ("free", "")
STOCK_L, OLD_L, NEW_L, OUR_L = (("rigol", "Rigol's loader"), ("ours", "ours, as before"), ("ours", "ours, new"),
                                ("ours", "ours"))
OLD, NEW, OURS = ("ours", "OpenDM858, as before"), ("ours", "OpenDM858, new"), ("ours", "OpenDM858")
ON, OFF = ("ours", "OpenDM858"), ("rigol", "Rigol's software")
RECOVERY = ("rigol", "Rigol's recovery system")
PLACES = {
    "first": ("First place", f"sectors {span(FIRST, FIRST + PLACE - 1)}"),
    "spare": ("Spare place", f"sectors {span(SPARE, SPARE + PLACE - 1)}"),
    "slot": ("p10", f"from sector {n(SLOT)}"),
    "flags": ("Flags", "p9 (14 bytes), p6 (8 bytes)"),
    "files": ("Kept in the meter", "p8, /data/opendm858"),
}


def starts(state):
    """What the meter starts: the boot ROM's rule, then the loader's."""
    loader = state["first"] if state["first"] != BROKEN else state["spare"]
    if loader[0] == "ours" or state["flags"] == ON:
        return state["slot"] if state["slot"][0] == "ours" else None
    return OFF


def writes(state, steps):
    """The single writes of `steps`, [(what, place, new content)]: [(step, place, state before, state after)]. A loader
    and an image go in with their first sector blanked first and written last. The flags are two writes, and Rigol's
    loader goes by the one in p9: the first to OpenDM858, the second to Rigol's software, after p6's."""
    out = []
    for step, (_, place, new) in enumerate(steps):
        each = [new] if place == "files" else [BROKEN, BROKEN, new] if place != "flags" else \
            [state[place] if new == OFF else new, new]
        for content in each:
            after = dict(state, **{place: content})
            out.append((step, place, state, after))
            state = after
    return out


def timeline(p, y, x, cw, state, steps, labels=True):
    """One process from left to right, a column for each write: what every place holds, and what starts after a cut."""
    ws = writes(state, steps)
    cols = len(ws) + 2
    left = lambda k: x + cw * k            # column 0 is before the first write, the last one after them all
    # what is done, over its columns
    for step, (what, place, _) in enumerate(steps):
        mine = [k + 1 for k, w in enumerate(ws) if w[0] == step]
        a, b = left(mine[0]), left(mine[-1] + 1)
        lines = what.split("|")
        for i, line in enumerate(lines):
            p.text((a + b) / 2, y + 28 - 13 * (len(lines) - 1 - i), line, 11, "middle", 600)
        p.path(f"M{a + 3:.1f} {y + 34} H{b - 3:.1f}", GREY, 1.2)
    for k in range(len(ws)):
        p.text(left(k + 1.5), y + 47, str(k + 1), 10.5, "middle", fill=GREY)
    p.text(left(0.5), y + 47, "before", 10.5, "middle", fill=GREY)
    p.text(left(cols - 0.5), y + 47, "after", 10.5, "middle", fill=GREY)
    top = y + 56
    for r, place in enumerate(PLACES):
        ry = top + r * 35
        if labels:
            p.text(24, ry + 12, PLACES[place][0], 12.5, weight=600)
            p.text(24, ry + 25, PLACES[place][1], 10.5, fill=GREY)
        # runs of columns with the same content; the columns that write here are hatched
        runs = []
        for k in range(cols):
            busy = 0 < k <= len(ws) and ws[k - 1][1] == place
            now = ws[-1][3][place] if k == cols - 1 else ws[k - 1][3 if busy else 2][place] if k else state[place]
            if busy:
                now = steps[ws[k - 1][0]][2]
            key = (busy, now, ws[k - 1][0] if busy else None)
            if runs and runs[-1][0] == key:
                runs[-1][2] = k
            else:
                runs.append([key, k, k])
        for (busy, (owner, what), _), a, b in runs:
            w = left(b + 1) - left(a) - 3
            p.box(left(a) + 1.5, ry, w, 29, owner, writing=busy)
            if what and not busy and 6.1 * len(what) + 14 < w:
                p.text(left(a) + 1.5 + w / 2 + 2, ry + 18.5, what, 11.5, "middle")
    # what the meter starts, from the state before each write and after it
    ry = top + len(PLACES) * 35 + 12
    if labels:
        p.text(24, ry + 14, "If the power goes now,", 12.5, weight=700)
        p.text(24, ry + 28, "the meter starts", 12.5, weight=700)
    halves = [starts(state)] * 2 + [starts(w[i]) for w in ws for i in (2, 3)] + [starts(ws[-1][3])] * 2
    a = 0
    for k in range(1, len(halves) + 1):
        if k == len(halves) or halves[k] != halves[a]:
            owner, what = halves[a]
            strong = OWNERS[owner][0]
            x0, x1 = left(a / 2) + 1.5, left(k / 2) - 1.5
            p.out.append(f'<rect x="{x0:.1f}" y="{ry}" width="{x1 - x0:.1f}" height="34" rx="3" fill="{strong}"/>')
            p.text((x0 + x1) / 2, ry + 21.5, what, 12.5, "middle", 700, "#ffffff")
            a = k
    return ry + 34


def foot(p, y):
    for i, line in enumerate((
            "Each loader, image and flag is read back before the next write. A loader and an image get their first"
            " sector blanked first and written last,", "so half of one never passes for a whole one.")):
        p.text(24, y + 26 + 16 * i, line, fill=GREY)
    return p.svg(y + 60)


def update():
    p = Picture("What an update writes, and what the meter starts if the power goes",
                "From left to right, a column for each write. Rigol's software stands in while the image is replaced.",
                ("ours", "rigol"), writing=True)
    y = timeline(p, 106, 216, 47.5, dict(first=OLD_L, spare=STOCK_L, slot=OLD, flags=ON, files=("ours", "")), [
        ("the new|loader|kept", "files", ("ours", "Rigol's loader, and ours, new")),
        ("the flags|to Rigol's", "flags", OFF),
        ("Rigol's loader in", "first", STOCK_L),
        ("the new version in", "slot", NEW),
        ("our new loader in", "first", NEW_L),
        ("the flags|to OpenDM858", "flags", ON)])
    return foot(p, y)


def install():
    p = Picture("What the first installation writes, and what the meter starts if the power goes",
                "The update file on a USB stick, started in Rigol's software. The copies for the stick come before"
                " these writes.", ("ours", "rigol", "free"), writing=True)
    y = timeline(p, 106, 216, 63.3, dict(first=STOCK_L, spare=STOCK_L, slot=RECOVERY, flags=OFF, files=("free", "")), [
        ("our loader|kept", "files", ("ours", "our loader")),
        ("OpenDM858 in", "slot", OURS),
        ("Rigol's|kept", "files", ("ours", "our loader, and Rigol's")),
        ("our loader in", "first", OUR_L),
        ("the flags|to OpenDM858", "flags", ON)])
    return foot(p, y)


def switch():
    p = Picture("What “Starts with” writes, and what the meter starts if the power goes",
                "Settings > System > Starts with. Neither way touches the image in p10.", ("ours", "rigol"),
                writing=True)
    kept = ("ours", "both loaders")
    us = dict(first=OUR_L, spare=STOCK_L, slot=OURS, flags=ON, files=kept)
    p.text(216, 124, "To Rigol's software", 13.5, weight=700)
    p.text(612, 124, "To OpenDM858", 13.5, weight=700)
    y = timeline(p, 130, 216, 51, us, [
        ("the flags|to Rigol's software", "flags", OFF), ("Rigol's loader in", "first", STOCK_L)])
    timeline(p, 130, 612, 45.5, dict(us, first=STOCK_L, flags=OFF), [
        ("Rigol's|kept", "files", kept), ("our loader in", "first", OUR_L), ("the flags|to OpenDM858", "flags", ON)],
        labels=False)
    return foot(p, y)


PICTURES = {"dm858-emmc-map.svg": emmc_map, "dm858-emmc-changes.svg": changes, "dm858-start.svg": start,
            "dm858-writes-update.svg": update, "dm858-writes-install.svg": install, "dm858-writes-switch.svg": switch}


def main():
    check = sys.argv[1:] == ["--check"]
    for name, draw in PICTURES.items():
        path = os.path.normpath(os.path.join(IMAGES, name))
        svg = draw()
        if check:
            if not os.path.exists(path) or read(path) != svg:
                sys.exit(f"{path} is not the picture that src/install/draw-sectors.py draws: run it")
            continue
        with open(path, "w") as f:
            f.write(svg)
        print(path)


if __name__ == "__main__":
    main()
