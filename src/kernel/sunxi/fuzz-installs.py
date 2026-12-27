#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""fuzz-installs.py: power cuts and write errors at every write of every install, update and boot-choice path, on
fake meters; then what the meter boots.

The installs run for real where they are scripts (emmc-install.sh, gel/do_extract.sh): dd, cp, mv and rm are
shims that count every write into the fake meter and, at write N, write only a part of it and then nothing more
(a power cut), or fail it (a write error, the system runs on). The app's paths (Install Update, Starts with) are
modelled from src/app/meter/src/app/boot.rs and update.rs, write for write. After each run a boot oracle reads the fake
eMMC the way the boot ROM, the loaders and the kernel would.

The starting meters are made by the real GEL install; the releases are this one (A), the next one with the same
layout (B), and one whose layout is outside A's loader's bounds (X). A case fails when the meter ends up STUCK (a
loader runs but nothing boots - only the UART helps), when it depends on behaviour nobody verified, when a completed
operation leaves something other than what it promises, or when the obvious second try does not repair it. A cut
inside the first sectors of a loader write leaves the boot ROM waiting on USB (FEL): a PC brings it back, and the
second try does; those count apart.

    python3 src/kernel/sunxi/fuzz-installs.py [--quick] [--jobs N] [--only OP] [--out FILE]
