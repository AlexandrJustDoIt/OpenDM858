#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""mkbootimg.py: pack the DM858 boot image - the file the installs write to the recovery slot (p10).

    src/install/mkbootimg.py [KERNEL [RAMDISK [DTB [OUT]]]]
        KERNEL   the zImage; one with a DTB appended will do (that DTB is dropped)  [../kernel/out/zImage]
        RAMDISK  the initramfs                                       [../initramfs/out/initramfs.cpio.zst]
        DTB      the board's DTB                                 [../kernel/out/sun8i-r40-rigol-dm858.dtb]
        OUT      the boot image                                                   [out/opendm858-boot.img]

The format is the one the stock loader's `boota` reads (Android v0, magic "ANDROID!", page 2048): a
header, then the kernel, the ramdisk and a DTB, each padded to a page. The header says where each one
goes in RAM, and every loader follows it - the stock `boota`, our falcon SPL and our full U-Boot. The
addresses are U-Boot's standard sunxi layout, read from layout.env.

None of the installed boots tells the kernel where the initramfs is: `boota` passes only its own BSP tree,
and the DTB appended to the zImage wins over whatever a loader passes in r2. So this script appends the DTB to the
zImage itself, after writing the initramfs's exact range into its /chosen (linux,initrd-start and
-end): the kernel unpacks exactly the archive, wherever the header put it. The same DTB rides as the
third segment, the one our loaders pass in r2.

