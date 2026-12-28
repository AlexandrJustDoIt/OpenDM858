#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""fuzz-installs.py: power cuts and write errors at every write of every install, update and boot choice, on fake
meters; then what the meter boots.

Everything runs for real. The scripts (emmc-install.sh, do_extract.sh) find shims in place of dd, cp, mv and rm; the
app's paths (Install Update, Starts with) are run by the app's own code, in its test build (boot.rs, `fuzz_step`).
Every write into the fake meter is counted; at write N only a part of it lands, and then nothing more does (a power
cut), or it fails (a write error, the system runs on), or it says that it went through (a lie, which the read-back has
to notice). After each run a boot oracle reads the fake eMMC the way the boot ROM, the loaders and the kernel would.

The releases are this one (A), the next one with the same layout (B), and one whose layout is outside A's loader's
bounds (X). A case fails when the meter ends up dark - STUCK (a loader runs but nothing boots: only the UART helps) or
FEL (the boot ROM finds no loader and waits on USB) - when an operation that went through leaves a byte other than it
promises, when the obvious second try does not repair it, or when the GEL install changes the meter before its backups
are whole on the stick.

    python3 src/install/fuzz-installs.py [--quick] [--jobs N] [--only OP] [--out FILE]
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile

KiB = 1024
MiB = 1024 * 1024
LOADER_AT = 8 * KiB
SPARE_AT = 128 * KiB        # where the boot ROM looks when the loader at sector 16 fails its check
PLACE_LEN = 32 * KiB        # a loader: the stock boot0, or the SPL of u-boot-sunxi-with-spl.bin with its padding
OUR_LEN = 563000            # u-boot-sunxi-with-spl.bin as built
BACKUP_LEN = 4 * MiB
DISK_LEN = 5 * MiB
P10_LEN = 4 * MiB
IMG_LEN = 1 * MiB           # fake images: the real ones are ~13 MiB; tearing is by fraction
RAM_LO, ZIMAGE_HI = 0x40000000, 0x48000000
# (a shim is this very program: it needs none of the pieces below)
IS_SHIM = sys.argv[1:2] == ["shim"]
# the real tools, never the shims (they sit first in PATH while a script runs)
_PATH = os.pathsep.join(d for d in os.environ.get("PATH", "").split(os.pathsep) if not d.endswith("/shims"))
REAL = {t: shutil.which(t, path=_PATH) for t in ("dd", "cp", "mv", "rm")}

# --- the artifacts: the stock pieces and three releases --------------------------------------------------------
#   A  this release: U-Boot's layout, a header-reading loader, RAM up to 0x4A000000
#   B  the next one, same layout and bounds, other bytes
#   X  a next one that moves the layout out of A's bounds (initramfs at 0x4A400000) with a loader allowing it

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
RELEASES = {} if IS_SHIM else {
    "A": dict(img=android("A", IMG_LEN, 0x42000000, 6873341, 0x43400000, 6364319, 0x43000000, 30245),
              loader=loader("A", "ours"), ram_hi=0x4A000000),
    "B": dict(img=android("B", IMG_LEN, 0x42000000, 6901234, 0x43400000, 6501234, 0x43000000, 30245),
              loader=loader("B", "ours"), ram_hi=0x4A000000),
    "X": dict(img=android("X", IMG_LEN, 0x42000000, 6901234, 0x4A400000, 9 * MiB, 0x43000000, 30245),
              loader=loader("X", "ours"), ram_hi=0x50000000),
}


def stock_disk():
    d = rnd("disk", DISK_LEN)
    d[510:512] = b"\x55\xaa"
    d[LOADER_AT:LOADER_AT + len(STOCK_BOOT0)] = STOCK_BOOT0
    d[SPARE_AT:SPARE_AT + len(STOCK_BOOT0)] = STOCK_BOOT0
    return bytes(d)


def stock_p10():
    return STOCK_RECOVERY + bytes(rnd("p10", P10_LEN)[len(STOCK_RECOVERY):])


FACTORY_DATA = {"cali_dcv.cal": b"calibration", "mac.conf": b"address"}