"""
import argparse
import hashlib
import json
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import tempfile

KiB = 1024
MiB = 1024 * 1024
LOADER_AT = 8 * KiB
SPL_LEN = 32 * KiB          # the SPL part of u-boot-sunxi-with-spl.bin; U-Boot proper follows
OUR_LEN = 563000            # u-boot-sunxi-with-spl.bin as built
BACKUP_LEN = 4 * MiB
DISK_LEN = 5 * MiB
P10_LEN = 4 * MiB
IMG_LEN = 1 * MiB           # fake images: the real ones are ~13 MiB; tearing is by fraction
RAM_LO, ZIMAGE_HI = 0x40000000, 0x48000000
# the real tools, never the shims (they sit first in PATH while a script runs)
_PATH = os.pathsep.join(d for d in os.environ.get("PATH", "").split(os.pathsep) if not d.endswith("/shims"))
REAL = {t: shutil.which(t, path=_PATH) for t in ("dd", "cp", "mv", "rm")}

# --- the artifacts: the stock pieces and three releases --------------------------------------------------------
#   A  this branch's release (call it 0.0.4): U-Boot's layout, a header-reading loader, RAM up to 0x4A000000
#   B  the next one (0.0.5), same layout and bounds, other bytes
#   X  a 0.0.5 that moves the layout out of A's bounds (initramfs at 0x4A400000) with a loader allowing it

def rnd(seed, n):
    out = bytearray()
    h = hashlib.sha256(seed.encode()).digest()
    while len(out) < n:
        h = hashlib.sha256(h).digest()
        out += h * 64
    return bytearray(out[:n])


def android(seed, n, kaddr, ksz, raddr, rsz, daddr, dsz):
    b = rnd(seed, n)
    b[:2048] = bytes(2048)
    b[0:8] = b"ANDROID!"
    struct.pack_into("<8I", b, 8, ksz, kaddr, rsz, raddr, dsz, daddr, 0x40000100, 2048)
    b[64:2048] = rnd(seed + "-hdr", 2048 - 64)  # name, cmdline, id: differ per image
    return bytes(b)


def loader(seed, kind):
    b = rnd(seed, OUR_LEN if kind == "ours" else 32 * KiB)
    b[4:12] = b"eGON.BT0"
    if kind == "ours":
        b[0:4] = b"\x16\x00\x00\xea"
        b[20:24] = b"SPL\x02"
    else:
        b[0:4] = b"\xcc\x00\x00\xea"
        b[20:24] = b"0\x00\x00\x00"
        b[44:47] = b"4.0"
    # the boot ROM's checksum over the length the header gives: our SPL 24 KiB, the stock boot0 32 KiB
    n = 24 * KiB if kind == "ours" else 32 * KiB
    struct.pack_into("<II", b, 12, 0x5F0A6C39, n)
    struct.pack_into("<I", b, 12, sum(struct.unpack_from("<%dI" % (n // 4), b)) & 0xFFFFFFFF)
    return bytes(b)


STOCK_BOOT0 = loader("stock-boot0", "stock")
STOCK_RECOVERY = android("stock-recovery", 1 * MiB, 0x40008000, 0xD00000, 0x41000000, 0x300000, 0, 0)
RELEASES = {
    "A": dict(img=android("A", IMG_LEN, 0x42000000, 6873341, 0x43400000, 6364319, 0x43000000, 30245),
              loader=loader("A", "ours"), ram_hi=0x4A000000, ver="0.0.4"),
    "B": dict(img=android("B", IMG_LEN, 0x42000000, 6901234, 0x43400000, 6501234, 0x43000000, 30245),
              loader=loader("B", "ours"), ram_hi=0x4A000000, ver="0.0.5"),
    "X": dict(img=android("X", IMG_LEN, 0x42000000, 6901234, 0x4A400000, 9 * MiB, 0x43000000, 30245),
              loader=loader("X", "ours"), ram_hi=0x50000000, ver="0.0.5x"),
}


def stock_disk():
    d = rnd("disk", DISK_LEN)
    d[510:512] = b"\x55\xaa"
    d[LOADER_AT:LOADER_AT + len(STOCK_BOOT0)] = STOCK_BOOT0
    d[128 * KiB:128 * KiB + len(STOCK_BOOT0)] = STOCK_BOOT0  # the boot0 spare copy
    return bytes(d)


def new_meter(m):
    for sub in ("data/opendm858", "udisk", "media_rw/stick", "tmp/tools", "tmp/rel", "rigol/data"):
        os.makedirs(os.path.join(m, sub), exist_ok=True)
    put(m, "mmcblk0", stock_disk())
    p6 = rnd("p6", 64 * KiB)
    p6[0:8] = b"ANDROID!"
    put(m, "mmcblk0p6", bytes(p6))
    put(m, "mmcblk0p9", bytes(32 * KiB))
    p10 = bytearray(rnd("p10", P10_LEN))
    p10[:len(STOCK_RECOVERY)] = STOCK_RECOVERY
    put(m, "mmcblk0p10", bytes(p10))
    put(m, "rigol/data/cali_dcv.cal", b"calibration")


def put(m, rel, data):
    p = os.path.join(m, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(data)


def get(m, rel):
    try:
        with open(os.path.join(m, rel), "rb") as f:
            return f.read()
    except OSError:
        return None


# --- the boot oracle --------------------------------------------------------------------------------------------

def egon_ok(b):
    """The boot ROM's check of a loader (boot.rs egon_ok)."""
    chk, n = struct.unpack_from("<II", b, 12)
    if not 512 <= n <= 64 * KiB or n % 512 or n > len(b):
        return False
    w = list(struct.unpack_from("<%dI" % (n // 4), b))
    w[3] = 0x5F0A6C39
    return sum(w) & 0xFFFFFFFF == chk


def loader_kind(b):
    """boot.rs loader_in: ours, stock, broken (the checksum fails) or None."""
    if len(b) < 0x20 or b[4:12] != b"eGON.BT0":
        return None
    if not egon_ok(b):
        return "broken"
    return "ours" if b[20:23] == b"SPL" else "stock"


def falcon_ok(h, ram_hi):
    """dm858-falcon.h and the SPL patch: the magic, the page, the addresses."""
    if h[:8] != b"ANDROID!":
        return False
    ksz, kad, rsz, rad, dsz, dad = struct.unpack_from("<6I", h, 8)
    page = struct.unpack_from("<I", h, 36)[0] or 2048
    if not (512 <= page <= 16384 and page & (page - 1) == 0):
        return False
    al = lambda n: (n + page - 1) // page * page
    kl, rl, dl = al(ksz), al(rsz), al(dsz)
    inside = lambda at, ln, hi: ln and not at & 0xFFF and RAM_LO <= at < hi and ln <= hi - at
    apart = lambda a, an, b, bn: a + an <= b or b + bn <= a
    return bool(inside(kad, kl, ZIMAGE_HI) and inside(rad, rl, ram_hi) and inside(dad, dl, ram_hi)
                and apart(kad, kl, rad, rl) and apart(kad, kl, dad, dl) and apart(rad, rl, dad, dl))


def p10_image(p10):
    """The complete image the recovery slot starts with, if any."""
    for r, rel in RELEASES.items():
        if p10[:IMG_LEN] == rel["img"]:
            return r
    if p10[:len(STOCK_RECOVERY)] == STOCK_RECOVERY:
        return "stock-recovery"
    return None


def which_loader(disk):
    """What the boot ROM starts: (name, full) - full False when the SPL is whole but U-Boot proper behind it is not."""
    at = disk[LOADER_AT:]
    for r, rel in RELEASES.items():
        if at[:OUR_LEN] == rel["loader"]:
            return r, True
    if at[:len(STOCK_BOOT0)] == STOCK_BOOT0:
        return "stock", True
    for r, rel in RELEASES.items():
        if at[:SPL_LEN] == rel["loader"][:SPL_LEN]:
            return r, False
    # the boot ROM's checksum fails at sector 16; the spare copy at sector 256 (128 KiB) is the stock boot0's only
    # while nothing of ours covers it - and whether the R40 boot ROM tries it is not verified
    if disk[128 * KiB:128 * KiB + len(STOCK_BOOT0)] == STOCK_BOOT0:
        return "stock-spare", True
    return None, False


def boot(m):
    """What the meter boots at power-on: (outcome, why). Outcomes: ODM:<release>, STOCK, STOCK-RECOVERY, FEL (the boot
    ROM finds no loader and waits on USB: dark, a PC brings it back), STUCK (a loader runs but nothing boots, or a
    kernel crashes, at every power-on: only the UART helps), UNKNOWN (depends on behaviour nobody verified)."""
    disk, p6, p9, p10 = (get(m, f) for f in ("mmcblk0", "mmcblk0p6", "mmcblk0p9", "mmcblk0p10"))
    name, full = which_loader(disk)
    if name is None:
        return "FEL", "no valid loader at sector 16"
    img = p10_image(p10)
    if name in ("stock", "stock-spare"):
        spare = " (via the boot0 spare copy, unverified)" if name == "stock-spare" else ""
        outs = []
        # the stock U-Boot reads misc - at 0 or at 16 KiB, both are written; when they disagree, either may count
        for misc in {p9[0:13] == b"boot-recovery", p9[16 * KiB:16 * KiB + 13] == b"boot-recovery"}:
            to_p10 = misc or p6[:8] != b"ANDROID!"
            if not to_p10:
                outs.append(("STOCK", "stock loader, normal boot" + spare))
            elif img in RELEASES:
                outs.append(("ODM:" + img, "stock loader boota, by the flags" + spare))
            elif img == "stock-recovery":
                outs.append(("STOCK-RECOVERY", "stock loader, the flags point at the stock recovery" + spare))
            elif p10[:8] == b"ANDROID!":
                outs.append(("STUCK", "stock loader boots a broken image in p10 by the flags (kernel crash)" + spare))
            else:
                outs.append(("STUCK", "stock loader, flags to p10, no image there (boota fails; unverified)" + spare))
        return worst(outs)
    rel = RELEASES[name]
    if falcon_ok(p10[:512], rel["ram_hi"]):
        if img in RELEASES:
            return "ODM:" + img, "falcon"
        return "STUCK", "falcon loads a broken image (kernel crash at every power-on)"
    if not full:
        return "STUCK", "falcon refuses p10, and U-Boot proper behind the SPL is torn"
    # full U-Boot: rigol_dm858_defconfig's bootcmd
    bootpart = 10 if p9[0:13] == b"boot-recovery" else 6
    if bootpart == 6 and p6[:8] != b"ANDROID!":
        bootpart = 10
    if bootpart == 6:
        return "STOCK", "falcon refuses p10; full U-Boot boots the stock (p6) by the flags"
    if p10[:8] == b"ANDROID!" and img in RELEASES:
        return "UNKNOWN", f"falcon refuses {img} (bounds); full U-Boot bootz's it from the header - unverified"
    return "STUCK", "falcon refuses p10; full U-Boot boots p10 by the flags, no bootable image (prompt)"


RANK = {"STUCK": 4, "UNKNOWN": 3, "FEL": 2}


def worst(outs):
    return max(outs, key=lambda o: RANK.get(o[0].split(":")[0], 0))


def bad(outcome):
    return outcome.split(":")[0] in ("STUCK", "UNKNOWN", "FEL", "STOCK-RECOVERY")


# --- the fault-injecting shims (the shell installs) ------------------------------------------------------------

SHIM = """#!/bin/sh
for a do
	case "$a" in
	of=*) case "${a#of=}" in "$FUZZ_ROOT"/*) exec python3 -I "$FUZZ_PY" shim %(tool)s "$@" ;; esac ;;
	"$FUZZ_ROOT"/*) [ "%(tool)s" = dd ] || exec python3 -I "$FUZZ_PY" shim %(tool)s "$@" ;;
	esac
done
exec %(real)s "$@"
"""


def make_shims(d):
    os.makedirs(d, exist_ok=True)
    for t in ("dd", "cp", "mv", "rm"):
        with open(os.path.join(d, t), "w") as f:
            f.write(SHIM % {"tool": t, "real": REAL[t]})
        os.chmod(os.path.join(d, t), 0o755)
    with open(os.path.join(d, "sleep"), "w") as f:
        f.write("#!/bin/sh\nexit 0\n")
    os.chmod(os.path.join(d, "sleep"), 0o755)


class Fault:
    """Counts the writes of one run; at write `cut` it tears it to `frac` and then (mode cut) drops every later write,
    or (mode eio) fails it."""

    def __init__(self, mode="none", cut=0, frac=0.0, statefile=None):
        self.mode, self.cut, self.frac, self.statefile = mode, cut, frac, statefile
        self.step, self.off, self.log, self.hit = 0, False, [], None

    @staticmethod
    def from_env():
        f = Fault(os.environ.get("FUZZ_MODE", "none"), int(os.environ.get("FUZZ_CUT", "0")),
                  float(os.environ.get("FUZZ_FRAC", "0")), os.environ["FUZZ_STATE"])
        try:
            with open(f.statefile) as s:
                st = json.load(s)
            f.step, f.off, f.log, f.hit = st["step"], st["off"], st["log"], st["hit"]
        except (OSError, ValueError):
            pass
        return f

    def save(self):
        if self.statefile:
            with open(self.statefile, "w") as s:
                json.dump({"step": self.step, "off": self.off, "log": self.log, "hit": self.hit}, s)

    def act(self, desc):
        """'drop' (the power is gone), 'full', 'cut' or 'eio' for the next write."""
        if self.off:
            return "drop"
        self.step += 1
        self.log.append(desc)
        if self.mode != "none" and self.step == self.cut:
            self.hit = desc
            if self.mode == "cut":
                self.off = True
            return self.mode
        return "full"


def torn(n, frac, dev):
    """How much of an n-byte write lands before the cut: on a device, whole 512-byte sectors only."""
    k = int(n * frac)
    return k // 512 * 512 if dev else k


def device(path):
    return os.path.basename(path).startswith("mmcblk0")


def shim(tool, args):
    fault = Fault.from_env()
    root = os.environ["FUZZ_ROOT"]
    rel = lambda p: os.path.relpath(p, root)
    try:
        if tool == "dd":
            return shim_dd(fault, args, rel)
        ops = [a for a in args if not a.startswith("-")]
        flags = [a for a in args if a.startswith("-")]
        if tool == "rm":
            act = fault.act("rm " + " ".join(rel(p) for p in ops))
            if act == "full":
                return subprocess.call([REAL["rm"]] + args)
            return 1 if act == "eio" else 0
        src, dst = ops[:-1], ops[-1]
        if tool == "mv":
            act = fault.act(f"mv {rel(src[0])} -> {rel(dst)}")
            if act == "full":
                return subprocess.call([REAL["mv"]] + args)
            return 1 if act == "eio" else 0
        # cp: a tree is one step, a file tears like a dd
        if any(f in ("-a", "-r", "-R") for f in flags) or any(os.path.isdir(s) for s in src):
            act = fault.act(f"cp -a ... -> {rel(dst)}")
            return subprocess.call([REAL["cp"]] + args) if act == "full" else (1 if act == "eio" else 0)
        if os.path.isdir(dst):
            dst = os.path.join(dst, os.path.basename(src[0]))
        act = fault.act(f"cp {os.path.basename(src[0])} -> {rel(dst)}")
        if act == "drop":
            return 0
        with open(src[0], "rb") as f:
            data = f.read()
        n = len(data) if act == "full" else int(len(data) * fault.frac)
        with open(dst, "wb") as f:
            f.write(data[:n])
        return 1 if act == "eio" else 0
    finally:
        fault.save()


def shim_dd(fault, args, rel):
    kv = dict(a.split("=", 1) for a in args if "=" in a)
    of = kv["of"]
    if fault.off:
        if "if" not in kv:
            sys.stdin.buffer.read()
        return 0
    tmp = of + ".fuzz-dd"
    if os.path.exists(of):
        shutil.copyfile(of, tmp)
    else:
        open(tmp, "wb").close()
    nargs = ["of=" + tmp if a.startswith("of=") else a for a in args]
    if device(of) and "conv=notrunc" not in args:
        nargs.append("conv=notrunc")
    r = subprocess.run([REAL["dd"]] + nargs, stderr=subprocess.PIPE)
    m = re.search(rb"^(\d+) bytes", r.stderr, re.M)
    n = int(m.group(1)) if m else 0
    obs = int(kv.get("obs", kv.get("bs", "512")))
    off = int(kv.get("seek", "0")) * obs
    with open(tmp, "rb") as f:
        new = f.read()
    os.remove(tmp)
    act = fault.act(f"dd {rel(of)} @{off} {n}")
    k = n if act == "full" else torn(n, fault.frac, device(of))
    if device(of):
        with open(of, "r+b") as f:
            f.seek(off)
            f.write(new[off:off + k])
    else:
        with open(of, "wb") as f:
            f.write(new if act == "full" else new[:off + k])
    if act == "eio":
        sys.stderr.write("dd: error writing: Input/output error\n")
        return 1
    return r.returncode if act == "full" else 0


# --- the app's paths, write for write (src/app/meter/src/app/boot.rs, update.rs) --------------------------------------

class Cut(Exception):
    pass


class AppErr(Exception):
    pass


def app_write_at(fault, m, rel, off, data):
    """boot.rs write_at: one write and sync; a cut tears it."""
    act = fault.act(f"write {rel} @{off} {len(data)}")
    if act == "drop":
        raise Cut()
    k = len(data) if act == "full" else torn(len(data), fault.frac, True)
    with open(os.path.join(m, rel), "r+b") as f:
        f.seek(off)
        f.write(data[:k])
    if act == "cut":
        raise Cut()
    if act == "eio":
        raise AppErr(f"{rel}: Input/output error")


def app_keep_file(fault, m, rel, data):
    """boot.rs keep_file: a new file, synced, then renamed - whole or not at all."""
    act = fault.act(f"keep {rel}")
    if act in ("drop", "cut"):
        raise Cut()
    if act == "eio":
        raise AppErr(f"{rel}: Input/output error")
    put(m, rel, data)


def app_remove(fault, m, rel):
    act = fault.act(f"remove {rel}")
    if act in ("drop", "cut"):
        raise Cut()
    if act == "full" and os.path.exists(os.path.join(m, rel)):
        os.remove(os.path.join(m, rel))


KEEP = "data/opendm858"


def app_take_update_loader(fault, m, ld):
    if loader_kind(ld) != "ours":
        raise AppErr("the update's loader is not ours")
    app_keep_file(fault, m, f"{KEEP}/u-boot-sunxi-with-spl.bin", ld)
    disk = get(m, "mmcblk0")
    if loader_kind(disk[LOADER_AT:]) == "stock":
        return False
    before = disk[LOADER_AT:LOADER_AT + len(ld)]
    if before == ld:
        return False
    bak = f"{KEEP}/opendm858-loader-before-update.bin"
    app_keep_file(fault, m, bak, before)
    reads = lambda d: get(m, "mmcblk0")[LOADER_AT:LOADER_AT + len(d)] == d
    try:
        app_write_at(fault, m, "mmcblk0", LOADER_AT, ld)
        ok = reads(ld)
    except AppErr:
        ok = False
    if ok:
        try:
            app_remove(fault, m, bak)
        except AppErr:
            pass
        return True
    try:
        app_write_at(fault, m, "mmcblk0", LOADER_AT, before)
        back = reads(before)
    except AppErr:
        back = False
    if back:
        app_remove(fault, m, bak)
        raise AppErr("the loader did not take; the previous one is back")
    raise AppErr("the loader did not take, and could not be put back")


def app_flags_on(m):
    p9, p6 = get(m, "mmcblk0p9"), get(m, "mmcblk0p6")
    return p9[:13] == b"boot-recovery" or p9[16 * KiB:16 * KiB + 13] == b"boot-recovery" or p6[:8] == b"OPEN858!"


def app_write_recovery(fault, m, img, old):
    """boot.rs write_recovery: the flags to the stock, the header sector blanked, the rest, the header last."""
    flags = app_flags_on(m)
    if flags:
        if get(m, "mmcblk0p6")[:8] not in (b"ANDROID!", b"OPEN858!"):
            raise AppErr("p6 holds no stock boot image")
        app_set_flags(fault, m, False)

    def put_slot(data):
        app_write_at(fault, m, "mmcblk0p10", 0, bytes(512))
        app_write_at(fault, m, "mmcblk0p10", 512, data[512:])
        if get(m, "mmcblk0p10")[512:len(data)] != data[512:]:
            raise AppErr("it reads back wrong")
        app_write_at(fault, m, "mmcblk0p10", 0, data[:512])
        if get(m, "mmcblk0p10")[:512] != data[:512]:
            raise AppErr("its header reads back wrong")

    try:
        put_slot(img)
        err = None
    except AppErr as e:
        if get(m, "mmcblk0p10")[:len(old)] == old:
            err = AppErr(f"the image did not take ({e}); nothing was written")
        else:
            try:
                put_slot(old)
                err = AppErr(f"the image did not take ({e}); the previous system is back")
            except AppErr as e2:
                raise AppErr(f"the image did not take ({e}), nor the previous one ({e2})")
    if flags:
        app_set_flags(fault, m, True)
    if err:
        raise err


def app_install_update_from(fault, m, img):
    """update.rs install_update_from."""
    if img[:8] != b"ANDROID!":
        raise AppErr("not a boot image")
    old = get(m, "mmcblk0p10")
    try:
        app_keep_file(fault, m, f"{KEEP}/opendm858-p10-backup.img", old)
    except AppErr:
        pass
    app_write_recovery(fault, m, img, old)


def app_update(fault, m, release, kind):
    """update.rs install_package_on: a GEL (image and loader), an image with the loader beside it, or a bare image."""
    rel = RELEASES[release]
    ld = rel["loader"] if kind in ("gel", "img+loader") else None
    if ld is None and loader_kind(get(m, "mmcblk0")[LOADER_AT:]) == "ours" and not falcon_ok(rel["img"][:512], 0x4A000000):
        raise AppErr("the loader at sector 16 does not boot this image")
    if ld is not None:
        app_take_update_loader(fault, m, ld)
    app_install_update_from(fault, m, rel["img"])


def app_set_flags(fault, m, on):
    if on:
        app_write_at(fault, m, "mmcblk0p9", 0, b"boot-recovery")
        app_write_at(fault, m, "mmcblk0p9", 16 * KiB, b"boot-recovery")
        app_write_at(fault, m, "mmcblk0p6", 0, b"OPEN858!")
    else:
        app_write_at(fault, m, "mmcblk0p6", 0, b"ANDROID!")
        app_write_at(fault, m, "mmcblk0p9", 0, bytes(512))
        app_write_at(fault, m, "mmcblk0p9", 16 * KiB, bytes(512))


def stock_backup_ok(b):
    return b is not None and len(b) >= BACKUP_LEN and loader_kind(b[LOADER_AT:]) == "stock"


def app_boot_default(fault, m, on, stick=True):
    """boot.rs switch()."""
    disk = get(m, "mmcblk0")
    now = loader_kind(disk[LOADER_AT:])
    if get(m, "mmcblk0p6")[:8] not in (b"ANDROID!", b"OPEN858!"):
        raise AppErr("p6 holds no stock boot image")
    if on:
        ours = get(m, f"{KEEP}/u-boot-sunxi-with-spl.bin")
        if ours is None or loader_kind(ours) != "ours":
            raise AppErr("no kept OpenDM858 loader")
        if now == "stock":
            app_keep_file(fault, m, f"{KEEP}/opendm858-stock-loader.img", disk[:BACKUP_LEN])
            if not stock_backup_ok(get(m, f"{KEEP}/opendm858-stock-loader.img")):
                raise AppErr("the kept stock loader reads back wrong")
        app_set_flags(fault, m, True)
        if get(m, "mmcblk0")[LOADER_AT:LOADER_AT + len(ours)] != ours:
            app_write_at(fault, m, "mmcblk0", LOADER_AT, ours)
        return
    if now != "stock":
        places = [f"{KEEP}/opendm858-stock-loader.img", f"{KEEP}/dm858-stock-loader-latest.img",
                  "udisk/dm858-stock-loader-latest.img", "udisk/opendm858-stock-loader.img"]
        if stick:
            places += ["media_rw/stick/opendm858-stock-loader.img", "media_rw/stick/dm858-stock-loader-latest.img"]
        found = next(((p, get(m, p)) for p in places if stock_backup_ok(get(m, p))), None)
        if found is None:
            raise AppErr("no stock loader backup")
        src, backup = found
        app_write_at(fault, m, "mmcblk0", LOADER_AT, backup[LOADER_AT:BACKUP_LEN])
        if loader_kind(get(m, "mmcblk0")[LOADER_AT:]) != "stock":
            raise AppErr("the stock loader did not take")
        if not src.startswith(KEEP) and not stock_backup_ok(get(m, f"{KEEP}/opendm858-stock-loader.img")):
            try:
                app_keep_file(fault, m, f"{KEEP}/opendm858-stock-loader.img", backup)
            except AppErr:
                pass
    app_set_flags(fault, m, False)


# --- running one operation on a meter --------------------------------------------------------------------------

class Ctx:
    def __init__(self, repo, work):
        self.repo, self.work = repo, work
        self.shims = os.path.join(work, "shims")
        if not os.path.exists(os.path.join(self.shims, "sleep")):
            make_shims(self.shims)


def run_script(ctx, m, fault, argv, env_extra):
    state = os.path.join(m, "..", os.path.basename(m) + ".fault.json")
    if os.path.exists(state):
        os.remove(state)
    env = dict(os.environ, PATH=ctx.shims + ":" + os.environ["PATH"], FUZZ_ROOT=os.path.abspath(m),
               FUZZ_PY=os.path.abspath(__file__), FUZZ_STATE=state, FUZZ_MODE=fault.mode,
               FUZZ_CUT=str(fault.cut), FUZZ_FRAC=str(fault.frac), **env_extra)
    r = subprocess.run(argv, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
    try:
        with open(state) as s:
            j = json.load(s)
        fault.step, fault.off, fault.log, fault.hit = j["step"], j["off"], j["log"], j["hit"]
        os.remove(state)
    except OSError:
        pass
    return r.returncode == 0, r.stdout.decode(errors="replace")


def stage_release(m, release, where, with_loader=True):
    rel = RELEASES[release]
    d = os.path.join(m, where)
    for f in os.listdir(d):
        os.remove(os.path.join(d, f))
    put(m, f"{where}/opendm858-boot.img", rel["img"])
    if with_loader:
        put(m, f"{where}/u-boot-sunxi-with-spl.bin", rel["loader"])


def do_op(ctx, m, op, fault):
    """Runs `op` on meter `m` with `fault`; returns (completed, message)."""
    kind = op[0]
    emmc = ["sh", os.path.join(ctx.repo, "src/kernel/sunxi/emmc-install.sh")]
    env = {"DM858_DEV": os.path.join(os.path.abspath(m), "mmcblk0"),
           "DM858_KEEP": os.path.join(os.path.abspath(m), KEEP),
           "DM858_UDISK": os.path.join(os.path.abspath(m), "udisk")}
    rel_dir = os.path.join(os.path.abspath(m), "tmp/rel")
    if kind == "gel":
        _, release, flag = op
        stage_release(m, release, "tmp/tools")
        stick = os.path.join(m, "media_rw/stick")
        for f in os.listdir(stick):
            if f.endswith(".txt") and f.startswith("opendm858-") and f != "opendm858-install.log":
                os.remove(os.path.join(stick, f))
        put(m, "media_rw/stick/OpenDM858Update.GEL", b"")
        if flag:
            put(m, f"media_rw/stick/opendm858-{flag}.txt", b"")
        return run_script(ctx, m, fault, ["bash", os.path.join(ctx.repo, "src/kernel/sunxi/gel/do_extract.sh")],
                          {"DM858_TEST": os.path.abspath(m)})
    if kind == "ssh-install":
        _, release, with_loader = op
        stage_release(m, release, "tmp/rel", with_loader)
        return run_script(ctx, m, fault, emmc + ["install", rel_dir + "/opendm858-boot.img", "--yes"], env)
    if kind == "ssh-loader-install":
        stage_release(m, op[1], "tmp/rel")
        return run_script(ctx, m, fault, emmc + ["loader", "install", rel_dir + "/u-boot-sunxi-with-spl.bin",
                                                 "--yes"], env)
    if kind == "ssh-default":
        return run_script(ctx, m, fault, emmc + ["default", op[1], "--yes"], env)
    try:
        if kind == "app-update":
            app_update(fault, m, op[1], op[2])
        elif kind == "app-default":
            app_boot_default(fault, m, op[1] == "on")
        else:
            raise ValueError(op)
        return True, ""
    except Cut:
        return False, "power cut"
    except AppErr as e:
        return False, str(e)


def available(outcome):
    """The operations a user can start from what the meter runs."""
    if outcome.startswith("ODM:"):
        ops = []
        for r in ("A", "B", "X"):
            ops += [("app-update", r, k) for k in ("gel", "img+loader", "img")]
            ops += [("ssh-install", r, True), ("ssh-install", r, False), ("ssh-loader-install", r)]
        ops += [("ssh-default", "us"), ("ssh-default", "stock"), ("app-default", "on"), ("app-default", "off")]
        return ops
    if outcome.startswith("STOCK"):
        return [("gel", r, f) for r in ("A", "B", "X") for f in (None, "no-loader", "stock-default", "no-flag")]
    return []


def expected(op, before_outcome, m_before):
    """What a completed operation should leave: the outcomes allowed after it."""
    kind = op[0]
    disk = get(m_before, "mmcblk0")
    p9, p6 = get(m_before, "mmcblk0p9"), get(m_before, "mmcblk0p6")
    stock_default = loader_kind(disk[LOADER_AT:]) == "stock" and p9[:13] != b"boot-recovery" and p6[:8] == b"ANDROID!"
    img_now = p10_image(get(m_before, "mmcblk0p10"))
    if kind == "gel":
        return {"STOCK"} if op[2] == "stock-default" else {"ODM:" + op[1]}
    if kind in ("app-update", "ssh-install"):
        return {"STOCK"} if stock_default else {"ODM:" + op[1]}
    if kind == "ssh-loader-install":
        return {"ODM:" + img_now} if img_now in RELEASES else {"STOCK"}
    if kind in ("ssh-default", "app-default"):
        on = op[1] in ("us", "on")
        return ({"ODM:" + img_now} if img_now in RELEASES else set()) if on else {"STOCK"}
    return set()


def snapshot(src, dst):
    if os.path.exists(dst):
        shutil.rmtree(dst)
    shutil.copytree(src, dst)


# --- the campaign ---------------------------------------------------------------------------------------------------

FAULTS = [("cut", 0.0), ("cut", 0.004), ("cut", 0.03), ("cut", 0.5), ("cut", 0.97), ("eio", 0.0), ("eio", 0.5)]
# --quick (CI): a cut at the start of a write, early in it and half way, and a write error half way
QUICK = [("cut", 0.03), ("cut", 0.5), ("eio", 0.5)]


def quick_op(op):
    """--quick: the next release (B) on every path, and the one out of A's bounds (X) where its image comes alone."""
    if op[0] in ("app-update", "ssh-install", "ssh-loader-install", "gel"):
        return op[1] == "B" or op in (("app-update", "X", "img"), ("ssh-install", "X", False))
    return True


def opname(op):
    return " ".join(str(x) for x in op if x is not None and x is not True) + (" (no loader beside)" if
                                                                              op[0] == "ssh-install" and not op[2]
                                                                              else "")


def one_case(args):
    """One (start state, operation, fault) case: run, boot, then let the user try to finish the job."""
    repo, work, start_dir, start_outcome, op, mode, cut, frac = args
    ctx = Ctx(repo, work)
    m = tempfile.mkdtemp(dir=work, prefix="m-")
    snapshot(start_dir, m)
    fault = Fault(mode, cut, frac)
    ok, msg = do_op(ctx, m, op, fault)
    out, why = boot(m)
    res = dict(start=start_outcome, op=opname(op), mode=mode, cut=cut, frac=frac, completed=ok, msg=msg[-300:],
               outcome=out, why=why, hit=fault.hit, steps=fault.step, log=fault.log)
    # a completed operation must give what it promises; an interrupted one at least a meter that boots
    if mode == "none":
        want = expected(op, start_outcome, start_dir)
        res["want"] = sorted(want)
        res["verdict"] = "ok" if (ok and out in want) or (not ok and not bad(out)) else "FAIL"
    else:
        res["verdict"] = "ok" if not bad(out) else ("fel-window" if out == "FEL" and
                                                    fault.hit and re.search(r"mmcblk0 @8192", fault.hit) else "FAIL")
    # the second chance: from what it boots, the same operation again without a fault (from FEL: a RAM boot of
    # OpenDM858 over USB, then the same over ssh)
    if mode != "none" and res["verdict"] != "FAIL":
        again = op
        if out == "FEL":
            if op[0] in ("ssh-default", "app-default"):
                again = ("ssh-default", "stock" if op[1] in ("stock", "off") else "us")
            else:
                again = ("ssh-install", op[1], True)
        elif out.startswith("STOCK") and op[0] != "gel":
            img = p10_image(get(m, "mmcblk0p10"))
            again = None if img not in RELEASES else op  # adb reboot recovery, then the same from OpenDM858
            if again is None:
                again = ("gel", op[1] if op[0] in ("app-update", "ssh-install", "ssh-loader-install") else "A", None)
        elif out.startswith("ODM") and op[0] == "gel":
            again = None
        if again is not None:
            ok2, msg2 = do_op(ctx, m, again, Fault())
            out2, why2 = boot(m)
            res["retry"] = dict(op=opname(again), completed=ok2, outcome=out2, why=why2, msg=msg2[-200:])
            if bad(out2) or not ok2:
                res["verdict"] = "FAIL-retry"
    shutil.rmtree(m)
    return res


def build_starts(ctx, work):
    """The meters to start from, each made by the real GEL install on a stock meter."""
    starts = []
    fresh = os.path.join(work, "start-fresh")
    new_meter(fresh)
    starts.append((fresh, boot(fresh)[0], "a stock meter"))
    for flag, what in ((None, "installed by the GEL"), ("no-loader", "installed by the GEL, stock loader kept"),
                       ("stock-default", "installed by the GEL, stock default"),
                       ("no-flag", "installed by the GEL, no flag")):
        d = os.path.join(work, f"start-{flag or 'gel'}")
        snapshot(fresh, d)
        ok, msg = do_op(ctx, d, ("gel", "A", flag), Fault())
        assert ok, msg
        starts.append((d, boot(d)[0], what))
    # a meter running the stock by default, but brought into OpenDM858 (adb reboot recovery): same disk, other system
    sd = [s for s in starts if s[2].endswith("stock default")][0]
    starts.append((sd[0], "ODM:A", "stock default, running OpenDM858 by adb reboot recovery"))
    return starts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo",
                    default=os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../..")))
    ap.add_argument("--quick", action="store_true", help="fewer faults per write, for CI")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--out", default="")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    work = tempfile.mkdtemp(prefix="fuzz-", dir=os.environ.get("FUZZ_WORK", "/tmp"))
    ctx = Ctx(a.repo, work)
    starts = build_starts(ctx, work)
    for d, out, what in starts:
        print(f"start: {what}: boots {out}")
    cases = []
    for d, out, what in starts:
        for op in available(out):
            if a.only and not opname(op).startswith(a.only):
                continue
            if a.quick and not quick_op(op):
                continue
            # count the writes of a clean run first
            m = tempfile.mkdtemp(dir=work, prefix="count-")
            snapshot(d, m)
            f = Fault()
            do_op(ctx, m, op, f)
            shutil.rmtree(m)
            cases.append((a.repo, work, d, out, op, "none", 0, 0.0))
            for k in range(1, f.step + 1):
                for mode, frac in (QUICK if a.quick else FAULTS):
                    cases.append((a.repo, work, d, out, op, mode, k, frac))
    print(f"{len(cases)} cases")
    from multiprocessing import Pool
    results = []
    with Pool(a.jobs) as pool:
        for i, r in enumerate(pool.imap_unordered(one_case, cases, chunksize=4)):
            results.append(r)
            if i % 500 == 0:
                print(f"  {i}/{len(cases)}", flush=True)
    if a.out:
        with open(a.out, "w") as f:
            json.dump(results, f, indent=1)
    shutil.rmtree(work)
    summary(results)
    return 1 if any(r["verdict"].startswith("FAIL") for r in results) else 0


def summary(results):
    from collections import Counter, defaultdict
    print(Counter(r["verdict"] for r in results))
    groups = defaultdict(list)
    for r in results:
        if r["verdict"] != "ok":
            hit = re.sub(r"\d{6,}", "N", r["hit"] or "-")
            key = (r["verdict"], r["op"], r["outcome"], r["why"], hit if r["mode"] != "none" else "(no fault)")
            groups[key].append(r)
    for key, rs in sorted(groups.items(), key=lambda kv: (kv[0][0], kv[0][1])):
        v, op, out, why, hit = key
        starts = sorted({r["start"] for r in rs})
        modes = sorted({f"{r['mode']}@{r['frac']}" for r in rs})
        print(f"{v:11} {op:38} {out:14} {why}  | at: {hit} | {len(rs)}x {modes} from {starts}")
        rt = rs[0].get("retry")
        if rt:
            print(f"{'':11} retry: {rt['op']} -> {rt['outcome']} ({rt['why']}) {rt['msg'][-120:]!r}")


if __name__ == "__main__":
    if len(sys.argv) > 2 and sys.argv[1] == "shim":
        sys.exit(shim(sys.argv[2], sys.argv[3:]))
    sys.exit(main())