Before it writes anything it checks that the parts fit: each inside the RAM the boot may use and apart
from the others, the zImage below 0x48000000, the kernel (System.map's _end, when the build left one)
ending below the zImage it unpacks from, and the whole image inside the slot.
"""
import argparse
import os
import struct
import sys

PAGE = 2048
MAGIC = b"ANDROID!"
HERE = os.path.dirname(os.path.abspath(__file__))
ZIMAGE_MAGIC = 0x016F2818
FDT_MAGIC = 0xD00DFEED
RAM_LO = 0x40000000
# AUTO_ZRELADDR: the kernel unpacks to 32 KiB above the 128 MiB boundary below the zImage, so a zImage
# at or above this moves the kernel to 0x48008000, and the 128 MiB below it are lost to the kernel
ZIMAGE_HI = 0x48000000
KERNEL_START = 0x40008000
# System.map holds virtual addresses: the kernel maps RAM_LO at PAGE_OFFSET (VMSPLIT_3G)
PAGE_OFFSET = 0xC0000000


def layout(path: str = os.path.join(HERE, "layout.env")) -> dict:
    """The addresses in layout.env: KEY=VALUE lines, # starts a comment."""
    out = {}
    for line in open(path):
        line = line.split("#", 1)[0].strip()
        if "=" in line:
            key, value = line.split("=", 1)
            out[key.strip()] = int(value.strip(), 0)
    return out


def pad(data: bytes, page: int = PAGE) -> bytes:
    return data + b"\0" * ((-len(data)) % page)


def zimage_only(kernel: bytes) -> bytes:
    """The zImage without what follows it (an appended DTB), by the size in its own header."""
    if len(kernel) < 0x30:
        raise ValueError("kernel: too short for a zImage")
    magic, start, end = struct.unpack_from("<III", kernel, 0x24)
    if magic != ZIMAGE_MAGIC:
        raise ValueError("kernel: not an ARM zImage (no zImage magic at 0x24)")
    size = end - start
    if not 0 < size <= len(kernel):
        raise ValueError(f"kernel: its header says {size} bytes, the file holds {len(kernel)}")
    return kernel[:size]


def set_initrd(dtb: bytes, start: int, end: int) -> bytes:
    """The DTB with /chosen linux,initrd-start and linux,initrd-end set to [start, end), in place.

    Both properties must be there already (the DTS carries them): their values are overwritten, so
    the tree keeps its size and layout."""
    b = bytearray(dtb)
    if len(b) < 40 or struct.unpack_from(">I", b, 0)[0] != FDT_MAGIC:
        raise ValueError("dtb: not a flattened device tree")
    off_struct, off_strings = struct.unpack_from(">II", b, 8)

    def string(nameoff: int) -> str:
        at = off_strings + nameoff
        return bytes(b[at:b.index(b"\0", at)]).decode()

    path, found, p = [], {}, off_struct
    while True:
        token = struct.unpack_from(">I", b, p)[0]
        p += 4
        if token == 1:  # FDT_BEGIN_NODE: the name, NUL-terminated, padded to 4
            e = b.index(b"\0", p)
            path.append(bytes(b[p:e]).decode())
            p = (e + 4) & ~3
        elif token == 2:  # FDT_END_NODE
            path.pop()
        elif token == 3:  # FDT_PROP: length, name offset, value padded to 4
            length, nameoff = struct.unpack_from(">II", b, p)
            p += 8
            name = string(nameoff)
            if path == ["", "chosen"] and name in ("linux,initrd-start", "linux,initrd-end"):
                found[name] = (p, length)
            p = (p + length + 3) & ~3
        elif token == 4:  # FDT_NOP
            continue
        elif token == 9:  # FDT_END
            break
        else:
            raise ValueError(f"dtb: unknown token {token:#x} at {p - 4}")
    for name, value in (("linux,initrd-start", start), ("linux,initrd-end", end)):
        if name not in found:
            raise ValueError(f"dtb: no /chosen {name} to write the initramfs range into (the DTS carries both)")
        at, length = found[name]
        if length == 4:
            struct.pack_into(">I", b, at, value)
        elif length == 8:
            struct.pack_into(">Q", b, at, value)
        else:
            raise ValueError(f"dtb: /chosen {name} is {length} bytes, not a 32- or 64-bit cell")
    return bytes(b)


def kernel_end(system_map: str) -> int:
    """Where the unpacked kernel ends in RAM: System.map's _end, as a physical address."""
    for line in open(system_map):
        parts = line.split()
        if len(parts) == 3 and parts[2] == "_end":
            return int(parts[0], 16) - PAGE_OFFSET + RAM_LO
    raise ValueError(f"{system_map}: no _end")


def check(parts: list, lay: dict, kend: int | None) -> None:
    """Each part inside the RAM the boot may use, apart from the others and from the FEL boot's uEnv."""
    top = lay["UBOOT_ADDR"]
    for name, at, size in parts:
        if at % 4096:
            raise ValueError(f"{name} at {at:#x}: not 4 KiB aligned")
        if not (RAM_LO <= at and at + size <= top):
            raise ValueError(f"{name} {at:#x}-{at + size:#x}: outside {RAM_LO:#x}-{top:#x}")
    kaddr, ksize = parts[0][1], parts[0][2]
    if kaddr + ksize > ZIMAGE_HI:
        raise ValueError(f"the zImage ends at {kaddr + ksize:#x}: it must load below {ZIMAGE_HI:#x}")
    taken = parts + [("the FEL boot's uEnv", lay["UENV_ADDR"], 4096)]
    for i, (n1, a1, s1) in enumerate(taken):
        for n2, a2, s2 in taken[i + 1:]:
            if a1 < a2 + s2 and a2 < a1 + s1:
                raise ValueError(f"{n1} {a1:#x}+{s1:#x} overlaps {n2} {a2:#x}+{s2:#x}")
    if kend is not None and kend > kaddr:
        raise ValueError(f"the kernel unpacks to {KERNEL_START:#x}-{kend:#x}, past the zImage at {kaddr:#x}")
    for name, at, size in parts[1:]:
        if kend is not None and at < kend:
            raise ValueError(f"{name} at {at:#x} lies under the unpacked kernel (up to {kend:#x})")


def build(kernel: bytes, ramdisk: bytes, dtb: bytes, lay: dict, kend: int | None = None) -> bytes:
    """The boot image: the header, the zImage with the patched DTB appended, the ramdisk, the patched DTB."""
    kaddr, raddr, daddr = lay["KERNEL_ADDR"], lay["INITRD_ADDR"], lay["DTB_ADDR"]
    if not ramdisk:
        raise ValueError("ramdisk: empty")
    dtb = set_initrd(dtb, raddr, raddr + len(ramdisk))
    kernel = zimage_only(kernel) + dtb
    check([("the zImage", kaddr, len(kernel)), ("the initramfs", raddr, len(ramdisk)), ("the DTB", daddr, len(dtb))], lay, kend)
    header = struct.pack(
        "<8s10I",
        MAGIC,
        len(kernel),
        kaddr,
        len(ramdisk),
        raddr,
        len(dtb),  # second stage size: the DTB our loaders pass in r2
        daddr,  # second stage address
        daddr,  # tags address
        PAGE,
        len(dtb),  # the sunxi dt field
        daddr,
    )
    header += b"\0" * 16  # name
    header += b"\0" * 512  # cmdline: the DTB's bootargs rule
    header += b"\0" * 32  # id
    header += b"\0" * (PAGE - len(header))
    image = header + pad(kernel) + pad(ramdisk) + pad(dtb)
    if len(image) > lay["SLOT_SIZE"]:
        raise ValueError(f"the image is {len(image)} bytes: the slot holds {lay['SLOT_SIZE']}")
    return image


def main() -> None:
    kernel = os.path.join(HERE, "..", "kernel", "out")
    initramfs = os.path.join(HERE, "..", "initramfs", "out")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("kernel", nargs="?", default=os.path.join(kernel, "zImage"))
    ap.add_argument("ramdisk", nargs="?", default=os.path.join(initramfs, "initramfs.cpio.zst"))
    ap.add_argument("dtb", nargs="?", default=os.path.join(kernel, "sun8i-r40-rigol-dm858.dtb"))
    ap.add_argument("out", nargs="?", default=os.path.join(HERE, "out", "opendm858-boot.img"))
    ap.add_argument("--system-map", default=None, help="the kernel's System.map (default: next to the kernel)")
    a = ap.parse_args()
    smap = a.system_map or os.path.join(os.path.dirname(os.path.abspath(a.kernel)), "System.map")
    kend = kernel_end(smap) if os.path.exists(smap) else None
    if kend is None:
        print(f"note: no {smap}: the kernel's end is not checked", file=sys.stderr)
    lay = layout()
    try:
        image = build(open(a.kernel, "rb").read(), open(a.ramdisk, "rb").read(), open(a.dtb, "rb").read(), lay, kend)
    except ValueError as e:
        sys.exit(f"mkbootimg: {e}")
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    open(a.out, "wb").write(image)
    ksize, rsize = struct.unpack_from("<I", image, 8)[0], struct.unpack_from("<I", image, 16)[0]
    print(
        f"{a.out}: {len(image)} bytes of the {lay['SLOT_SIZE']}-byte slot; zImage+DTB {ksize} @ {lay['KERNEL_ADDR']:#x}, "
        f"initramfs {rsize} @ {lay['INITRD_ADDR']:#x} (exact range in the appended DTB), DTB @ {lay['DTB_ADDR']:#x}"
        + (f"; the kernel ends at {kend:#x}, {(lay['KERNEL_ADDR'] - kend) / 1048576:.2f} MiB below the zImage" if kend else "")
    )


if __name__ == "__main__":
    main()
