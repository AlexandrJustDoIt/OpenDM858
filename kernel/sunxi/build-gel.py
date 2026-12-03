#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""build-gel.py: the update file that installs OpenDM858 from the running stock system.

    kernel/sunxi/build-gel.py   ->  kernel/sunxi/out/OpenDM858Update.GEL

The stock Rigol updater takes any gzip tar named *.GEL, unpacks it to /mnt/tmp and runs
shell/do_extract.sh from it as root - the format of the stock's own rigol/build_gel.sh
("tar -czvf temp.gel app shell tools" -> DM2058EUpdate.GEL there; ours is OpenDM858Update.GEL, the
updater does not care about the stem) and of rigol/shell/do_update.sh, which also checks the
script's `product_name=DM2058` line. Our do_extract.sh keeps that contract and installs the
OpenDM858 boot image into the recovery slot (p10), see docs/dm858-boot.md.

Usage: build-gel.py [BOOTIMG]     (default: the image mkbootimg.py wrote to /tmp/opendm858-boot.img)
"""
import gzip
import io
import os
import shutil
import subprocess
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))
OUTDIR = os.path.join(HERE, "out")
OUT = os.path.join(OUTDIR, "OpenDM858Update.GEL")


def main() -> None:
    img = sys.argv[1] if len(sys.argv) > 1 else "/tmp/opendm858-boot.img"
    if not os.path.exists(img):
        sys.exit(f"missing {img}: run mkbootimg.py first")
    data = open(img, "rb").read()
    if data[:8] != b"ANDROID!":
        sys.exit(f"{img} is not an Android boot image")
    hook = os.path.join(HERE, "gel", "do_extract.sh")
    os.makedirs(OUTDIR, exist_ok=True)

    def add(t: tarfile.TarFile, name: str, path: str, mode: int) -> None:
        blob = open(path, "rb").read()
        i = tarfile.TarInfo(name)
        i.size, i.mode, i.mtime = len(blob), mode, int(os.path.getmtime(path))
        t.addfile(i, io.BytesIO(blob))

    def folder(t: tarfile.TarFile, name: str) -> None:
        i = tarfile.TarInfo(name)
        i.type, i.mode = tarfile.DIRTYPE, 0o755
        t.addfile(i)

    buf = io.BytesIO()
    with gzip.GzipFile(fileobj=buf, mode="wb", mtime=0) as z:
        with tarfile.open(fileobj=z, mode="w", format=tarfile.GNU_FORMAT) as t:
            folder(t, "shell")
            add(t, "shell/do_extract.sh", hook, 0o755)
            folder(t, "tools")
            i = tarfile.TarInfo("tools/opendm858-boot.img")
            i.size, i.mode, i.mtime = len(data), 0o644, int(os.path.getmtime(img))
            t.addfile(i, io.BytesIO(data))
            # the falcon loader: do_extract.sh puts it at user-area sector 16 (the stock
            # loader's place) after backing the stock one up to the stick
            uboot = os.path.join(HERE, "uboot", "out", "u-boot-sunxi-with-spl.bin")
            if os.path.exists(uboot):
                add(t, "tools/u-boot-sunxi-with-spl.bin", uboot, 0o644)
    open(OUT, "wb").write(buf.getvalue())
    print(f"{OUT}: {os.path.getsize(OUT)} bytes (boot image {len(data)} bytes inside)")


if __name__ == "__main__":
    main()