def new_meter(m):
    for sub in ("data/opendm858", "udisk", "media_rw/stick", "tmp/tools", "tmp/rel", "rigol/data"):
        os.makedirs(os.path.join(m, sub), exist_ok=True)
    put(m, "mmcblk0", stock_disk())
    p6 = rnd("p6", 64 * KiB)
    p6[0:8] = b"ANDROID!"
    put(m, "mmcblk0p6", bytes(p6))
    put(m, "mmcblk0p9", b"\xff" * 2 * KiB + bytes(30 * KiB))  # (misc as the stock U-Boot clears it)
    put(m, "mmcblk0p10", stock_p10())
    for f, data in FACTORY_DATA.items():
        put(m, "rigol/data/" + f, data)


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
    """What the boot ROM starts, by its own rules (docs/dm858-boot.md): the loader at sector 16, or the spare copy at
    sector 256 when that one fails the check. (a release or "stock", whether it is the spare), or (None, False)."""
    for at in (LOADER_AT, SPARE_AT):
        b = disk[at:at + 64 * KiB]
        if loader_kind(b) in ("ours", "stock"):
            known = {"stock": STOCK_BOOT0, **{r: rel["loader"] for r, rel in RELEASES.items()}}
            n = struct.unpack_from("<I", b, 16)[0]  # what the check covers
            return next(r for r, ld in known.items() if ld[:n] == b[:n]), at == SPARE_AT
    return None, False


def boot(m):
    """What the meter boots at power-on: (outcome, why). Outcomes: ODM:<release>, STOCK, STOCK-RECOVERY, FEL (the boot
    ROM finds no loader and waits on USB: dark, a PC brings it back), STUCK (a loader runs but nothing boots, or a
    kernel crashes, at every power-on: only the UART helps)."""
    disk, p6, p9, p10 = (get(m, f) for f in ("mmcblk0", "mmcblk0p6", "mmcblk0p9", "mmcblk0p10"))
    name, spare = which_loader(disk)
    if name is None:
        return "FEL", "no valid loader at sector 16 or 256"
    img = p10_image(p10)
    if name != "stock":
        if not falcon_ok(p10[:512], RELEASES[name]["ram_hi"]):
            return "STUCK", "our loader finds no image it takes, and nothing behind it can start the stock"
        return ("ODM:" + img, "our loader") if img in RELEASES else ("STUCK", "our loader starts a broken image")
    by = "the stock loader" + (" (its spare copy)" if spare else "")
    # the stock U-Boot reads the command at the start of misc, up to its zero, and takes p10 or p6 by it. An image
    # without its magic it does not start, nor the other one instead: it waits at its serial prompt
    if p9[:14] != COMMAND:
        if p6[:8] == b"ANDROID!":
            return "STOCK", by + ", normal boot"
        return "STUCK", by + " finds p6 without its magic, misc does not send it to p10"
    if img in RELEASES:
        return "ODM:" + img, by + ", by the command in misc"
    if img == "stock-recovery":
        return "STOCK-RECOVERY", by + ", sent by misc to the stock recovery"
    return "STUCK", by + ", sent by misc to a p10 without a whole image"


COMMAND = b"boot-recovery\0"
BAD = ("STUCK", "FEL", "STOCK-RECOVERY")


def bad(outcome):
    return outcome in BAD


# --- the fault-injecting shims (the shell installs) ------------------------------------------------------------
#
# The scripts and the app's test build (boot.rs, `strike`) speak the same: every write into the fake meter is a line in
# the file FUZZ_LOG; at line FUZZ_CUT only FUZZ_FRAC of it lands, and then the power is gone (FUZZ_MODE cut), the write
# fails (eio) or it says that it went through (lie). FUZZ_STOCK makes dd the stock's, which knows no conv=.

