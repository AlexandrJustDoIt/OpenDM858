#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""Tests for mkbootimg.py on made-up parts: python3 -m unittest src/kernel/sunxi/test_mkbootimg.py"""
import importlib.util
import os
import struct
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("mkbootimg", os.path.join(HERE, "mkbootimg.py"))
mk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mk)

LAYOUT = mk.layout()


def fdt(nodes):
    """A flattened device tree: nodes is a list of (depth change, name, props) - +1 opens a node, -1 closes one."""
    strings, struct_ = b"", b""

    def name_off(name):
        nonlocal strings
        n = name.encode() + b"\0"
        at = strings.find(n)
        if at < 0:
            at, strings = len(strings), strings + n
        return at

    for kind, name, props in nodes:
        if kind == +1:
            n = name.encode() + b"\0"
            struct_ += struct.pack(">I", 1) + n + b"\0" * ((-len(n)) % 4)
            for pname, value in props:
                struct_ += struct.pack(">III", 3, len(value), name_off(pname)) + value + b"\0" * ((-len(value)) % 4)
        else:
            struct_ += struct.pack(">I", 2)
    struct_ += struct.pack(">I", 9)
    off_rsv = 40
    off_struct = off_rsv + 16
    off_strings = off_struct + len(struct_)
    total = off_strings + len(strings)
    header = struct.pack(">10I", mk.FDT_MAGIC, total, off_struct, off_strings, off_rsv, 17, 16, 0, len(strings), len(struct_))
    return header + b"\0" * 16 + struct_ + strings


def u32(v):
    return struct.pack(">I", v)


def board_dtb(start=b"\0\0\0\0", end=b"\0\0\0\0"):
    # the initrd names elsewhere in the tree must stay as they are
    return fdt([
        (+1, "", [("compatible", b"rigol,dm858\0")]),
        (+1, "chosen", [("bootargs", b"console=ttyS0\0"), ("linux,initrd-start", start), ("linux,initrd-end", end)]),
        (-1, "", []),
        (+1, "other", [("linux,initrd-start", u32(5))]),
        (-1, "", []),
        (-1, "", []),
    ])


def zimage(size=4096, appended=b""):
    z = bytearray(size)
    struct.pack_into("<III", z, 0x24, mk.ZIMAGE_MAGIC, 0, size)
    return bytes(z) + appended


def initrd_of(dtb):
    """The /chosen initrd range a DTB carries, read with the module's own walker turned inside out."""
    marker_start, marker_end = 0x11111111, 0x22222222
    patched = mk.set_initrd(dtb, marker_start, marker_end)
    # where set_initrd wrote, the input held the range
    s = patched.index(u32(marker_start))
    e = patched.index(u32(marker_end))
    return struct.unpack_from(">I", dtb, s)[0], struct.unpack_from(">I", dtb, e)[0]


class SetInitrd(unittest.TestCase):
    def test_writes_the_range_into_chosen_only(self):
        out = mk.set_initrd(board_dtb(), 0x43400000, 0x43A03B94)
        self.assertEqual(len(out), len(board_dtb()))
        self.assertEqual(initrd_of(out), (0x43400000, 0x43A03B94))
        self.assertIn(u32(5), out)  # /other keeps its value

    def test_64_bit_cells(self):
        dtb = board_dtb(start=b"\0" * 8, end=b"\0" * 8)
        out = mk.set_initrd(dtb, 0x43400000, 0x43500000)
        self.assertIn(struct.pack(">Q", 0x43400000), out)
        self.assertIn(struct.pack(">Q", 0x43500000), out)

    def test_refuses_a_tree_without_the_properties(self):
        dtb = fdt([(+1, "", []), (+1, "chosen", [("bootargs", b"x\0")]), (-1, "", []), (-1, "", [])])
        with self.assertRaisesRegex(ValueError, "no /chosen linux,initrd-start"):
            mk.set_initrd(dtb, 1, 2)

    def test_refuses_what_is_no_tree(self):
        with self.assertRaisesRegex(ValueError, "not a flattened device tree"):
            mk.set_initrd(b"\0" * 64, 1, 2)


class ZImage(unittest.TestCase):
    def test_drops_an_appended_dtb(self):
        self.assertEqual(mk.zimage_only(zimage(4096, b"\xd0\x0d\xfe\xed" + b"x" * 100)), zimage(4096))

    def test_refuses_what_is_no_zimage(self):
        with self.assertRaisesRegex(ValueError, "not an ARM zImage"):
            mk.zimage_only(b"\0" * 4096)


class Build(unittest.TestCase):
    def image(self, **kw):
        args = dict(kernel=zimage(8192, appended=b"old dtb"), ramdisk=b"\x28\xb5\x2f\xfd" + b"r" * 5000, dtb=board_dtb(), lay=dict(LAYOUT))
        args.update(kw)
        return mk.build(args["kernel"], args["ramdisk"], args["dtb"], args["lay"], args.get("kend"))

    def test_header_and_segments(self):
        img = self.image()
        ks, ka, rs, ra, ss, sa, ta, page = struct.unpack_from("<8I", img, 8)
        self.assertEqual(img[:8], b"ANDROID!")
        self.assertEqual((ka, ra, sa, page), (LAYOUT["KERNEL_ADDR"], LAYOUT["INITRD_ADDR"], LAYOUT["DTB_ADDR"], 2048))
        kernel = img[2048:2048 + ks]
        self.assertEqual(kernel[:8192], zimage(8192))  # the old appended DTB is gone ...
        appended = kernel[8192:]
        self.assertEqual(initrd_of(appended), (ra, ra + rs))  # ... the patched one is there
        second = img[2048 + ((ks + 2047) // 2048 + (rs + 2047) // 2048) * 2048:][:ss]
        self.assertEqual(second, appended)

    def test_the_kernel_must_end_below_the_zimage(self):
        with self.assertRaisesRegex(ValueError, "past the zImage"):
            self.image(kend=LAYOUT["KERNEL_ADDR"] + 4)
        self.image(kend=LAYOUT["KERNEL_ADDR"])

    def test_the_slot_size(self):
        lay = dict(LAYOUT, SLOT_SIZE=4096 * 4)
        with self.assertRaisesRegex(ValueError, "the slot holds"):
            self.image(lay=lay)

    def test_parts_must_not_overlap(self):
        with self.assertRaisesRegex(ValueError, "overlaps"):
            self.image(lay=dict(LAYOUT, INITRD_ADDR=LAYOUT["DTB_ADDR"]))

    def test_the_zimage_below_the_128_mib_line(self):
        with self.assertRaisesRegex(ValueError, "below 0x48000000"):
            self.image(lay=dict(LAYOUT, KERNEL_ADDR=0x47fff000))

    def test_the_initramfs_below_u_boot(self):
        with self.assertRaisesRegex(ValueError, "outside"):
            self.image(lay=dict(LAYOUT, INITRD_ADDR=LAYOUT["UBOOT_ADDR"] - 4096))

    def test_u_boot_layout(self):
        # the standard sunxi addresses (U-Boot's include/configs/sunxi-common.h, 256 MiB and more)
        self.assertEqual(LAYOUT["KERNEL_ADDR"], 0x42000000)
        self.assertEqual(LAYOUT["DTB_ADDR"], 0x43000000)
        self.assertEqual(LAYOUT["UENV_ADDR"], 0x43100000)
        self.assertEqual(LAYOUT["INITRD_ADDR"], 0x43400000)
        self.assertEqual(LAYOUT["UBOOT_ADDR"], 0x4A000000)


if __name__ == "__main__":
    unittest.main()
