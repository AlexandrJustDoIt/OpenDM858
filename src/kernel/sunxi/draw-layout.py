#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""draw-layout.py: draws docs/images/dm858-boot-layout.svg from src/kernel/sunxi/layout.env.

    src/kernel/sunxi/draw-layout.py           write the picture
    src/kernel/sunxi/draw-layout.py --check   fail if the committed picture is not the one layout.env draws
                                          (check-layout.sh runs this, so CI does)

The picture holds only what layout.env fixes: where each part starts in RAM and how far it may grow, to scale.
The parts' sizes change with every build, so they are not drawn: each part is a fill that fades out upwards from
where it starts. mkbootimg.py prints the sizes and the room left at every build, and check-layout.sh checks that
the kernel ends below the zImage.
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "..", "docs", "images", "dm858-boot-layout.svg")
MiB = 1 << 20
DRAM = 0x40000000           # the R40's DRAM starts here
KERNEL_START = 0x40008000   # AUTO_ZRELADDR: 32 KiB above the 128 MiB boundary below the zImage


def layout():
    env = {}
    with open(os.path.join(HERE, "layout.env")) as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if "=" in line:
                k, v = line.split("=", 1)
                env[k.strip()] = int(v.strip(), 0)
    return env


def draw(env):
    zimage, dtb, uenv, initrd, uboot = (env[k] for k in ("KERNEL_ADDR", "DTB_ADDR", "UENV_ADDR", "INITRD_ADDR",
                                                         "UBOOT_ADDR"))
    slot = env["SLOT_SIZE"]
    S = 4.6                                   # px per MiB
    TOP = 104
    RAM_X, RAM_W = 500, 150
    SLOT_X, SLOT_W = 150, 120
    ram_top = uboot + 8 * MiB
    cut_lo, cut_hi = initrd + 32 * MiB, uboot - 8 * MiB     # the initramfs's long room, drawn shortened
    cut_h = 40
    col = {"kernel": "#0969da", "zimage": "#bc4c00", "initrd": "#1a7f37", "dtb": "#8250df", "limit": "#cf222e",
           "uenv": "#9a6700", "grey": "#57606a", "free": "#afb8c1"}
    out = []
    w = out.append

    def y_of(a):
        if a >= cut_hi:
            return TOP + (ram_top - a) / MiB * S
        y_hi = TOP + (ram_top - cut_hi) / MiB * S
        if a >= cut_lo:
            return y_hi + (cut_hi - a) / (cut_hi - cut_lo) * cut_h
        return y_hi + cut_h + (cut_lo - a) / MiB * S

    def text(x, y, s, size=13, anchor="start", weight="normal", fill="#1f2328", mono=False):
        fam = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace" if mono else \
            "-apple-system,Segoe UI,Helvetica,Arial,sans-serif"
        w(f'<text x="{x:.1f}" y="{y:.1f}" font-family="{fam}" font-size="{size}" font-weight="{weight}"'
          f' fill="{fill}" text-anchor="{anchor}">{s}</text>')

    def box(x, y0, y1, width, fill, stroke, dash=False):
        d = ' stroke-dasharray="5 3"' if dash else ""
        w(f'<rect x="{x:.1f}" y="{y0:.1f}" width="{width:.1f}" height="{max(y1 - y0, 1):.1f}" rx="3" fill="{fill}"'
          f' stroke="{stroke}" stroke-width="1.2"{d}/>')

    def label(y, title, sub=None, color="#1f2328"):
        text(RAM_X + RAM_W + 14, y + (0 if sub else 4.5), title, 13, weight="600", fill=color)
        if sub:
            text(RAM_X + RAM_W + 14, y + 15, sub, 11.5, fill=col["grey"])

    def addr(a, dy=4, color=None):
        text(RAM_X - 10, y_of(a) + dy, f"0x{a:08X}", 11.5, "end", fill=color or col["grey"], mono=True)

    def room(lo, hi, name, dash=True):
        """A part's room: the part starts at lo and grows up - a fill fading out upwards, and an arrow."""
        y0, y1 = y_of(hi), y_of(lo)
        box(RAM_X, y0, y1, RAM_W, "#f6f8fa", col["free"], dash)
        w(f'<rect x="{RAM_X + 0.6:.1f}" y="{y0 + 0.6:.1f}" width="{RAM_W - 1.2:.1f}" height="{y1 - y0 - 1.2:.1f}"'
          f' rx="3" fill="url(#f{name})"/>')
        w(f'<path d="M{RAM_X} {y1:.1f} H{RAM_X + RAM_W}" stroke="{col[name]}" stroke-width="2.4"/>')
        xa = RAM_X + RAM_W - 24
        w(f'<path d="M{xa} {y1 - 4:.1f} V{y1 - min(44, (y1 - y0) * 0.6):.1f}" fill="none" stroke="{col[name]}"'
          f' stroke-width="2.4" marker-end="url(#m{name})"/>')
        return y0, y1

    y_bottom = y_of(DRAM)
    H = int(y_bottom) + 128
    W = 1000
    w(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">')
    w("<defs>")
    for name in ("kernel", "zimage", "initrd", "grey"):
        c = col[name]
        w(f'<marker id="m{name}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6"'
          f' orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="{c}"/></marker>')
        w(f'<linearGradient id="f{name}" x1="0" y1="1" x2="0" y2="0"><stop offset="0" stop-color="{c}"'
          f' stop-opacity="0.35"/><stop offset="0.55" stop-color="{c}" stop-opacity="0.08"/><stop offset="1"'
          f' stop-color="{c}" stop-opacity="0"/></linearGradient>')
    w('<marker id="ma" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">'
      '<path d="M0 0 L10 5 L0 10 z" fill="#57606a"/></marker>')
    w("</defs>")
    w(f'<rect x="0.5" y="0.5" width="{W - 1}" height="{H - 1}" rx="10" fill="#ffffff" stroke="#d0d7de"/>')
    text(24, 34, "DM858 boot layout: the recovery slot, where each part goes in RAM, and where it grows", 17,
         weight="700")
    text(24, 54, "The addresses are fixed (src/kernel/sunxi/layout.env) and drawn to scale, 4.6 px per MiB, except the"
         " long stretch below U-Boot.", 12, fill=col["grey"])
    text(24, 70, "The sizes change with every build and are not drawn: each part starts at its address and grows up.",
         12, fill=col["grey"])

    # --- RAM, from the top
    text(RAM_X + RAM_W / 2, TOP - 12, "RAM", 12.5, "middle", "700")
    y0, y1 = y_of(ram_top), y_of(uboot)
    box(RAM_X, y0, y1, RAM_W, "#ffe1e1", col["limit"])
    addr(uboot)
    label((y0 + y1) / 2, "U-Boot (FEL boots only)", "bootm_size: nothing we load may reach it", col["limit"])
    y0, y1 = room(initrd, uboot, "initrd")
    yb = y_of(cut_hi) + cut_h / 2
    for dy in (-4, 4):
        w(f'<path d="M{RAM_X - 6} {yb + dy - 3:.1f} l12 6 l12 -6 l12 6 l12 -6 l12 6 l12 -6 l12 6 l12 -6 l12 6'
          f' l12 -6 l12 6 l12 -6 l12 6 l12 -6" fill="none" stroke="#8c959f" stroke-width="1.2"/>')
    w(f'<rect x="{RAM_X - 8}" y="{yb - 3:.1f}" width="{RAM_W + 16}" height="6" fill="#ffffff"/>')
    addr(initrd)
    label(y1 - 40, "initramfs: grows up",
          "the RAM allows up to U-Boot; the slot stops it first")
    text(RAM_X + RAM_W + 14, y1 - 10, "linux,initrd-start/-end in the appended DTB: exactly the archive", 11.5,
         fill=col["grey"])
    box(RAM_X, y_of(initrd), y_of(uenv + MiB), RAM_W, "#ffffff", "#d0d7de", dash=True)
    y0, y1 = y_of(uenv + MiB), y_of(uenv)
    box(RAM_X, y0, y1, RAM_W, "#fff8c5", col["uenv"], dash=True)
    label(y0 - 5, f"uEnv at 0x{uenv:08X} (FEL boots); then {(initrd - uenv - MiB) // MiB} unused MiB")
    y0, y1 = y_of(uenv), y_of(dtb)
    box(RAM_X, y0, y1, RAM_W, "#eddeff", col["dtb"])
    label(y1 + 9, f"DTB at 0x{dtb:08X}, passed in r2: {(uenv - dtb) // MiB} MiB of room")
    y0, y1 = room(zimage, dtb, "zimage")
    addr(zimage)
    label(y1 - 22, "zImage, with the DTB appended: grows up",
          f"to the DTB: {(dtb - zimage) // MiB} MiB of room")
    y0, y1 = room(KERNEL_START, zimage, "kernel")
    addr(KERNEL_START)
    text(RAM_X - 10, y_of(DRAM) + 18, f"0x{DRAM:08X}", 11.5, "end", fill=col["grey"], mono=True)
    label(y1 - 40, "Linux kernel, unpacked: grows up",
          "fixed start (AUTO_ZRELADDR); must end below the zImage")
    xk = RAM_X + 26
    w(f'<path d="M{xk} {y_of(zimage) + 2:.1f} V{y_of(zimage) + 46:.1f}" fill="none" stroke="{col["kernel"]}"'
      f' stroke-width="1.4" stroke-dasharray="4 3" marker-end="url(#ma)"/>')
    text(xk + 8, y_of(zimage) + 30, "the zImage unpacks it here", 11.5, fill=col["kernel"])

    # --- the recovery slot, offset 0 at the bottom; the parts' sizes only illustrate the order
    yb0 = y_bottom + 4
    yt = yb0 - slot / MiB * S
    text(SLOT_X + SLOT_W / 2, yt - 26, "recovery slot p10", 12.5, "middle", "700")
    text(SLOT_X + SLOT_W / 2, yt - 11, f"{slot // MiB} MiB on the eMMC; sizes not to scale", 11.5, "middle",
         fill=col["grey"])
    box(SLOT_X, yt, yb0, SLOT_W, "#f6f8fa", col["free"], dash=True)
    h = yb0 - yt
    parts = [("header", 0.0, 0.04, "#eaeef2", col["grey"]), ("zImage + DTB", 0.04, 0.26, "#fff1d6", col["zimage"]),
             ("initramfs", 0.26, 0.48, "#d3f5dc", col["initrd"]), ("DTB", 0.48, 0.52, "#eddeff", col["dtb"])]
    mid = {}
    for name, a, b, fill, stroke in parts:
        y1, y0 = yb0 - a * h, yb0 - b * h
        box(SLOT_X, y0, y1, SLOT_W, fill, stroke)
        mid[name] = (y0 + y1) / 2
        if name in ("zImage + DTB", "initramfs"):
            text(SLOT_X + SLOT_W / 2, mid[name] + 4.5, name, 12, "middle", "600")
        else:
            text(SLOT_X - 8, mid[name] + 4, name, 11.5, "end", fill=col["grey"])
    y_used = yb0 - 0.52 * h
    w(f'<path d="M{SLOT_X + SLOT_W / 2} {y_used - 3:.1f} V{y_used - 26:.1f}" fill="none" stroke="{col["grey"]}"'
      f' stroke-width="2.4" marker-end="url(#mgrey)"/>')
    text(SLOT_X + SLOT_W / 2, (yt + y_used) / 2 - 8, "free", 12, "middle", fill=col["grey"])
    for i, line in enumerate(("packed in order, each", "page-aligned: a part", "that grows moves the",
                              "ones after it up")):
        text(SLOT_X - 8, yt + 16 + i * 14, line, 11, "end", fill=col["grey"])
    text(SLOT_X + SLOT_W / 2, yb0 + 18, "Android v0, page 2048: the", 11, "middle", fill=col["grey"])
    text(SLOT_X + SLOT_W / 2, yb0 + 32, "header says where each goes", 11, "middle", fill=col["grey"])

    def arrow(y_from, y_to, color):
        x0, x1 = SLOT_X + SLOT_W + 2, RAM_X - 92
        c = (x0 + x1) / 2
        w(f'<path d="M{x0} {y_from:.1f} C{c} {y_from:.1f} {c} {y_to:.1f} {x1} {y_to:.1f} H{RAM_X - 4}"'
          f' fill="none" stroke="{color}" stroke-width="1.6" marker-end="url(#ma)"/>')

    arrow(mid["zImage + DTB"], y_of(zimage) - 10, col["zimage"])
    arrow(mid["initramfs"], y_of(initrd) - 10, col["initrd"])
    arrow(mid["DTB"], y_of(dtb + MiB // 2), col["dtb"])

    ly = H - 52
    for i, line in enumerate((
            "Every loader reads the header: the falcon SPL, our U-Boot and the stock boota; FEL boots (fel-boot.sh) load"
            " the same parts to the same",
            f"addresses. The slot holds the header, the zImage, the initramfs and the DTB in {slot // MiB} MiB: that,"
            " not the RAM, is what limits the initramfs.",
            "The sizes of a build: mkbootimg.py prints them and the room left, and refuses an image that does not fit;"
            " check-layout.sh checks the kernel's end.")):
        text(24, ly + i * 16, line, 12, fill=col["grey"])
    w("</svg>")
    return "\n".join(out) + "\n"


def main():
    svg = draw(layout())
    if sys.argv[1:] == ["--check"]:
        try:
            with open(OUT) as f:
                same = f.read() == svg
        except OSError:
            same = False
        if not same:
            sys.exit(f"{os.path.normpath(OUT)} is not the picture layout.env draws: "
                     "run src/kernel/sunxi/draw-layout.py")
        return
    with open(OUT, "w") as f:
        f.write(svg)
    print(os.path.normpath(OUT))


if __name__ == "__main__":
    main()