SHIM = """#!/bin/sh
for a do
	case "%(tool)s$FUZZ_STOCK $a" in "dd1 conv="*) echo "dd: conv option disabled" >&2; exit 1 ;; esac
	case "$a" in
	of="$FUZZ_ROOT"/*) hit=1 ;;
	"$FUZZ_ROOT"/*) [ "%(tool)s" = dd ] || hit=1 ;;
	esac
	said="$said ${a#"$FUZZ_ROOT/"}"
done
[ -n "$hit" ] || exec %(real)s "$@"
[ ! -e "$FUZZ_LOG.off" ] || exit 0
echo "%(tool)s$said" | sed "s|$FUZZ_ROOT/||g" >> "$FUZZ_LOG"
[ "%(tool)s$FUZZ_STOCK" != dd1 ] || set -- "$@" conv=notrunc
[ "$(wc -l < "$FUZZ_LOG")" = "$FUZZ_CUT" ] || exec %(real)s "$@"
[ "$FUZZ_MODE" != cut ] || : > "$FUZZ_LOG.off"
exec python3 -I "$FUZZ_PY" shim %(tool)s "$@"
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


def torn(n, dev):
    """How much of an n-byte write lands: on a device, whole 512-byte sectors only."""
    k = int(n * float(os.environ["FUZZ_FRAC"]))
    return k // 512 * 512 if dev else k


def shim(tool, args):
    """The write that the fault hits: a part of it lands. Only a write error says so."""
    failed = 1 if os.environ["FUZZ_MODE"] == "eio" else 0
    if tool == "rm" and os.environ["FUZZ_MODE"] == "lie":
        os.execv(REAL[tool], [tool] + args)  # (nobody reads a removal back)
    if tool == "dd":
        shim_dd(args)
    elif tool == "cp":
        # (a move and a removal happen or do not; of a folder every file lands in part)
        src, dst = [a for a in args if not a.startswith("-")]
        files = [(src, os.path.join(dst, os.path.basename(src)) if os.path.isdir(dst) else dst)]
        if os.path.isdir(src):
            os.mkdir(dst)
            files = [(os.path.join(src, f), os.path.join(dst, f)) for f in os.listdir(src)]
        for a, b in files:
            with open(a, "rb") as f:
                data = f.read()
            with open(b, "wb") as f:
                f.write(data[:torn(len(data), False)])
    if failed:
        sys.stderr.write(f"{tool}: Input/output error\n")
    return failed


def shim_dd(args):
    kv = dict(a.split("=", 1) for a in args)
    of = kv["of"]
    tmp = of + ".fuzz-dd"
    if os.path.exists(of):
        shutil.copyfile(of, tmp)
    r = subprocess.run([REAL["dd"]] + ["of=" + tmp if a.startswith("of=") else a for a in args], stderr=subprocess.PIPE)
    n = int(re.search(rb"^(\d+) bytes", r.stderr, re.M).group(1))
    off = int(kv.get("seek", "0")) * int(kv.get("bs", "512"))
    with open(tmp, "rb") as f:
        new = f.read()
    os.remove(tmp)
    dev = os.path.basename(of).startswith("mmcblk0")
    with open(of, "r+b" if dev else "wb") as f:
        f.seek(off)
        f.write(new[off:off + torn(n, dev)])


# --- running one operation on a meter --------------------------------------------------------------------------

KEEP = "data/opendm858"
LOADER_NAME = "u-boot-sunxi-with-spl.bin"
OLD_FILES = ("opendm858-p10-backup.img", "opendm858-loader-before-update.bin")


class Ctx:
    """The repository, the work folder with the shims and the releases' packages, and the app's test build."""

    def __init__(self, repo, work, app):
        self.repo, self.work, self.app = repo, work, app
        self.shims, self.pkg = os.path.join(work, "shims"), os.path.join(work, "pkg")
        if os.path.exists(self.pkg):
            return
        make_shims(self.shims)
        for r, rel in RELEASES.items():
            put(self.pkg, f"{r}/tools/opendm858-boot.img", rel["img"])
            put(self.pkg, f"{r}/tools/{LOADER_NAME}", rel["loader"])
            with tarfile.open(os.path.join(self.pkg, r + ".GEL"), "w:gz", compresslevel=1) as t:
                t.add(os.path.join(self.pkg, r, "tools"), "tools")


def run(m, argv, env, fault):
    """Runs a program on the fake meter `m` with the power cut or the write error that `fault` (mode, write, part) asks
    for. Returns (completed - never after a power cut -, what it said, the writes it made)."""
    mode, cut, frac = fault
    log = m + ".log"
    env = dict(os.environ, FUZZ_ROOT=os.path.abspath(m), FUZZ_LOG=os.path.abspath(log), FUZZ_MODE=mode,
               FUZZ_CUT=str(cut), FUZZ_FRAC=str(frac), **env)
    r = subprocess.run(argv, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
    writes = []
    if os.path.exists(log):
        with open(log) as f:
            writes = f.read().splitlines()
        os.remove(log)
    if os.path.exists(log + ".off"):
        os.remove(log + ".off")
    gone = mode == "cut" and len(writes) >= cut
    return r.returncode == 0 and not gone, r.stdout.decode(errors="replace"), writes


NO_FAULT = ("none", 0, 0.0)


def build_app(repo):
    """The app's test build, whose `fuzz_step` runs the app's own code on a fake meter: the path of its program."""
    out = subprocess.run(["cargo", "test", "--locked", "--no-run", "--message-format=json", "-p", "opendm858"],
                         cwd=os.path.join(repo, "src/app"), stdout=subprocess.PIPE, check=True).stdout
    built = [json.loads(line) for line in out.splitlines()]
    return next(j["executable"] for j in built if j.get("executable") and j["profile"]["test"])


def run_app(ctx, m, fault, op):
    ok, text, writes = run(m, [ctx.app, "app::boot::tests::fuzz_step", "--exact", "--ignored", "--nocapture"],
                           {"FUZZ_OP": op}, fault)
    assert "running 1 test" in text, text
    said = re.search(r"panicked at [^\n]*\n(.*)", text)
    return ok, said.group(1) if said else "", writes


def run_script(ctx, m, fault, argv, env):
    return run(m, argv, dict(env, PATH=ctx.shims + ":" + os.environ["PATH"], FUZZ_PY=os.path.abspath(__file__)), fault)


def stage_release(m, release, where, with_loader=True):
    rel = RELEASES[release]
    d = os.path.join(m, where)
    for f in os.listdir(d):
        os.remove(os.path.join(d, f))
    put(m, f"{where}/opendm858-boot.img", rel["img"])
    if with_loader:
        put(m, f"{where}/{LOADER_NAME}", rel["loader"])


def do_op(ctx, m, op, fault):
    """Runs `op` on meter `m` with `fault`; returns (completed, message, writes)."""
    kind = op[0]
    emmc = ["sh", os.path.join(ctx.repo, "src/install/emmc-install.sh")]
    env = {"DM858_DEV": os.path.join(os.path.abspath(m), "mmcblk0"),
           "DM858_KEEP": os.path.join(os.path.abspath(m), KEEP),
           "DM858_UDISK": os.path.join(os.path.abspath(m), "udisk")}
    rel_dir = os.path.join(os.path.abspath(m), "tmp/rel")
    if kind == "gel":
        _, release, flag = op
        stage_release(m, release, "tmp/tools")
        # the release's own script, which knows its loader's bounds
        with open(emmc[1]) as f:
            script = f.read().replace("FALCON_RAM_HI=0x4a000000", "FALCON_RAM_HI=%#x" % RELEASES[release]["ram_hi"])
        put(m, "tmp/tools/emmc-install.sh", script.encode())
        hook = os.path.join(ctx.repo, "src/install/do_extract.sh")
        with open(hook, "rb") as f:
            put(m, "tmp/shell/do_extract.sh", f.read())
        parts = "shell/do_extract.sh", "tools/opendm858-boot.img", "tools/" + LOADER_NAME, "tools/emmc-install.sh"
        sums = [f"{hashlib.md5(get(m, 'tmp/' + f)).hexdigest()}  {f}\n" for f in parts]
        put(m, "tmp/tools/md5sums", "".join(sums).encode())
        stick = os.path.join(m, "media_rw/stick")
        for f in os.listdir(stick):
            if f.startswith("opendm858-") and f.endswith((".txt", ".log")):
                os.remove(os.path.join(stick, f))
        put(m, "media_rw/stick/OpenDM858Update.GEL", b"")
        if flag:
            put(m, f"media_rw/stick/opendm858-{flag}.txt", b"")
        ok, said, writes = run_script(ctx, m, fault, ["bash", hook],
                                      {"DM858_TEST": os.path.abspath(m), "FUZZ_STOCK": "1"})
        return ok, said + (get(m, "media_rw/stick/opendm858-install.log") or b"").decode(errors="replace"), writes
    if kind == "ssh-install":
        _, release, with_loader = op
        stage_release(m, release, "tmp/rel", with_loader)
        return run_script(ctx, m, fault, emmc + ["install", rel_dir + "/opendm858-boot.img", "--yes"], env)
    if kind == "ssh-loader-install":
        stage_release(m, op[1], "tmp/rel")
        return run_script(ctx, m, fault, emmc + ["loader", "install", rel_dir + "/" + LOADER_NAME, "--yes"], env)
    if kind == "ssh-loader-restore":
        return run_script(ctx, m, fault, emmc + ["loader", "restore", "--yes"], env)
    if kind == "ssh-restore":
        stage_release(m, op[1], "tmp/rel", False)
        return run_script(ctx, m, fault, emmc + ["restore", rel_dir + "/opendm858-boot.img", "--yes"], env)
    if kind == "ssh-default":
        return run_script(ctx, m, fault, emmc + ["default", op[1], "--yes"], env)
    if kind == "app-default":
        return run_app(ctx, m, fault, op[1])
    if kind == "app-update":
        return run_app(ctx, m, fault, os.path.join(os.path.abspath(ctx.pkg), op[1] + ".GEL"))
    raise ValueError(op)


def available(outcome):
    """The operations a user can start from what the meter runs."""
    if outcome.startswith("ODM:"):
        ops = []
        for r in ("A", "B", "X"):
            ops += [("app-update", r), ("ssh-install", r, True), ("ssh-install", r, False), ("ssh-loader-install", r),
                    ("ssh-restore", r)]
        return ops + [("ssh-loader-restore",), ("ssh-default", "us"), ("ssh-default", "stock"), ("app-default", "us"),
                      ("app-default", "stock")]
    if outcome.startswith("STOCK"):
        return [("gel", r, f) for r in ("A", "B", "X") for f in (None, "no-loader", "stock-default")]
    return []


def promise(op, start):
    """What `op` leaves on a meter that was `start`: (the image in p10, the loader the boot ROM starts, whether misc has
    the command that sends the stock loader to p10)."""
    there = which_loader(get(start, "mmcblk0"))[0]
    image = p10_image(get(start, "mmcblk0p10"))
    misc = get(start, "mmcblk0p9")[:13] == COMMAND[:13]
    kind = op[0]
    if kind == "gel":
        return op[1], op[1] if op[2] is None else "stock", op[2] == "no-loader"
    if kind in ("app-update", "ssh-install", "ssh-restore"):
        # the stock loader at sector 16 is the owner's choice: it stays, with what it starts
        if there == "stock":
            return op[1], "stock", misc
        return op[1], op[1] if kind == "app-update" or op[2:] == (True,) else there, False
    if kind == "ssh-loader-install":
        return image, op[1], misc
    if kind == "ssh-loader-restore":
        return image, "stock", misc
    kept = next(r for r, rel in RELEASES.items() if rel["loader"] == get(start, f"{KEEP}/{LOADER_NAME}"))
    return image, kept if op[1] == "us" else "stock", False


def boots(op, start):
    """What the meter boots once `op` went through."""
    image, loader, _ = promise(op, start)
    return "ODM:" + image if loader != "stock" or misc_after(op, start).startswith(COMMAND) else "STOCK"


def misc_after(op, start):
    """misc once `op` went through: the command alone, or none, and nothing written where nothing has to change."""
    misc = bytearray(get(start, "mmcblk0p9"))
    if op[0].startswith("ssh-loader"):
        return misc  # (that is the loader alone)
    if misc[16 * KiB:][:13] == COMMAND[:13]:
        misc[16 * KiB:16 * KiB + 512] = bytes(512)
    if promise(op, start)[2]:
        misc[:512] = COMMAND.ljust(512, b"\0")
    elif misc[:13] == COMMAND[:13]:
        misc[:512] = bytes(512)
    return misc


BACKUPS = ("p10-stock-recovery", "stock-loader", "rigol-data-backup")


def backups(m):
    """The backups on the stick: which of them are there whole, and the files that have a backup's name and are not."""
    whole, broken = set(), []
    stick = "media_rw/stick"
    for f in os.listdir(os.path.join(m, stick)):
        for kind in (k for k in BACKUPS if f.startswith("opendm858-" + k)):
            if kind == "rigol-data-backup":
                d = os.path.join(m, stick, f)
                ok = {g: get(d, g) for g in os.listdir(d)} == FACTORY_DATA
            else:
                ok = get(m, f"{stick}/{f}") == (stock_disk()[:BACKUP_LEN] if kind == "stock-loader" else stock_p10())
            whole |= {kind} if ok else set()
            broken += [] if ok else [f]
    return whole, broken


