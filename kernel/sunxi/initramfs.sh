#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# initramfs.sh: build a minimal initramfs for the DM858 test boot.
#
#   kernel/sunxi/initramfs.sh    writes kernel/sunxi/initramfs.cpio.gz
#
# Contents: a tiny static /init loader that loads the disp2 fbdev modules
# (disp.ko + cfb helpers), leaves the boot log on the panel (console=tty0) and
# finally execs opendm, which runs the live meter screen on /dev/fb0. The loader
# logs to /dev/ttyS0. No shell, no /proc: the loader uses finit_module directly.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
meter="$here/../../meter/target/armv7-unknown-linux-musleabihf/release/opendm"
loader="$here/loader"
moddir="$here/out/base/modules"

[ -f "$meter" ] || { echo "build the meter first: (cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2; exit 1; }
if [ ! -x "$loader" ] || [ "$here/loader.c" -nt "$loader" ]; then
	command -v arm-linux-gnueabihf-gcc >/dev/null 2>&1 || {
		echo "need arm-linux-gnueabihf-gcc (sudo kernel/sunxi/setup-host.sh)" >&2; exit 1; }
	arm-linux-gnueabihf-gcc -static -O2 -o "$loader" "$here/loader.c"
fi

python3 - "$meter" "$loader" "$moddir" "$here/initramfs.cpio.gz" <<'PY'
import gzip, sys, os
meter = sys.argv[1]
loader = sys.argv[2]
moddir = sys.argv[3]
out = sys.argv[4]

files = [("init", open(loader, 'rb').read(), 0o100755),
         ("opendm", open(meter, 'rb').read(), 0o100755)]
for m in ("cfbfillrect.ko", "cfbcopyarea.ko", "cfbimgblt.ko", "disp.ko"):
    p = os.path.join(moddir, m)
    if os.path.exists(p):
        files.append((m, open(p, 'rb').read(), 0o100644))

def cpio_newc(files):
    buf = bytearray(); ino = 1
    for name, data, mode in files + [("TRAILER!!!", b"", 0)]:
        n = name.encode() + b"\0"
        buf += b"070701" + "".join("%08x" % v for v in (ino, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(n), 0)).encode() + n
        buf += b"\0" * (-len(buf) % 4)
        buf += data + b"\0" * (-len(buf) % 4)
        ino += 1
    return bytes(buf)

open(out, 'wb').write(gzip.compress(cpio_newc(files), 9))
print(out, "with", len(files), "files:", ", ".join(f[0] for f in files))
PY
