#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""build-gel.py: the update file that installs OpenDM858 from the running stock system.

    src/install/build-gel.py   ->  src/install/out/OpenDM858Update.GEL

The stock Rigol updater takes any gzip tar named *.GEL, unpacks it to /mnt/tmp and runs
shell/do_extract.sh from it as root - the format of the stock's own rigol/build_gel.sh
("tar -czvf temp.gel app shell tools" -> DM2058EUpdate.GEL there; ours is OpenDM858Update.GEL, the
updater does not care about the stem) and of rigol/shell/do_update.sh, which also checks the
script's `product_name=DM2058` line. Our do_extract.sh keeps that contract and installs the
OpenDM858 boot image into the recovery slot (p10) with emmc-install.sh, see docs/dm858-boot.md.

It carries the boot image and its falcon loader, which reads where the image's header puts each part
(U-Boot's standard addresses): the install puts both in. The updater does not notice a damaged update
file: tools/md5sums, the last in it, holds the sum of each other one, and do_extract.sh checks them first.

Usage: build-gel.py [BOOTIMG] [--loader FILE] [--out FILE]
    BOOTIMG  default: out/opendm858-boot.img (mkbootimg.py)
    FILE     default: ../uboot/out/u-boot-sunxi-with-spl.bin, out/OpenDM858Update.GEL
"""
import argparse
import gzip
import hashlib
import io
import os
import struct
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))


def egon_ok(b):
    """The boot ROM's check of a loader (eGON): its length (at 0x10) of 32-bit words, with the checksum field (at 0xc)
    counted as 0x5F0A6C39, adds up to that checksum."""
    if len(b) < 0x20:
        return False
    chk, n = struct.unpack_from("<II", b, 12)
    if n < 512 or n > 65536 or n % 512 or n > len(b):
        return False
    words = list(struct.unpack_from("<%dI" % (n // 4), b))
    words[3] = 0x5F0A6C39
    return sum(words) & 0xFFFFFFFF == chk
OUTDIR = os.path.join(HERE, "out")
OUT = os.path.join(OUTDIR, "OpenDM858Update.GEL")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("img", nargs="?", default=os.path.join(OUTDIR, "opendm858-boot.img"))
    ap.add_argument("--loader", default=os.path.join(HERE, "..", "uboot", "out", "u-boot-sunxi-with-spl.bin"))
    ap.add_argument("--out", default=OUT)
    a = ap.parse_args()
    img, uboot = a.img, a.loader
    if not os.path.exists(img):
        sys.exit(f"missing {img}: run mkbootimg.py first")
    data = open(img, "rb").read()
    if data[:8] != b"ANDROID!":
        sys.exit(f"{img} is not an Android boot image")
    if not os.path.exists(uboot):
        sys.exit(f"missing {uboot}: run src/uboot/build.sh first")
    loader = open(uboot, "rb").read()
    if loader[4:12] != b"eGON.BT0" or loader[0x14:0x17] != b"SPL":
        sys.exit(f"{uboot} is not the OpenDM858 falcon loader (a mainline U-Boot SPL)")
    if not egon_ok(loader):
        sys.exit(f"{uboot}: the boot ROM's checksum fails - a damaged loader")
    hook, script = os.path.join(HERE, "do_extract.sh"), os.path.join(HERE, "emmc-install.sh")
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)

    def add(t: tarfile.TarFile, name: str, blob: bytes, mode: int, like: str) -> str:
        i = tarfile.TarInfo(name)
        i.size, i.mode, i.mtime = len(blob), mode, int(os.path.getmtime(like))
        t.addfile(i, io.BytesIO(blob))
        return f"{hashlib.md5(blob).hexdigest()}  {name}\n"

    def folder(t: tarfile.TarFile, name: str) -> None:
        i = tarfile.TarInfo(name)
        i.type, i.mode = tarfile.DIRTYPE, 0o755
        t.addfile(i)

    buf = io.BytesIO()
    with gzip.GzipFile(fileobj=buf, mode="wb", mtime=0) as z:
        with tarfile.open(fileobj=z, mode="w", format=tarfile.GNU_FORMAT) as t:
            folder(t, "shell")
            sums = add(t, "shell/do_extract.sh", open(hook, "rb").read(), 0o755, hook)
            folder(t, "tools")
            sums += add(t, "tools/opendm858-boot.img", data, 0o644, img)
            # the falcon loader, for user-area sector 16 (the stock loader's place), and what writes both
            sums += add(t, "tools/u-boot-sunxi-with-spl.bin", loader, 0o644, uboot)
            sums += add(t, "tools/emmc-install.sh", open(script, "rb").read(), 0o755, script)
            add(t, "tools/md5sums", sums.encode(), 0o644, img)
    open(a.out, "wb").write(buf.getvalue())
    print(f"{a.out}: {os.path.getsize(a.out)} bytes (boot image {len(data)} bytes and the loader inside)")


if __name__ == "__main__":
    main()