def no_backup(start, m):
    """The backups that a GEL install of `start` owes the stick and has not left there. The stock's recovery slot is one
    while the meter has it."""
    owed = BACKUPS if p10_image(get(start, "mmcblk0p10")) == "stock-recovery" else BACKUPS[1:]
    return [b for b in owed if b not in backups(m)[0]]


def broken_promises(op, start, m):
    """What is not as `op` promises, byte by byte: the loader in its place and everything else in the user area as the
    stock had it, p6 whole, misc, the slot, what an install leaves in the meter, and the GEL's backups on the stick."""
    image, loader, _ = promise(op, start)
    wrong = []
    out = boot(m)[0]
    if out != boots(op, start):
        wrong.append(f"boots {out}, not {boots(op, start)}")
    # (a loader that is there already is not written)
    there = which_loader(get(start, "mmcblk0"))[0]
    disk = bytearray(get(start, "mmcblk0") if op[-1] == "us" and there != "stock" else stock_disk())
    disk[LOADER_AT:LOADER_AT + PLACE_LEN] = STOCK_BOOT0 if loader == "stock" else RELEASES[loader]["loader"][:PLACE_LEN]
    if get(m, "mmcblk0") != disk:
        wrong.append("the user area")
    p6, p10 = (bytearray(get(start, f)) for f in ("mmcblk0p6", "mmcblk0p10"))
    if op[0] != "ssh-loader-restore" or there != "stock":
        p6[:8] = b"ANDROID!"
    if op[0] in ("gel", "app-update", "ssh-install", "ssh-restore"):
        p10[:IMG_LEN] = RELEASES[image]["img"]
    wrong += [f for f, want in (("mmcblk0p6", p6), ("mmcblk0p10", p10)) if get(m, f) != want]
    if commands(get(m, "mmcblk0p9")) != commands(misc_after(op, start)):
        wrong.append("mmcblk0p9")
    if op[0] in ("gel", "app-update", "ssh-install"):
        wrong += [f for f in OLD_FILES if get(m, f"{KEEP}/{f}") is not None]
        if op[2:] != (False,) and get(m, f"{KEEP}/{LOADER_NAME}") != RELEASES[op[1]]["loader"]:
            wrong.append("the kept loader")
    if op[0] == "gel":
        wrong += ["no backup: " + b for b in no_backup(start, m)]
    return wrong


