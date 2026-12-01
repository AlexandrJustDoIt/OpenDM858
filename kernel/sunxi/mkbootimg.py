#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""mkbootimg.py: pack a DM858 boot image in the format the stock loader's `boota` expects.

The stock `boot`/`recovery` partitions hold an Android v0 boot image (magic "ANDROID!", page
2048): a header, the kernel padded to a page, the ramdisk padded to a page, and - as on many
sunxi images - the DTB after the ramdisk with its size in the header's dt field. The stock image
has dt_size=0 (its kernel carries its own DTB); ours is passed as the third segment and the
loader hands it to the kernel like a booti.

Usage: mkbootimg.py KERNEL RAMDISK DTB OUT [--kernel-addr 0x42000000 --ramdisk-addr 0x41000000
       --dtb-addr 0x43000000 --page-size 2048]

The addresses are where `boota` places the segments; they match the FEL boot (fel-boot.sh), the
loading proven on the unit.
"""
import argparse
import struct

PAGE = 2048
MAGIC = b"ANDROID!"


def pad(data: bytes, page: int) -> bytes:
    return data + b"\0" * ((-len(data)) % page)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("kernel")
    ap.add_argument("ramdisk")
    ap.add_argument("dtb")
    ap.add_argument("out")
    ap.add_argument("--kernel-addr", default="0x42000000")
    ap.add_argument("--ramdisk-addr", default="0x41000000")
    ap.add_argument("--dtb-addr", default="0x43000000")
    ap.add_argument("--tags-addr", default=None, help="default: the DTB address")
    ap.add_argument("--page-size", type=int, default=PAGE)
    ap.add_argument("--cmdline", default="")
    a = ap.parse_args()

    kernel = open(a.kernel, "rb").read()
    ramdisk = open(a.ramdisk, "rb").read()
    dtb = open(a.dtb, "rb").read()
    page = a.page_size
    kaddr = int(a.kernel_addr, 0)
    raddr = int(a.ramdisk_addr, 0)
    daddr = int(a.dtb_addr, 0)
    taddr = int(a.tags_addr, 0) if a.tags_addr else daddr

    # The DTB rides in both the Android "second" segment (the classic DTB slot the BSP boota
    # knows from its 3.4-era images) and the sunxi "dt" field after the ramdisk - whichever the
    # loader reads, it finds the tree and hands it to the kernel in r2. The stock kernel carries
    # its own DTB, so the stock image leaves both empty and we cannot tell the loader's
    # preference from it.
    header = struct.pack(
        "<8s10I",
        MAGIC,
        len(kernel),
        kaddr,
        len(ramdisk),
        raddr,
        len(dtb),  # second stage size
        daddr,  # second stage addr
        taddr,
        page,
        len(dtb),  # sunxi dt field size
        daddr,
    )
    header += b"\0" * 16  # name
    header += a.cmdline.encode().ljust(512, b"\0")
    header += b"\0" * 32  # id
    header += b"\0" * (page - len(header))
    assert len(header) == page

    out = header + pad(kernel, page) + pad(ramdisk, page) + pad(dtb, page)
    open(a.out, "wb").write(out)
    print(
        f"{a.out}: {len(out)} bytes, kernel {len(kernel)} @ {kaddr:#x}, "
        f"ramdisk {len(ramdisk)} @ {raddr:#x}, dtb {len(dtb)} @ {daddr:#x}"
    )


if __name__ == "__main__":
    main()
