#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""mkboot.py: an Android v0 boot image for the DM858 test boot (zImage with the DTB appended, a gzip cpio ramdisk).

  mkboot.py OUT.img ZIMAGE DTB INIT [--cmdline TEXT]

ZIMAGE is kernel/sunxi/out/base/zImage, DTB the matching sun8i-r40-rigol-dm858.dtb, INIT the program that becomes /init
(the meter: meter/target/armv7-unknown-linux-musleabihf/release/opendm858). The kernel is built with
CONFIG_ARM_APPENDED_DTB, so the DTB behind the zImage is found without a loader that passes one; mkbootimg.py's
set_initrd writes the ramdisk's exact range into it (the DTS holds an empty placeholder). The install image is
mkbootimg.py's.

Addresses and page size are the ones of the stock DM858 boot image (kernel 0x40008000, ramdisk 0x41000000, page 2048).
Nothing here is written to a device; the image is a candidate for the test described in docs/dm858-kernel.md.
"""
import gzip
import hashlib
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from mkbootimg import set_initrd  # noqa: E402

PAGE = 2048
KERNEL_ADDR = 0x40008000
RAMDISK_ADDR = 0x41000000
SECOND_ADDR = 0x40F00000
TAGS_ADDR = 0x40000100
DEFAULT_CMDLINE = "console=ttyS0,115200 earlycon=uart8250,mmio32,0x01c28000 rdinit=/init panic=10"


def cpio_newc(files):
    """A newc cpio archive of (name, data, mode) entries; no device nodes (devtmpfs creates them)."""
    out = bytearray()
    ino = 1
    for name, data, mode in files + [("TRAILER!!!", b"", 0)]:
        n = name.encode() + b"\0"
        hdr = "070701" + "".join(
            "%08x" % v
            for v in (ino, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(n), 0)
        )
        out += hdr.encode() + n
        out += b"\0" * (-len(out) % 4)
        out += data
        out += b"\0" * (-len(out) % 4)
        ino += 1
    return bytes(out)


def pad(b):
    return b + b"\0" * (-len(b) % PAGE)


def main(argv):
    if len(argv) < 5:
        print(__doc__)
        return 2
    out, zimage, dtb, init = argv[1:5]
    cmdline = DEFAULT_CMDLINE
    if "--cmdline" in argv:
        cmdline = argv[argv.index("--cmdline") + 1]
    kernel_only = open(zimage, "rb").read()
    init_data = open(init, "rb").read()
    ramdisk = gzip.compress(cpio_newc([("init", init_data, 0o100755)]), 9)
    kernel = kernel_only + set_initrd(open(dtb, "rb").read(), RAMDISK_ADDR, RAMDISK_ADDR + len(ramdisk))

    h = bytearray(PAGE)
    h[0:8] = b"ANDROID!"
    struct.pack_into("<10I", h, 8, len(kernel), KERNEL_ADDR, len(ramdisk), RAMDISK_ADDR, 0, SECOND_ADDR, TAGS_ADDR, PAGE, 0, 0)
    h[48:64] = b"dm858-test".ljust(16, b"\0")
    h[64:576] = cmdline.encode()[:511].ljust(512, b"\0")
    digest = hashlib.sha1()
    for part in (kernel, ramdisk):
        digest.update(part)
        digest.update(struct.pack("<I", len(part)))
    digest.update(struct.pack("<I", 0))
    h[576:596] = digest.digest()

    blob = bytes(h) + pad(kernel) + pad(ramdisk)
    with open(out, "wb") as f:
        f.write(blob)
    print("boot image", out, len(blob), "bytes: kernel", len(kernel), "ramdisk", len(ramdisk), "(init", len(init_data), "bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