def ways_out(op, m, said):
    """What an operation may leave otherwise than it promises when a write did not take: the app and the scripts go on
    without it on purpose, and the scripts say so."""
    stock = which_loader(get(m, "mmcblk0"))[0] == "stock"
    may = set(OLD_FILES)  # (nothing reads them)
    if op[0] in ("gel", "ssh-install") and re.search("cannot keep|did not take", said):
        if stock and get(m, f"{KEEP}/{LOADER_NAME}") is None:
            may.add("the kept loader")  # the boot choice asks for one; another release's might not start the image
        if op[0] == "gel" and get(m, "mmcblk0") == stock_disk():
            may |= {"the user area", "mmcblk0p9"}  # the stock loader, whole in both places, starts the slot by misc
    return may


def commands(misc):
    """misc without what stands behind the command: nobody reads that."""
    return COMMAND.ljust(512, b"\0") + misc[512:] if misc[:14] == COMMAND else misc


def snapshot(src, dst):
    if os.path.exists(dst):
        shutil.rmtree(dst)
    shutil.copytree(src, dst)


# --- the campaign ---------------------------------------------------------------------------------------------------

FAULTS = [("cut", 0.0), ("cut", 0.004), ("cut", 0.03), ("cut", 0.5), ("cut", 0.97), ("eio", 0.0), ("eio", 0.5),
          ("lie", 0.0), ("lie", 0.5)]
