#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# initramfs.sh: build a minimal initramfs for the DM858 test boot: opendm as /init.
#
#   kernel/sunxi/initramfs.sh    writes kernel/sunxi/initramfs.cpio.gz
#
# The kernel boots with rdinit=/init and CONFIG_DEVTMPFS_MOUNT=y, so /dev/fb0 exists; opendm, run as PID 1,
# defaults to --live --fb /dev/fb0 and draws the meter on the panel. No shell, no /proc: the image is just the meter.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
meter="$here/../../meter/target/armv7-unknown-linux-musleabihf/release/opendm"

[ -f "$meter" ] || { echo "build the meter first: (cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2; exit 1; }

python3 - "$meter" "$here/initramfs.cpio.gz" <<'PY'
import gzip, sys
meter = open(sys.argv[1], 'rb').read()
out = sys.argv[2]

def cpio_newc(files):
    buf = bytearray(); ino = 1
    for name, data, mode in files + [("TRAILER!!!", b"", 0)]:
        n = name.encode() + b"\0"
        buf += b"070701" + "".join("%08x" % v for v in (ino, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(n), 0)).encode() + n
        buf += b"\0" * (-len(buf) % 4)
        buf += data + b"\0" * (-len(buf) % 4)
        ino += 1
    return bytes(buf)

open(out, 'wb').write(gzip.compress(cpio_newc([("init", meter, 0o100755)]), 9))
print(out, len(meter), "bytes of init")
PY