QUICK = [("cut", 0.5), ("eio", 0.5)]


def quick_op(op):
    """--quick: the next release (B) on every path that writes in its own way, and the one out of A's bounds (X) where
    its image comes alone."""
    if op[0] in ("gel", "app-update", "ssh-install", "ssh-loader-install"):
        return op[1] == "B" or op == ("ssh-install", "X", False)
    return op[0] != "ssh-restore"


def opname(op):
    alone = " (no loader beside)" if op[0] == "ssh-install" and not op[2] else ""
    return " ".join(str(x) for x in op if x not in (None, True, False)) + alone


def one_case(args):
    """One (start state, operation, fault) case: run, boot, then let the user try to finish the job."""
    ctx_args, start, what, op, mode, cut, frac = args
    ctx = Ctx(*ctx_args)
    m = tempfile.mkdtemp(dir=ctx.work, prefix="m-")
    snapshot(start, m)
    ok, msg, writes = do_op(ctx, m, op, (mode, cut, frac))
    out, why = boot(m)
    res = dict(start=what, op=opname(op), mode=mode, cut=cut, frac=frac, completed=ok, msg=msg[-300:], outcome=out,
               why=why, hit=writes[cut - 1] if 0 < cut <= len(writes) else None, writes=writes, verdict="ok", wrong=[])
    # without a stock loader to stand in, no image and no loader goes in
    refused = NO_COPY in what and (op[0] in ("app-update", "ssh-install", "ssh-restore", "ssh-loader-install")
                                   or promise(op, start)[1] != which_loader(get(start, "mmcblk0"))[0])
    # and an image out of A's bounds alone only where the stock loader starts it, an earlier slot not even there
    refused |= op == ("ssh-install", "X", False) and promise(op, start)[1] != "stock"
    refused |= op == ("ssh-restore", "X") and boots(op, start) != "STOCK"
    if op[0] == "gel":
        # wherever it stops: nothing in the meter changes before the backups are whole, and none looks whole that is not
        res["wrong"] = ["half a backup: " + f for f in backups(m)[1]]
        if no_backup(start, m) and any(get(m, f) != get(start, f) for f in DEVICES):
            res["wrong"].append("the meter, before its backups")
    if bad(out) or res["wrong"]:
        res["verdict"] = "FAIL"
    elif mode == "none":
        # an operation that goes through gives what it promises; one that is refused writes nothing
        res["wrong"] = ["the user area, p6, misc or the slot, though it is refused"] if not ok and any(
            get(m, f) != get(start, f) for f in DEVICES) else broken_promises(op, start, m) if ok else []
        if ok == refused or res["wrong"]:
            res["verdict"] = "FAIL"
    elif ok:
        # it went on past the fault: then all is as promised, but for the ways out
        res["wrong"] = [w for w in broken_promises(op, start, m) if w not in ways_out(op, m, msg)]
        if res["wrong"]:
            res["verdict"] = "FAIL"
    else:
        # the second chance, from what it boots: the same again, or from the stock the stick's install
        again = op
        if out == "STOCK" and op[0] != "gel":
            again = ("gel", op[1] if op[0] in ("app-update", "ssh-install", "ssh-restore") else "A", None)
        elif out != "STOCK" and op[0] == "gel":
            again = ("app-update", op[1])
        ok2, msg2, _ = do_op(ctx, m, again, NO_FAULT)
        wrong = broken_promises(again if again[0] == "gel" else op, start, m) if ok2 else ["it did not go through"]
        res["retry"] = dict(op=opname(again), completed=ok2, outcome=boot(m)[0], why=boot(m)[1], msg=msg2[-200:],
                            wrong=wrong)
        if wrong:
            res["verdict"] = "FAIL-retry"
    shutil.rmtree(m)
    return res


DEVICES = ("mmcblk0", "mmcblk0p6", "mmcblk0p9", "mmcblk0p10")
NO_COPY = "no copy of the stock loader"


def build_starts(ctx):
    """The meters to start from: [(folder, what it runs, what it is)], made by the real GEL install."""
    starts = []

    def start(name, frm, what, *flag):
        d = os.path.join(ctx.work, "start-" + name)
        if frm:
            snapshot(frm, d)
        else:
            new_meter(d)
        if flag:
            ok, msg, _ = do_op(ctx, d, ("gel", "A", flag[0]), NO_FAULT)
            assert ok, msg
        starts.append((d, what))
        return d

    fresh = start("fresh", None, "a stock meter")
    gel = start("gel", fresh, "installed by the GEL", None)
    for flag, what in (("no-loader", "stock loader kept"), ("stock-default", "stock default")):
        start(flag, fresh, "installed by the GEL, " + what, flag)

    def spoil(d, *commands_at):
        """What an install or a switch may have to clean up: p6 without its magic, and at these places in misc a command
        without its zero."""
        for f, at, data in [("mmcblk0p6", 0, b"OPEN858!")] + [("mmcblk0p9", c, COMMAND[:13]) for c in commands_at]:
            b = bytearray(get(d, f))
            b[at:at + len(data)] = data
            put(d, f, bytes(b))

    by_misc = os.path.join(ctx.work, "start-no-loader")
    spoil(start("spoilt", by_misc, "installed, stock loader kept, p6 without its magic"), 16 * KiB)
    # a loader written whole, U-Boot proper and all, covers the spare copy at sector 256
    whole = start("whole", gel, "installed, the loader written whole, p6 without its magic")
    disk = bytearray(get(whole, "mmcblk0"))
    disk[LOADER_AT:LOADER_AT + OUR_LEN] = RELEASES["A"]["loader"]
    put(whole, "mmcblk0", bytes(disk))
    spoil(whole, 0, 16 * KiB)
    for f in OLD_FILES:
        put(whole, f"{KEEP}/{f}", b"from an earlier update")
    bare = start("bare", whole, "installed, the loader written whole, " + NO_COPY)
    for d in (KEEP, "udisk", "media_rw/stick"):
        for f in os.listdir(os.path.join(bare, d)):
            if "stock-loader" in f:
                os.remove(os.path.join(bare, d, f))
    starts = [(d, boot(d)[0], what) for d, what in starts]
    # a meter running the stock by default, but brought into OpenDM858 (adb reboot recovery): same disk, other system
    return starts + [(d, "ODM:A", what + ", running OpenDM858 by adb reboot recovery") for d, _, what in starts
                     if what.endswith("stock default")]


def count_writes(args):
    """How many writes a clean run of an operation makes."""
    ctx_args, start, op = args
    ctx = Ctx(*ctx_args)
    m = tempfile.mkdtemp(dir=ctx.work, prefix="count-")
    snapshot(start, m)
    writes = do_op(ctx, m, op, NO_FAULT)[2]
    shutil.rmtree(m)
    return len(writes)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo",
                    default=os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../..")))
    ap.add_argument("--quick", action="store_true",
                    help="for CI: a cut and an error half way through each write, no path that writes as another does")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--out", default="")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    app = build_app(a.repo) if not a.only or "app-update".startswith(a.only[:4]) or a.only[:3] == "gel" else ""
    work = tempfile.mkdtemp(prefix="fuzz-", dir=os.environ.get("FUZZ_WORK", "/tmp"))
    ctx_args = (a.repo, work, app)
    starts = build_starts(Ctx(*ctx_args))
    for _, out, what in starts:
        print(f"start: {what}: boots {out}")
    runs = [(d, what, op) for d, out, what in starts for op in available(out)
            if opname(op).startswith(a.only) and (not a.quick or quick_op(op))]
    from multiprocessing import Pool
    results = []
    with Pool(a.jobs) as pool:
        steps = pool.map(count_writes, [(ctx_args, d, op) for d, _, op in runs], chunksize=1)
        cases = [(ctx_args, d, what, op, mode, k, frac) for (d, what, op), n in zip(runs, steps)
                 for k in range(n + 1) for mode, frac in ([("none", 0.0)] if k == 0 else QUICK if a.quick else FAULTS)]
        print(f"{len(cases)} cases")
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
            key = (r["verdict"], r["op"], r["outcome"], "; ".join(r["wrong"]) or r["why"],
                   hit if r["mode"] != "none" else "(no fault)")
            groups[key].append(r)
    for key, rs in sorted(groups.items(), key=lambda kv: (kv[0][0], kv[0][1])):
        v, op, out, why, hit = key
        starts = sorted({r["start"] for r in rs})
        modes = sorted({f"{r['mode']}@{r['frac']}" for r in rs})
        print(f"{v:11} {op:38} {out:14} {why}  | at: {hit} | {len(rs)}x {modes} from {starts}")
        rt = rs[0].get("retry")
        if rt:
            print(f"{'':11} retry: {rt['op']} -> {rt['outcome']} ({'; '.join(rt['wrong']) or rt['why']})"
                  f" {rt['msg'][-120:]!r}")


if __name__ == "__main__":
    if IS_SHIM:
        sys.exit(shim(sys.argv[2], sys.argv[3:]))
    sys.exit(main())
